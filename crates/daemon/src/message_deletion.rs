//! Clears what lives outside SQLite once messages leave the store.
//!
//! The store delete takes every row derived from a message with it. Two
//! things it cannot reach: the semantic engine's in-memory index and the
//! files the daemon wrote for the message. The delete records each message
//! in `pending_message_forgets` in its own transaction; [`drain_pending_forgets`]
//! clears those. It runs after every delete, at startup and on a timer, so a
//! failed sync pass, a crash, or a file that could not be removed leaves the
//! work owed, not lost.

use crate::state::AppState;
use mxr_core::id::MessageId;
use parking_lot::Mutex;
use std::collections::{HashMap, HashSet};
use std::path::{Component, Path, PathBuf};
use std::time::Duration;
use tokio::sync::watch;

const DRAIN_BATCH: u32 = 1_000;
const DIRECT_PROBE_THRESHOLD: usize = 64;

const SEMANTIC_FORGET_TIMEOUT: Duration = Duration::from_secs(10);

pub(crate) const DRAIN_INTERVAL: Duration = Duration::from_secs(10 * 60);

struct ForgetDrainState {
    running: bool,
    recheck: bool,
    target_gen: u64,
    done_gen: u64,
}

pub(crate) struct ForgetDrainGate {
    state: Mutex<ForgetDrainState>,
    done_tx: watch::Sender<u64>,
}

impl Default for ForgetDrainGate {
    fn default() -> Self {
        let (done_tx, _) = watch::channel(0u64);
        Self {
            state: Mutex::new(ForgetDrainState {
                running: false,
                recheck: false,
                target_gen: 0,
                done_gen: 0,
            }),
            done_tx,
        }
    }
}

struct DrainRunnerGuard<'a> {
    gate: &'a ForgetDrainGate,
    active: bool,
}

impl Drop for DrainRunnerGuard<'_> {
    fn drop(&mut self) {
        if !self.active {
            return;
        }
        let mut guard = self.gate.state.lock();
        guard.running = false;
        self.gate.done_tx.send_modify(|value| *value += 1);
    }
}

pub(crate) async fn drain_pending_forgets(state: &AppState) {
    drain_pending_forgets_mode(state, true).await;
}

pub(crate) async fn drain_pending_forgets_coalesced(state: &AppState) {
    drain_pending_forgets_mode(state, false).await;
}

async fn drain_pending_forgets_mode(state: &AppState, wait_if_busy: bool) {
    let gate = &state.forget_drain;
    let mut wait_for = None;
    let mut pass_gen = loop {
        let step = {
            let mut guard = gate.state.lock();
            if let Some(target) = wait_for {
                if guard.done_gen >= target {
                    return;
                }
            }
            if !guard.running {
                guard.running = true;
                guard.recheck = false;
                if wait_for.is_none() {
                    guard.target_gen += 1;
                }
                Ok(guard.target_gen)
            } else {
                guard.recheck = true;
                let target = match wait_for {
                    Some(existing) => existing,
                    None => {
                        guard.target_gen += 1;
                        guard.target_gen
                    }
                };
                if !wait_if_busy {
                    return;
                }
                wait_for = Some(target);
                Err(gate.done_tx.subscribe())
            }
        };
        match step {
            Ok(gen_id) => break gen_id,
            Err(mut rx) => {
                if rx.changed().await.is_err() {
                    return;
                }
            }
        }
    };

    let mut runner = DrainRunnerGuard { gate, active: true };
    loop {
        drain_pending_forgets_once(state).await;
        let mut guard = gate.state.lock();
        guard.done_gen = guard.done_gen.max(pass_gen);
        gate.done_tx.send_modify(|value| *value += 1);
        if !guard.recheck {
            guard.running = false;
            runner.active = false;
            return;
        }
        guard.recheck = false;
        pass_gen = guard.target_gen;
    }
}

async fn drain_pending_forgets_once(state: &AppState) {
    loop {
        let message_ids = match state.store.list_pending_message_forgets(DRAIN_BATCH).await {
            Ok(ids) => ids,
            Err(error) => {
                tracing::warn!(%error, "could not read deleted messages owed cleanup");
                return;
            }
        };
        if message_ids.is_empty() {
            return;
        }
        let Some(failed) = forget_deleted_messages(state, &message_ids).await else {
            return;
        };
        let cleared = message_ids
            .iter()
            .filter(|id| !failed.contains(*id))
            .cloned()
            .collect::<Vec<_>>();
        if let Err(error) = state.store.clear_pending_message_forgets(&cleared).await {
            tracing::warn!(%error, "could not mark deleted messages cleared");
            return;
        }
        if !failed.is_empty() {
            let failed = failed.into_iter().collect::<Vec<_>>();
            match state.store.record_failed_message_forgets(&failed).await {
                Ok(0) => {}
                Ok(gave_up) => tracing::error!(
                    gave_up,
                    attempts = mxr_store::MAX_FORGET_ATTEMPTS,
                    "giving up on removing files of deleted messages; they stay on disk"
                ),
                Err(error) => {
                    tracing::warn!(%error, "could not record failed cleanups");
                    return;
                }
            }
        }
        if message_ids.len() < DRAIN_BATCH as usize {
            return;
        }
    }
}

