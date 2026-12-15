//! Shadow mailbox state oracle, protocol capability profiles, and fault-injection controller.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use tokio::sync::broadcast;

/// Special-use IMAP folder attributes (RFC 6154).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SpecialUse {
    Inbox,
    Archive,
    Sent,
    Drafts,
    Trash,
    Junk,
}

impl SpecialUse {
    pub const fn imap_attr(self) -> &'static str {
        match self {
            Self::Inbox => "\\Inbox",
            Self::Archive => "\\Archive",
            Self::Sent => "\\Sent",
            Self::Drafts => "\\Drafts",
            Self::Trash => "\\Trash",
            Self::Junk => "\\Junk",
        }
    }

    pub const fn jmap_role(self) -> &'static str {
        match self {
            Self::Inbox => "inbox",
            Self::Archive => "archive",
            Self::Sent => "sent",
            Self::Drafts => "drafts",
            Self::Trash => "trash",
            Self::Junk => "junk",
        }
    }
}

/// Configurable IMAP server capability and fault profile for one test case.
#[derive(Debug, Clone)]
pub struct ImapProfile {
    pub require_auth: bool,
    pub expected_username: String,
    pub expected_password: String,
    pub delimiter: String,
    pub namespace_prefix: String,
    pub enable_move: bool,
    pub enable_uidplus: bool,
    pub enable_condstore: bool,
    pub enable_qresync: bool,
    pub enable_utf8_accept: bool,
    pub enable_idle: bool,
    pub enable_literal_plus: bool,
    pub enable_imap4rev2: bool,
    pub enable_starttls: bool,
    pub implicit_tls: bool,
    pub striptls_downgrade: bool,
    pub pre_tls_injection: bool,
    pub badcharset_utf8: bool,
    pub nomodseq_folders: BTreeSet<String>,
    pub send_alert_on_select: Option<String>,
}

impl Default for ImapProfile {
    fn default() -> Self {
        Self {
            require_auth: false,
            expected_username: "user@conformance.test".to_string(),
            expected_password: "conformance-password".to_string(),
            delimiter: "/".to_string(),
            namespace_prefix: String::new(),
            enable_move: true,
            enable_uidplus: true,
            enable_condstore: true,
            enable_qresync: false,
            enable_utf8_accept: false,
            enable_idle: true,
            enable_literal_plus: true,
            enable_imap4rev2: false,
            enable_starttls: false,
            implicit_tls: false,
            striptls_downgrade: false,
            pre_tls_injection: false,
            badcharset_utf8: false,
            nomodseq_folders: BTreeSet::new(),
            send_alert_on_select: None,
        }
    }
}

/// One message stored in the shadow IMAP/JMAP/POP3 oracle.
#[derive(Debug, Clone)]
pub struct StoredMessage {
    pub uid: u32,
    pub modseq: u64,
    pub raw: Vec<u8>,
    pub flags: BTreeSet<String>,
    pub internal_date: String,
    pub message_id: Option<String>,
}

/// One folder in the shadow mailbox oracle.
#[derive(Debug, Clone)]
pub struct MailboxFolder {
    pub name: String,
    pub special_use: Option<SpecialUse>,
    pub uid_validity: u32,
    pub uid_next: u32,
    pub highest_modseq: u64,
    pub messages: Vec<StoredMessage>,
    pub vanished: Vec<(u64, u32)>,
}

impl MailboxFolder {
    fn new(name: impl Into<String>, special_use: Option<SpecialUse>, uid_validity: u32) -> Self {
        Self {
            name: name.into(),
            special_use,
            uid_validity,
            uid_next: 1,
            highest_modseq: 1,
            messages: Vec::new(),
            vanished: Vec::new(),
        }
    }

    pub fn append(
        &mut self,
        raw: Vec<u8>,
        flags: impl IntoIterator<Item = String>,
        internal_date: impl Into<String>,
    ) -> u32 {
        let uid = self.uid_next;
        self.append_with_uid(uid, raw, flags, internal_date)
    }

