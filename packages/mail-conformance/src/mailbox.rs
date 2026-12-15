//! Shadow mailbox state oracle and fault-injection controller.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};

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
}

/// One message stored in the shadow IMAP oracle.
#[derive(Debug, Clone)]
pub struct StoredMessage {
    pub uid: u32,
    pub modseq: u64,
    pub raw: Vec<u8>,
    pub flags: BTreeSet<String>,
    pub internal_date: String,
    pub message_id: Option<String>,
}

/// One folder in the shadow IMAP oracle.
#[derive(Debug, Clone)]
pub struct MailboxFolder {
    pub name: String,
    pub special_use: Option<SpecialUse>,
    pub uid_validity: u32,
    pub uid_next: u32,
    pub highest_modseq: u64,
    pub messages: Vec<StoredMessage>,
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
        }
    }

    pub fn append(
        &mut self,
        raw: Vec<u8>,
        flags: impl IntoIterator<Item = String>,
        internal_date: impl Into<String>,
    ) -> u32 {
        let uid = self.uid_next;
        self.uid_next += 1;
        self.highest_modseq += 1;
        let modseq = self.highest_modseq;
        let message_id = extract_message_id(&raw);
        let flags: BTreeSet<String> = flags.into_iter().collect();
        self.messages.push(StoredMessage {
            uid,
            modseq,
            raw,
            flags,
            internal_date: internal_date.into(),
            message_id,
        });
        uid
    }
}

/// Fault-injection controls applied by the loopback IMAP server.
#[derive(Debug, Default)]
pub struct FaultInjector {
    disconnect_after_fetch_calls: AtomicUsize,
    disconnect_armed: AtomicUsize,
}

impl FaultInjector {
    /// Drop the TCP connection on the `n`-th FETCH command once.
    pub fn arm_disconnect_on_fetch(&self, nth: usize) {
        self.disconnect_after_fetch_calls
            .store(nth.max(1), Ordering::SeqCst);
        self.disconnect_armed.store(1, Ordering::SeqCst);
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
}

/// Thread-safe shadow mailbox store shared between the IMAP server and test oracle.
#[derive(Debug, Clone)]
pub struct ShadowMailboxStore {
    inner: Arc<Mutex<ShadowState>>,
    faults: Arc<FaultInjector>,
}

#[derive(Debug)]
struct ShadowState {
    folders: BTreeMap<String, MailboxFolder>,
    command_log: Vec<String>,
}

impl Default for ShadowMailboxStore {
    fn default() -> Self {
        Self::new()
    }
}

impl ShadowMailboxStore {
    pub fn new() -> Self {
        let mut folders = BTreeMap::new();
        folders.insert(
            "INBOX".to_string(),
            MailboxFolder::new("INBOX", Some(SpecialUse::Inbox), 1001),
        );
        folders.insert(
            "Archive".to_string(),
            MailboxFolder::new("Archive", Some(SpecialUse::Archive), 1002),
        );
        folders.insert(
            "Sent".to_string(),
            MailboxFolder::new("Sent", Some(SpecialUse::Sent), 1003),
        );
        folders.insert(
            "Drafts".to_string(),
            MailboxFolder::new("Drafts", Some(SpecialUse::Drafts), 1004),
        );
        folders.insert(
            "Trash".to_string(),
            MailboxFolder::new("Trash", Some(SpecialUse::Trash), 1005),
        );
        folders.insert(
            "Junk".to_string(),
            MailboxFolder::new("Junk", Some(SpecialUse::Junk), 1006),
        );
        Self {
            inner: Arc::new(Mutex::new(ShadowState {
                folders,
                command_log: Vec::new(),
            })),
            faults: Arc::new(FaultInjector::default()),
        }
    }

    pub fn faults(&self) -> &FaultInjector {
        &self.faults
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

    pub fn deliver(
        &self,
        folder: &str,
        raw: Vec<u8>,
        flags: &[&str],
        internal_date: &str,
    ) -> Option<u32> {
        let mut guard = self.inner.lock().ok()?;
        let target = resolve_folder_key(&guard.folders, folder)?;
        let f = guard.folders.get_mut(&target)?;
        Some(f.append(
            raw,
            flags.iter().map(|s| (*s).to_string()),
            internal_date.to_string(),
        ))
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
        let before = f.messages.len();
        f.messages
            .retain(|m| m.message_id.as_deref().map(normalize_message_id) != Some(norm.clone()));
        if f.messages.len() < before {
            f.highest_modseq += 1;
            true
        } else {
            false
        }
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
        Some(f.uid_validity)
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
        guard.folders.remove(&key).is_some()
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
    ) -> Vec<(usize, u32, Vec<String>)> {
        let Ok(mut guard) = self.inner.lock() else {
            return Vec::new();
        };
        let Some(key) = resolve_folder_key(&guard.folders, folder) else {
            return Vec::new();
        };
        let Some(f) = guard.folders.get_mut(&key) else {
            return Vec::new();
        };
        let mut updated = Vec::new();
        for (idx, msg) in f.messages.iter_mut().enumerate() {
            if !uids.contains(&msg.uid) {
                continue;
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
            updated.push((idx + 1, msg.uid, msg.flags.iter().cloned().collect()));
        }
        updated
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
        for msg in src.messages.drain(..) {
            if src_uids.contains(&msg.uid) {
                expunged_seqs.push(seq);
            } else {
                kept.push(msg);
                seq += 1;
            }
        }
        src.messages = kept;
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
            } else {
                kept.push(msg);
                seq += 1;
            }
        }
        f.messages = kept;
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
    folders
        .keys()
        .find(|k| k.eq_ignore_ascii_case(requested))
        .cloned()
}

/// Extract the `Message-ID` header value from a raw RFC 5322 message.
pub fn extract_message_id(raw: &[u8]) -> Option<String> {
    extract_header(raw, "message-id")
}

/// Extract a case-insensitive header value from a raw RFC 5322 message.
pub fn extract_header(raw: &[u8], target_name: &str) -> Option<String> {
    let text = String::from_utf8_lossy(raw);
    let header_block = text
        .split("\r\n\r\n")
        .next()
        .or_else(|| text.split("\n\n").next())
        .unwrap_or(&text);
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
                return Some(current_val.trim().to_string());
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
            return Some(current_val.trim().to_string());
        }
    }
    None
}

/// Normalise a `Message-ID` by trimming surrounding whitespace and angle brackets.
pub fn normalize_message_id(id: &str) -> String {
    id.trim()
        .trim_start_matches('<')
        .trim_end_matches('>')
        .trim()
        .to_string()
}