/// Runs [`drain_pending_forgets_coalesced`] every [`DRAIN_INTERVAL`] until shutdown.
pub(crate) async fn drain_pending_forgets_periodically(
    state: std::sync::Arc<AppState>,
    mut shutdown: tokio::sync::watch::Receiver<bool>,
) {
    loop {
        if *shutdown.borrow() {
            return;
        }
        drain_pending_forgets_coalesced(&state).await;
        tokio::select! {
            () = tokio::time::sleep(DRAIN_INTERVAL) => {}
            changed = shutdown.changed() => {
                if changed.is_err() || *shutdown.borrow_and_update() {
                    return;
                }
            }
        }
    }
}

async fn forget_deleted_messages(
    state: &AppState,
    message_ids: &[MessageId],
) -> Option<HashSet<MessageId>> {
    let mut dirs = find_message_dirs(&state.attachment_dir(), message_ids).await?;
    let mut failed = HashSet::new();
    for message_id in message_ids {
        let Some(paths) = dirs.remove(message_id) else {
            continue;
        };
        let _cleanup = state.store.lock_message_cleanup().await;
        match state
            .store
            .existing_message_ids(std::slice::from_ref(message_id))
            .await
        {
            Ok(live) if live.is_empty() => {
                if !remove_dirs(paths).await {
                    failed.insert(message_id.clone());
                }
            }
            Ok(_) => {}
            Err(error) => {
                tracing::warn!(%error, "could not check a deleted message before its cleanup");
                failed.insert(message_id.clone());
            }
        }
    }

    let _cleanup = state.store.lock_message_cleanup().await;
    let live = match state.store.existing_message_ids(message_ids).await {
        Ok(live) => live,
        Err(error) => {
            tracing::warn!(%error, "could not check deleted messages before forgetting them");
            failed.extend(message_ids.iter().cloned());
            return Some(failed);
        }
    };
    let gone = message_ids
        .iter()
        .filter(|id| !live.contains(*id))
        .cloned()
        .collect::<Vec<_>>();
    if gone.is_empty() {
        return Some(failed);
    }
    {
        let mut cache = state.reply_context_cache.lock();
        for id in &gone {
            cache.remove(id);
        }
    }
    state.wrapped_cache_clear();
    match tokio::time::timeout(
        SEMANTIC_FORGET_TIMEOUT,
        state.semantic.forget_messages(&gone),
    )
    .await
    {
        Ok(Ok(())) => {}
        Ok(Err(error)) => tracing::warn!(
            messages = gone.len(),
            %error,
            "semantic index could not forget deleted messages"
        ),
        Err(_) => tracing::warn!(
            messages = gone.len(),
            "semantic index did not answer the forget in time; its next rebuild drops them"
        ),
    }
    Some(failed)
}

async fn find_message_dirs(
    attachment_dir: &Path,
    message_ids: &[MessageId],
) -> Option<HashMap<MessageId, Vec<PathBuf>>> {
    let roots = [
        attachment_dir.to_path_buf(),
        attachment_dir.join(crate::handler::HTML_ASSETS_DIR),
    ];
    if message_ids.len() <= DIRECT_PROBE_THRESHOLD {
        let ids: Vec<MessageId> = message_ids.to_vec();
        let result = tokio::task::spawn_blocking(move || {
            let mut found: HashMap<MessageId, Vec<PathBuf>> = HashMap::new();
            for message_id in ids {
                let name = message_id.as_str();
                let mut components = Path::new(&name).components();
                if !matches!(components.next(), Some(Component::Normal(_)))
                    || components.next().is_some()
                {
                    continue;
                }
                for root in &roots {
                    let path = root.join(&name);
                    match std::fs::symlink_metadata(&path) {
                        Ok(_) => {
                            found.entry(message_id.clone()).or_default().push(path);
                        }
                        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
                        Err(error) => {
                            tracing::warn!(path = %path.display(), %error, "could not stat attachment directory");
                            return None;
                        }
                    }
                }
            }
            Some(found)
        })
        .await;
        return match result {
            Ok(found) => found,
            Err(error) => {
                tracing::warn!(%error, "attachment probe task failed");
                None
            }
        };
    }

    let by_name: HashMap<String, MessageId> = message_ids
        .iter()
        .map(|id| (id.as_str(), id.clone()))
        .collect();
    let result = tokio::task::spawn_blocking(move || {
        let mut found: HashMap<MessageId, Vec<PathBuf>> = HashMap::new();
        for root in roots {
            let entries = match std::fs::read_dir(&root) {
                Ok(entries) => entries,
                Err(error) if error.kind() == std::io::ErrorKind::NotFound => continue,
                Err(error) => {
                    tracing::warn!(path = %root.display(), %error, "could not list attachment files");
                    return None;
                }
            };
            for entry in entries {
                let entry = match entry {
                    Ok(entry) => entry,
                    Err(error) => {
                        tracing::warn!(path = %root.display(), %error, "could not list attachment files");
                        return None;
                    }
                };
                if let Some(message_id) =
                    entry.file_name().to_str().and_then(|name| by_name.get(name))
                {
                    found
                        .entry(message_id.clone())
                        .or_default()
                        .push(entry.path());
                }
            }
        }
        Some(found)
    })
    .await;
    match result {
        Ok(found) => found,
        Err(error) => {
            tracing::warn!(%error, "attachment listing task failed");
            None
        }
    }
}