    pub fn append_with_uid(
        &mut self,
        uid: u32,
        raw: Vec<u8>,
        flags: impl IntoIterator<Item = String>,
        internal_date: impl Into<String>,
    ) -> u32 {
        let assigned = uid.max(self.uid_next);
        self.uid_next = assigned + 1;
        self.highest_modseq += 1;
        let modseq = self.highest_modseq;
        let message_id = extract_message_id(&raw);
        let flags: BTreeSet<String> = flags.into_iter().collect();
        self.messages.push(StoredMessage {
            uid: assigned,
            modseq,
            raw,
            flags,
            internal_date: internal_date.into(),
            message_id,
        });
        assigned
    }
}

/// Fault-injection controls applied by the loopback IMAP server.
#[derive(Debug, Default)]
pub struct FaultInjector {
    disconnect_after_fetch_calls: AtomicUsize,
    disconnect_armed: AtomicUsize,
    partial_fetch_bytes: AtomicUsize,
    partial_fetch_armed: AtomicBool,
    overquota_once: AtomicBool,
    bye_on_next_select: AtomicBool,
    drop_after_append_once: AtomicBool,
    expunge_during_fetch_once: AtomicBool,
    expunge_during_fetch_fired: AtomicBool,
}

impl FaultInjector {
    /// Drop the TCP connection before responding to the `n`-th FETCH command once.
    pub fn arm_disconnect_on_fetch(&self, nth: usize) {
        self.disconnect_after_fetch_calls
            .store(nth.max(1), Ordering::SeqCst);
        self.disconnect_armed.store(1, Ordering::SeqCst);
    }

    /// Write only `bytes` of the next FETCH response, then drop the TCP stream mid-literal.
    pub fn arm_partial_fetch_truncation(&self, bytes: usize) {
        self.partial_fetch_bytes
            .store(bytes.max(16), Ordering::SeqCst);
        self.partial_fetch_armed.store(true, Ordering::SeqCst);
    }

    /// Return `NO [OVERQUOTA]` on the next APPEND or COPY command once.
    pub fn arm_overquota_once(&self) {
        self.overquota_once.store(true, Ordering::SeqCst);
    }

    /// Emit untagged `* BYE` and close the TCP stream on the next SELECT once.
    pub fn arm_bye_on_select_once(&self) {
        self.bye_on_next_select.store(true, Ordering::SeqCst);
    }

    /// Commit the next APPEND into the store, then drop TCP before sending tagged OK.
    pub fn arm_drop_after_append_once(&self) {
        self.drop_after_append_once.store(true, Ordering::SeqCst);
    }

    /// Expunge sequence 1 while processing the next FETCH response.
    pub fn arm_expunge_during_fetch_once(&self) {
        self.expunge_during_fetch_fired
            .store(false, Ordering::SeqCst);
        self.expunge_during_fetch_once.store(true, Ordering::SeqCst);
    }

    pub fn expunge_during_fetch_fired(&self) -> bool {
        self.expunge_during_fetch_fired.load(Ordering::SeqCst)
    }

    pub(crate) fn mark_expunge_during_fetch_fired(&self) {
        self.expunge_during_fetch_fired
            .store(true, Ordering::SeqCst);
    }

    pub(crate) fn should_disconnect_on_fetch(&self) -> bool {
        if self.disconnect_armed.load(Ordering::SeqCst) == 0 {
            return false;
        }
        let prev = self
            .disconnect_after_fetch_calls
            .fetch_sub(1, Ordering::SeqCst);
        if prev <= 1 {
            self.disconnect_armed.store(0, Ordering::SeqCst);
            return true;
        }
        false
    }

    pub(crate) fn take_partial_fetch_limit(&self) -> Option<usize> {
        if self.partial_fetch_armed.swap(false, Ordering::SeqCst) {
            Some(self.partial_fetch_bytes.load(Ordering::SeqCst))
        } else {
            None
        }
    }

    pub(crate) fn take_overquota(&self) -> bool {
        self.overquota_once.swap(false, Ordering::SeqCst)
    }

    pub(crate) fn take_bye_on_select(&self) -> bool {
        self.bye_on_next_select.swap(false, Ordering::SeqCst)
    }

    pub(crate) fn take_drop_after_append(&self) -> bool {
        self.drop_after_append_once.swap(false, Ordering::SeqCst)
    }

    pub(crate) fn take_expunge_during_fetch(&self) -> bool {
        self.expunge_during_fetch_once.swap(false, Ordering::SeqCst)
    }
}

/// Thread-safe shadow mailbox store shared between loopback servers and test oracles.
#[derive(Debug, Clone)]
pub struct ShadowMailboxStore {
    inner: Arc<Mutex<ShadowState>>,
    faults: Arc<FaultInjector>,
    profile: Arc<Mutex<ImapProfile>>,
    idle_tx: broadcast::Sender<String>,
}

#[derive(Debug)]
struct ShadowState {
    folders: BTreeMap<String, MailboxFolder>,
    command_log: Vec<String>,
    state_counter: u64,
    jmap_cannot_calc_once: bool,
}

impl Default for ShadowMailboxStore {
    fn default() -> Self {
        Self::new()
    }
}

impl ShadowMailboxStore {
    pub fn new() -> Self {
        Self::with_profile(ImapProfile::default())
    }

    pub fn with_profile(profile: ImapProfile) -> Self {
        let mut folders = BTreeMap::new();
        let prefix = profile.namespace_prefix.clone();
        let mk = |name: &str| {
            if name.eq_ignore_ascii_case("INBOX") || prefix.is_empty() {
                name.to_string()
            } else {
                format!("{prefix}{name}")
            }
        };
        folders.insert(
            "INBOX".to_string(),
            MailboxFolder::new("INBOX", Some(SpecialUse::Inbox), 1001),
        );
        let archive = mk("Archive");
        folders.insert(
            archive.clone(),
            MailboxFolder::new(archive, Some(SpecialUse::Archive), 1002),
        );
        let sent = mk("Sent");
        folders.insert(
            sent.clone(),
            MailboxFolder::new(sent, Some(SpecialUse::Sent), 1003),
        );
        let drafts = mk("Drafts");
        folders.insert(
            drafts.clone(),
            MailboxFolder::new(drafts, Some(SpecialUse::Drafts), 1004),
        );
        let trash = mk("Trash");
        folders.insert(
            trash.clone(),
            MailboxFolder::new(trash, Some(SpecialUse::Trash), 1005),
        );
        let junk = mk("Junk");
        folders.insert(
            junk.clone(),
            MailboxFolder::new(junk, Some(SpecialUse::Junk), 1006),
        );
        let (idle_tx, _) = broadcast::channel(64);
        Self {
            inner: Arc::new(Mutex::new(ShadowState {
                folders,
                command_log: Vec::new(),
                state_counter: 1,
                jmap_cannot_calc_once: false,
            })),
            faults: Arc::new(FaultInjector::default()),
            profile: Arc::new(Mutex::new(profile)),
            idle_tx,
        }
    }

    pub fn profile(&self) -> ImapProfile {
        self.profile.lock().map(|p| p.clone()).unwrap_or_default()
    }

    pub fn update_profile(&self, f: impl FnOnce(&mut ImapProfile)) {
        if let Ok(mut p) = self.profile.lock() {
            f(&mut p);
        }
    }

    pub fn faults(&self) -> &FaultInjector {
        &self.faults
    }

    pub fn subscribe_idle(&self) -> broadcast::Receiver<String> {
        self.idle_tx.subscribe()
    }