/// Removes one message's directories. Returns whether they are all gone; a
/// directory that no longer exists counts as removed.
async fn remove_dirs(paths: Vec<PathBuf>) -> bool {
    if paths.is_empty() {
        return true;
    }
    let result = tokio::task::spawn_blocking(move || {
        let mut removed = true;
        for path in paths {
            match std::fs::remove_dir_all(&path) {
                Ok(()) => {}
                Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
                Err(error) => {
                    tracing::warn!(
                        path = %path.display(),
                        %error,
                        "could not remove files of a deleted message"
                    );
                    removed = false;
                }
            }
        }
        removed
    })
    .await;
    result.unwrap_or_else(|error| {
        tracing::warn!(%error, "attachment cleanup task failed");
        false
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A delete whose sync pass failed afterwards, or whose daemon died
    /// before the fan-out ran, still has its files cleared by the next drain.
    #[tokio::test]
    async fn a_drain_clears_files_owed_by_an_earlier_delete() {
        let state = AppState::in_memory().await.unwrap();
        let attachments = tempfile::tempdir().unwrap();
        state.set_attachment_dir_for_tests(attachments.path().to_path_buf());
        let account_id = state.store.list_accounts().await.unwrap()[0].id.clone();
        let gone = crate::test_fixtures::TestEnvelopeBuilder::new()
            .account_id(account_id.clone())
            .provider_id("gone")
            .build();
        state.store.upsert_envelope(&gone).await.unwrap();
        let files = attachments.path().join(gone.id.as_str());
        std::fs::create_dir_all(&files).unwrap();
        state
            .store
            .delete_messages_and_derived(&account_id, &["gone".to_string()])
            .await
            .unwrap();
        assert!(files.exists());

        drain_pending_forgets(&state).await;

        assert!(!files.exists());
        assert!(state
            .store
            .list_pending_message_forgets(10)
            .await
            .unwrap()
            .is_empty());
    }

    /// A cleanup owed to a deleted message must not touch a new message that
    /// took the same id (an IMAP UID reused under the same folder): its
    /// files stay and the stale cleanup is dropped.
    #[tokio::test]
    async fn a_cleanup_owed_to_an_id_that_came_back_leaves_the_new_message_alone() {
        let state = AppState::in_memory().await.unwrap();
        let attachments = tempfile::tempdir().unwrap();
        state.set_attachment_dir_for_tests(attachments.path().to_path_buf());
        let account_id = state.store.list_accounts().await.unwrap()[0].id.clone();
        let reused = crate::test_fixtures::TestEnvelopeBuilder::new()
            .account_id(account_id.clone())
            .provider_id("INBOX:1")
            .build();
        state.store.upsert_envelope(&reused).await.unwrap();
        state
            .store
            .delete_messages_and_derived(&account_id, &["INBOX:1".to_string()])
            .await
            .unwrap();
        state.store.upsert_envelope(&reused).await.unwrap();
        let files = attachments.path().join(reused.id.as_str());
        std::fs::create_dir_all(&files).unwrap();
        std::fs::write(files.join("new.pdf"), b"pdf").unwrap();

        drain_pending_forgets(&state).await;

        assert!(
            files.join("new.pdf").exists(),
            "the new message's file was removed"
        );
        let owed: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM pending_message_forgets")
            .fetch_one(state.store.reader())
            .await
            .unwrap();
        assert_eq!(owed, 0, "the stale cleanup stayed owed");
    }

    /// A permission error leaves the files and the owed cleanup in place;
    /// the drain records a retry instead of clearing the row.
    #[cfg(unix)]
    #[tokio::test]
    async fn a_cleanup_that_cannot_remove_files_stays_owed() {
        use std::os::unix::fs::PermissionsExt;
        let state = AppState::in_memory().await.unwrap();
        let attachments = tempfile::tempdir().unwrap();
        state.set_attachment_dir_for_tests(attachments.path().to_path_buf());
        let account_id = state.store.list_accounts().await.unwrap()[0].id.clone();
        let gone = crate::test_fixtures::TestEnvelopeBuilder::new()
            .account_id(account_id.clone())
            .provider_id("gone")
            .build();
        state.store.upsert_envelope(&gone).await.unwrap();
        let files = attachments.path().join(gone.id.as_str());
        std::fs::create_dir_all(&files).unwrap();
        std::fs::write(files.join("invoice.pdf"), b"pdf").unwrap();
        state
            .store
            .delete_messages_and_derived(&account_id, &["gone".to_string()])
            .await
            .unwrap();
        std::fs::set_permissions(&files, std::fs::Permissions::from_mode(0o555)).unwrap();

        drain_pending_forgets(&state).await;

        std::fs::set_permissions(&files, std::fs::Permissions::from_mode(0o755)).unwrap();
        assert!(files.join("invoice.pdf").exists());
        let attempts: Vec<i64> = sqlx::query_scalar("SELECT attempts FROM pending_message_forgets")
            .fetch_all(state.store.reader())
            .await
            .unwrap();
        assert_eq!(attempts, vec![1], "the owed cleanup was dropped");
    }

    #[tokio::test]
    async fn coalesced_drains_single_flight_and_recheck_new_deletes() {
        let state = std::sync::Arc::new(AppState::in_memory().await.unwrap());
        let attachments = tempfile::tempdir().unwrap();
        state.set_attachment_dir_for_tests(attachments.path().to_path_buf());
        let account_id = state.store.list_accounts().await.unwrap()[0].id.clone();

        let first = crate::test_fixtures::TestEnvelopeBuilder::new()
            .account_id(account_id.clone())
            .provider_id("move-1")
            .build();
        let second = crate::test_fixtures::TestEnvelopeBuilder::new()
            .account_id(account_id.clone())
            .provider_id("move-2")
            .build();
        for msg in [&first, &second] {
            state.store.upsert_envelope(msg).await.unwrap();
            let dir = attachments.path().join(msg.id.as_str());
            std::fs::create_dir_all(&dir).unwrap();
            let asset_dir = attachments
                .path()
                .join(crate::handler::HTML_ASSETS_DIR)
                .join(msg.id.as_str());
            std::fs::create_dir_all(&asset_dir).unwrap();
        }
        state
            .store
            .delete_messages_and_derived(&account_id, &["move-1".to_string()])
            .await
            .unwrap();

        let hold = state.store.lock_message_cleanup().await;
        let active_state = state.clone();
        let active = tokio::spawn(async move {
            drain_pending_forgets_coalesced(&active_state).await;
        });
        tokio::task::yield_now().await;

        state
            .store
            .delete_messages_and_derived(&account_id, &["move-2".to_string()])
            .await
            .unwrap();
        drain_pending_forgets_coalesced(&state).await;

        drop(hold);
        active.await.unwrap();

        assert!(!attachments.path().join(first.id.as_str()).exists());
        assert!(!attachments.path().join(second.id.as_str()).exists());
        assert!(!attachments
            .path()
            .join(crate::handler::HTML_ASSETS_DIR)
            .join(second.id.as_str())
            .exists());
        assert!(state
            .store
            .list_pending_message_forgets(10)
            .await
            .unwrap()
            .is_empty());
    }

    #[tokio::test]
    async fn find_message_dirs_works_for_both_direct_probe_and_bulk_scan() {
        let attachments = tempfile::tempdir().unwrap();
        let small = vec![MessageId::new(), MessageId::new()];
        let kept = attachments.path().join(small[0].as_str());
        let html_kept = attachments
            .path()
            .join(crate::handler::HTML_ASSETS_DIR)
            .join(small[0].as_str());
        std::fs::create_dir_all(&kept).unwrap();
        std::fs::create_dir_all(&html_kept).unwrap();

        let probed = find_message_dirs(attachments.path(), &small)
            .await
            .expect("direct probe result");
        assert_eq!(probed.len(), 1);
        assert_eq!(probed[&small[0]].len(), 2);

        let mut bulk = Vec::with_capacity(DIRECT_PROBE_THRESHOLD + 5);
        bulk.extend(small.iter().cloned());
        for _ in 0..(DIRECT_PROBE_THRESHOLD + 3) {
            bulk.push(MessageId::new());
        }
        let scanned = find_message_dirs(attachments.path(), &bulk)
            .await
            .expect("bulk scan result");
        assert_eq!(scanned.len(), 1);
        assert_eq!(scanned[&small[0]].len(), 2);
    }
}