    pub fn notify_idle(&self, folder: &str) {
        let _ = self.idle_tx.send(folder.to_string());
    }

    pub fn record_command(&self, line: String) {
        if let Ok(mut guard) = self.inner.lock() {
            guard.command_log.push(line);
        }
    }

    pub fn command_log(&self) -> Vec<String> {
        self.inner
            .lock()
            .map(|g| g.command_log.clone())
            .unwrap_or_default()
    }

    pub fn clear_command_log(&self) {
        if let Ok(mut guard) = self.inner.lock() {
            guard.command_log.clear();
        }
    }

    pub fn jmap_state(&self) -> u64 {
        self.inner.lock().map(|g| g.state_counter).unwrap_or(1)
    }

    pub fn arm_jmap_cannot_calculate_changes(&self) {
        if let Ok(mut g) = self.inner.lock() {
            g.jmap_cannot_calc_once = true;
        }
    }

    pub fn take_jmap_cannot_calculate_changes(&self) -> bool {
        if let Ok(mut g) = self.inner.lock() {
            let val = g.jmap_cannot_calc_once;
            g.jmap_cannot_calc_once = false;
            val
        } else {
            false
        }
    }

    pub fn deliver(
        &self,
        folder: &str,
        raw: Vec<u8>,
        flags: &[&str],
        internal_date: &str,
    ) -> Option<u32> {
        let uid = {
            let mut guard = self.inner.lock().ok()?;
            let target = resolve_folder_key(&guard.folders, folder)?;
            let f = guard.folders.get_mut(&target)?;
            let uid = f.append(
                raw,
                flags.iter().map(|s| (*s).to_string()),
                internal_date.to_string(),
            );
            guard.state_counter += 1;
            uid
        };
        self.notify_idle(folder);
        Some(uid)
    }

    pub fn deliver_with_uid(
        &self,
        folder: &str,
        uid: u32,
        raw: Vec<u8>,
        flags: &[&str],
        internal_date: &str,
    ) -> Option<u32> {
        let assigned = {
            let mut guard = self.inner.lock().ok()?;
            let target = resolve_folder_key(&guard.folders, folder)?;
            let f = guard.folders.get_mut(&target)?;
            let assigned = f.append_with_uid(
                uid,
                raw,
                flags.iter().map(|s| (*s).to_string()),
                internal_date.to_string(),
            );
            guard.state_counter += 1;
            assigned
        };
        self.notify_idle(folder);
        Some(assigned)
    }

    pub fn set_flags_by_message_id(&self, folder: &str, message_id: &str, flags: &[&str]) -> bool {
        let Ok(mut guard) = self.inner.lock() else {
            return false;
        };
        let Some(target) = resolve_folder_key(&guard.folders, folder) else {
            return false;
        };
        let Some(f) = guard.folders.get_mut(&target) else {
            return false;
        };
        let norm = normalize_message_id(message_id);
        for msg in &mut f.messages {
            if msg.message_id.as_deref().map(normalize_message_id) == Some(norm.clone()) {
                msg.flags = flags.iter().map(|s| (*s).to_string()).collect();
                f.highest_modseq += 1;
                msg.modseq = f.highest_modseq;
                guard.state_counter += 1;
                return true;
            }
        }
        false
    }

    pub fn expunge_by_message_id(&self, folder: &str, message_id: &str) -> bool {
        let Ok(mut guard) = self.inner.lock() else {
            return false;
        };
        let Some(target) = resolve_folder_key(&guard.folders, folder) else {
            return false;
        };
        let Some(f) = guard.folders.get_mut(&target) else {
            return false;
        };
        let norm = normalize_message_id(message_id);
        let mut removed_uids = Vec::new();
        f.messages.retain(|m| {
            let matched = m.message_id.as_deref().map(normalize_message_id) == Some(norm.clone());
            if matched {
                removed_uids.push(m.uid);
            }
            !matched
        });
        if !removed_uids.is_empty() {
            f.highest_modseq += 1;
            let ms = f.highest_modseq;
            for uid in removed_uids {
                f.vanished.push((ms, uid));
            }
            guard.state_counter += 1;
            true
        } else {
            false
        }
    }

    pub fn expunge_seq(&self, folder: &str, seq_1based: usize) -> Option<u32> {
        let Ok(mut guard) = self.inner.lock() else {
            return None;
        };
        let target = resolve_folder_key(&guard.folders, folder)?;
        let f = guard.folders.get_mut(&target)?;
        if seq_1based == 0 || seq_1based > f.messages.len() {
            return None;
        }
        let removed = f.messages.remove(seq_1based - 1);
        f.highest_modseq += 1;
        let ms = f.highest_modseq;
        f.vanished.push((ms, removed.uid));
        guard.state_counter += 1;
        Some(removed.uid)
    }

    /// Increment `UIDVALIDITY` and renumber every UID in `folder`.
    pub fn bump_uidvalidity(&self, folder: &str) -> Option<u32> {
        let mut guard = self.inner.lock().ok()?;
        let target = resolve_folder_key(&guard.folders, folder)?;
        let f = guard.folders.get_mut(&target)?;
        f.uid_validity += 100;
        let mut next = 500;
        for msg in &mut f.messages {
            msg.uid = next;
            f.highest_modseq += 1;
            msg.modseq = f.highest_modseq;
            next += 1;
        }
        f.uid_next = next;
        f.vanished.clear();
        let uid_validity = f.uid_validity;
        guard.state_counter += 1;
        Some(uid_validity)
    }

    pub fn folder_snapshot(&self, folder: &str) -> Option<MailboxFolder> {
        let guard = self.inner.lock().ok()?;
        let target = resolve_folder_key(&guard.folders, folder)?;
        guard.folders.get(&target).cloned()
    }

    pub fn list_folders(&self) -> Vec<MailboxFolder> {
        self.inner
            .lock()
            .map(|g| g.folders.values().cloned().collect())
            .unwrap_or_default()
    }

    pub fn create_folder(&self, name: &str) -> bool {
        let Ok(mut guard) = self.inner.lock() else {
            return false;
        };
        if resolve_folder_key(&guard.folders, name).is_some() {
            return false;
        }
        let next_validity = 2000 + guard.folders.len() as u32;
        guard.folders.insert(
            name.to_string(),
            MailboxFolder::new(name, None, next_validity),
        );
        guard.state_counter += 1;
        true
    }

    pub fn delete_folder(&self, name: &str) -> bool {
        let Ok(mut guard) = self.inner.lock() else {
            return false;
        };
        if name.eq_ignore_ascii_case("INBOX") {
            return false;
        }
        let Some(key) = resolve_folder_key(&guard.folders, name) else {
            return false;
        };
        let removed = guard.folders.remove(&key).is_some();
        if removed {
            guard.state_counter += 1;
        }
        removed
    }

    pub fn rename_folder(&self, old_name: &str, new_name: &str) -> bool {
        let Ok(mut guard) = self.inner.lock() else {
            return false;
        };
        let Some(key) = resolve_folder_key(&guard.folders, old_name) else {
            return false;
        };
        if resolve_folder_key(&guard.folders, new_name).is_some() {
            return false;
        }
        if let Some(mut folder) = guard.folders.remove(&key) {
            folder.name = new_name.to_string();
            guard.folders.insert(new_name.to_string(), folder);
            guard.state_counter += 1;
            return true;
        }
        false
    }

    pub fn update_flags(
        &self,
        folder: &str,
        uids: &[u32],
        mode: FlagUpdateMode,
        flags: &[String],
    ) -> Vec<UpdatedFlagRow> {
        self.update_flags_conditional(folder, uids, mode, flags, None)
            .0
    }

    pub fn update_flags_conditional(
        &self,
        folder: &str,
        uids: &[u32],
        mode: FlagUpdateMode,
        flags: &[String],
        unchanged_since: Option<u64>,
    ) -> (Vec<UpdatedFlagRow>, Vec<u32>) {
        let Ok(mut guard) = self.inner.lock() else {
            return (Vec::new(), Vec::new());
        };
        let Some(key) = resolve_folder_key(&guard.folders, folder) else {
            return (Vec::new(), Vec::new());
        };
        let Some(f) = guard.folders.get_mut(&key) else {
            return (Vec::new(), Vec::new());
        };
        let mut updated = Vec::new();
        let mut modified_rejected = Vec::new();
        for (idx, msg) in f.messages.iter_mut().enumerate() {
            if !uids.contains(&msg.uid) {
                continue;
            }
            if let Some(limit) = unchanged_since {
                if msg.modseq > limit {
                    modified_rejected.push(msg.uid);
                    continue;
                }
            }
            match mode {
                FlagUpdateMode::Add => {
                    for fl in flags {
                        msg.flags.insert(fl.clone());
                    }
                }
                FlagUpdateMode::Remove => {
                    for fl in flags {
                        msg.flags
                            .retain(|existing| !existing.eq_ignore_ascii_case(fl));
                    }
                }
                FlagUpdateMode::Replace => {
                    msg.flags = flags.iter().cloned().collect();
                }
            }
            f.highest_modseq += 1;
            msg.modseq = f.highest_modseq;
            updated.push((
                idx + 1,
                msg.uid,
                msg.flags.iter().cloned().collect(),
                msg.modseq,
            ));
        }
        if !updated.is_empty() {
            guard.state_counter += 1;
        }
        (updated, modified_rejected)
    }

    pub fn copy_messages(
        &self,
        src_folder: &str,
        uids: &[u32],
        dst_folder: &str,
    ) -> Option<(u32, Vec<u32>, Vec<u32>)> {
        let mut guard = self.inner.lock().ok()?;
        let src_key = resolve_folder_key(&guard.folders, src_folder)?;
        let dst_key = resolve_folder_key(&guard.folders, dst_folder)?;
        let copies: Vec<StoredMessage> = guard
            .folders
            .get(&src_key)?
            .messages
            .iter()
            .filter(|m| uids.contains(&m.uid))
            .cloned()
            .collect();
        let dst = guard.folders.get_mut(&dst_key)?;
        let dst_validity = dst.uid_validity;
        let mut src_uids = Vec::new();
        let mut dst_uids = Vec::new();
        for msg in copies {
            src_uids.push(msg.uid);
            let new_uid = dst.append(msg.raw, msg.flags, msg.internal_date);
            dst_uids.push(new_uid);
        }
        guard.state_counter += 1;
        Some((dst_validity, src_uids, dst_uids))
    }

    pub fn move_messages(
        &self,
        src_folder: &str,
        uids: &[u32],
        dst_folder: &str,
    ) -> Option<MoveResult> {
        let (dst_validity, src_uids, dst_uids) =
            self.copy_messages(src_folder, uids, dst_folder)?;
        let mut guard = self.inner.lock().ok()?;
        let src_key = resolve_folder_key(&guard.folders, src_folder)?;
        let src = guard.folders.get_mut(&src_key)?;
        let mut expunged_seqs = Vec::new();
        let mut kept = Vec::with_capacity(src.messages.len());
        let mut seq = 1usize;
        src.highest_modseq += 1;
        let ms = src.highest_modseq;
        for msg in src.messages.drain(..) {
            if src_uids.contains(&msg.uid) {
                expunged_seqs.push(seq);
                src.vanished.push((ms, msg.uid));
            } else {
                kept.push(msg);
                seq += 1;
            }
        }
        src.messages = kept;
        guard.state_counter += 1;
        Some(MoveResult {
            dst_validity,
            src_uids,
            dst_uids,
            expunged_seqs,
        })
    }

    pub fn expunge(&self, folder: &str, uid_filter: Option<&[u32]>) -> Vec<usize> {
        let Ok(mut guard) = self.inner.lock() else {
            return Vec::new();
        };
        let Some(key) = resolve_folder_key(&guard.folders, folder) else {
            return Vec::new();
        };
        let Some(f) = guard.folders.get_mut(&key) else {
            return Vec::new();
        };
        let mut expunged_seqs = Vec::new();
        let mut removed_uids = Vec::new();
        let mut kept = Vec::with_capacity(f.messages.len());
        let mut seq = 1usize;
        for msg in f.messages.drain(..) {
            let deleted = msg
                .flags
                .iter()
                .any(|fl| fl.eq_ignore_ascii_case("\\Deleted"));
            let in_filter = uid_filter.is_none_or(|allowed| allowed.contains(&msg.uid));
            if deleted && in_filter {
                expunged_seqs.push(seq);
                removed_uids.push(msg.uid);
            } else {
                kept.push(msg);
                seq += 1;
            }
        }
        f.messages = kept;
        if !removed_uids.is_empty() {
            f.highest_modseq += 1;
            let ms = f.highest_modseq;
            for uid in removed_uids {
                f.vanished.push((ms, uid));
            }
            guard.state_counter += 1;
        }
        expunged_seqs
    }

    pub fn find_message_by_id(&self, message_id: &str) -> Vec<(String, StoredMessage)> {
        let Ok(guard) = self.inner.lock() else {
            return Vec::new();
        };
        let norm = normalize_message_id(message_id);
        let mut matches = Vec::new();
        for (name, folder) in &guard.folders {
            for msg in &folder.messages {
                if msg.message_id.as_deref().map(normalize_message_id) == Some(norm.clone()) {
                    matches.push((name.clone(), msg.clone()));
                }
            }
        }
        matches
    }
}

/// Updated sequence number, UID, resulting flags, and MODSEQ for one message.
pub type UpdatedFlagRow = (usize, u32, Vec<String>, u64);

/// Outcome of an atomic IMAP `MOVE` on the shadow mailbox store.
#[derive(Debug, Clone)]
pub struct MoveResult {
    pub dst_validity: u32,
    pub src_uids: Vec<u32>,
    pub dst_uids: Vec<u32>,
    pub expunged_seqs: Vec<usize>,
}

/// How `STORE` modifies flags on matched messages.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FlagUpdateMode {
    Add,
    Remove,
    Replace,
}

fn resolve_folder_key(
    folders: &BTreeMap<String, MailboxFolder>,
    requested: &str,
) -> Option<String> {
    if folders.contains_key(requested) {
        return Some(requested.to_string());
    }
    let decoded = decode_mutf7(requested);
    if folders.contains_key(&decoded) {
        return Some(decoded);
    }
    folders
        .keys()
        .find(|k| k.eq_ignore_ascii_case(requested) || k.eq_ignore_ascii_case(&decoded))
        .cloned()
}

/// Encode UTF-8 mailbox name into RFC 3501 §5.1.3 Modified UTF-7.
pub fn encode_mutf7(input: &str) -> String {
    let mut out = String::new();
    let mut non_ascii: Vec<u16> = Vec::new();
    let flush = |buf: &mut Vec<u16>, dst: &mut String| {
        if buf.is_empty() {
            return;
        }
        let mut bytes = Vec::with_capacity(buf.len() * 2);
        for &u in buf.iter() {
            bytes.push((u >> 8) as u8);
            bytes.push((u & 0xff) as u8);
        }
        use base64::Engine;
        let b64 = base64::engine::general_purpose::STANDARD_NO_PAD
            .encode(&bytes)
            .replace('/', ",");
        dst.push('&');
        dst.push_str(&b64);
        dst.push('-');
        buf.clear();
    };
    for ch in input.chars() {
        let cp = ch as u32;
        if (0x20..=0x7e).contains(&cp) {
            flush(&mut non_ascii, &mut out);
            if ch == '&' {
                out.push_str("&-");
            } else {
                out.push(ch);
            }
        } else {
            let mut u16buf = [0u16; 2];
            for &unit in ch.encode_utf16(&mut u16buf).iter() {
                non_ascii.push(unit);
            }
        }
    }
    flush(&mut non_ascii, &mut out);
    out
}

/// Decode RFC 3501 §5.1.3 Modified UTF-7 into UTF-8.
pub fn decode_mutf7(input: &str) -> String {
    let mut out = String::new();
    let bytes = input.as_bytes();
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] != b'&' {
            if let Some(ch) = input[i..].chars().next() {
                out.push(ch);
                i += ch.len_utf8();
            } else {
                break;
            }
            continue;
        }
        if i + 1 < bytes.len() && bytes[i + 1] == b'-' {
            out.push('&');
            i += 2;
            continue;
        }
        let start = i + 1;
        let Some(rel_end) = bytes[start..].iter().position(|&b| b == b'-') else {
            out.push_str(&input[i..]);
            break;
        };
        let encoded = &input[start..start + rel_end];
        let std_b64 = encoded.replace(',', "/");
        use base64::Engine;
        if let Ok(decoded_bytes) = base64::engine::general_purpose::STANDARD_NO_PAD.decode(&std_b64)
        {
            let mut units = Vec::with_capacity(decoded_bytes.len() / 2);
            let mut iter = decoded_bytes.iter();
            while let (Some(&hi), Some(&lo)) = (iter.next(), iter.next()) {
                units.push(u16::from_be_bytes([hi, lo]));
            }
            out.push_str(&String::from_utf16_lossy(&units));
        } else {
            out.push('&');
            out.push_str(encoded);
            out.push('-');
        }
        i = start + rel_end + 1;
    }
    out
}

/// Extract the `Message-ID` header value from a raw RFC 5322 message.
pub fn extract_message_id(raw: &[u8]) -> Option<String> {
    extract_header(raw, "message-id")
}

/// Extract a case-insensitive header value from a raw RFC 5322 message.
pub fn extract_header(raw: &[u8], target_name: &str) -> Option<String> {
    extract_all_headers(raw, target_name).into_iter().next()
}

/// Extract all occurrences of a case-insensitive header from a raw RFC 5322 message.
pub fn extract_all_headers(raw: &[u8], target_name: &str) -> Vec<String> {
    let text = String::from_utf8_lossy(raw);
    let header_block = text
        .split("\r\n\r\n")
        .next()
        .or_else(|| text.split("\n\n").next())
        .unwrap_or(&text);
    let mut results = Vec::new();
    let mut current_name: Option<String> = None;
    let mut current_val = String::new();
    for line in header_block.lines() {
        let line = line.trim_end_matches('\r');
        if line.starts_with(' ') || line.starts_with('\t') {
            if current_name.is_some() {
                current_val.push(' ');
                current_val.push_str(line.trim());
            }
            continue;
        }
        if let Some(name) = current_name.take() {
            if name.eq_ignore_ascii_case(target_name) {
                results.push(current_val.trim().to_string());
            }
            current_val.clear();
        }
        if let Some((name, val)) = line.split_once(':') {
            current_name = Some(name.trim().to_string());
            current_val = val.trim().to_string();
        }
    }
    if let Some(name) = current_name {
        if name.eq_ignore_ascii_case(target_name) {
            results.push(current_val.trim().to_string());
        }
    }
    results
}

/// Normalise a `Message-ID` by trimming surrounding whitespace and angle brackets.
pub fn normalize_message_id(id: &str) -> String {
    id.trim()
        .trim_start_matches('<')
        .trim_end_matches('>')
        .trim()
        .to_string()
}
