use crate::state::AppState;
use std::collections::HashSet;
use std::path::Path;
use tokio::time::{Duration, Instant};

#[cfg(target_os = "macos")]
mod windows;

const AT_MOST_EVERY: Duration = Duration::from_secs(10);

#[cfg(target_os = "macos")]
pub async fn raycast_loop(
    state: std::sync::Arc<AppState>,
    mut shutdown_rx: tokio::sync::watch::Receiver<bool>,
) {
    const LOOK_EVERY: Duration = Duration::from_secs(1);
    const FIND_EXTENSION_EVERY: Duration = Duration::from_secs(5 * 60);

    let Some(extensions) = dirs::home_dir().map(|home| home.join(".config/raycast/extensions"))
    else {
        return;
    };
    let mut raycast = Raycast::default();
    let mut installed = false;
    let mut extension_checked_at: Option<Instant> = None;
    loop {
        if extension_checked_at.is_none_or(|at| at.elapsed() >= FIND_EXTENSION_EVERY) {
            installed = extension_installed(&extensions);
            extension_checked_at = Some(Instant::now());
        }
        if installed {
            let look = tokio::task::spawn_blocking(|| windows::floating_windows_of("Raycast"));
            match look.await {
                Ok(showing) => {
                    if raycast.opened(showing, Instant::now()) {
                        wake_accounts(&state).await;
                    }
                }
                Err(error) => tracing::warn!(%error, "could not look for the Raycast window"),
            }
        }
        let wait = if installed {
            LOOK_EVERY
        } else {
            FIND_EXTENSION_EVERY
        };
        tokio::select! {
            () = tokio::time::sleep(wait) => {}
            changed = shutdown_rx.changed() => {
                if changed.is_err() || *shutdown_rx.borrow_and_update() {
                    return;
                }
            }
        }
    }
}

#[derive(Default)]
struct Raycast {
    showing: Option<HashSet<i64>>,
    last_opened: Option<Instant>,
}

impl Raycast {
    fn opened(&mut self, showing: HashSet<i64>, now: Instant) -> bool {
        let appeared = self
            .showing
            .as_ref()
            .is_some_and(|before| !showing.is_subset(before));
        self.showing = Some(showing);
        let due = self
            .last_opened
            .is_none_or(|last| now.duration_since(last) >= AT_MOST_EVERY);
        if appeared && due {
            self.last_opened = Some(now);
        }
        appeared && due
    }
}

pub(crate) fn extension_installed(extensions: &Path) -> bool {
    #[derive(serde::Deserialize)]
    struct Manifest {
        name: String,
        author: String,
    }
    let Ok(entries) = std::fs::read_dir(extensions) else {
        return false;
    };
    entries.flatten().any(|entry| {
        std::fs::read(entry.path().join("package.json"))
            .ok()
            .and_then(|text| serde_json::from_slice::<Manifest>(&text).ok())
            .is_some_and(|manifest| manifest.name == "mxr" && manifest.author == "bhekanik")
    })
}

async fn wake_accounts(state: &AppState) {
    let now = chrono::Utc::now();
    let waiting: HashSet<_> = match state.store.list_sync_runtime_statuses().await {
        Ok(statuses) => statuses
            .into_iter()
            .filter(|status| status.backoff_until.is_some_and(|until| until > now))
            .map(|status| status.account_id)
            .collect(),
        Err(error) => {
            tracing::warn!(%error, "could not read sync status after Raycast opened");
            return;
        }
    };
    for (account_id, _) in state.sync_provider_entries() {
        if !waiting.contains(&account_id) {
            tracing::debug!(account = %account_id, "Raycast opened; waking sync loop");
            state.idle_notify_for_account(&account_id).notify_one();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const LAUNCHER: i64 = 7;
    const NOTES: i64 = 9;

    fn at(start: Instant, seconds: u64) -> Instant {
        start + Duration::from_secs(seconds)
    }

    #[test]
    fn each_opening_counts_once_while_the_window_stays_up() {
        let start = Instant::now();
        let mut raycast = Raycast::default();
        assert!(!raycast.opened(HashSet::new(), start));
        assert!(raycast.opened(HashSet::from([LAUNCHER]), at(start, 1)));
        assert!(!raycast.opened(HashSet::from([LAUNCHER]), at(start, 30)));
        assert!(!raycast.opened(HashSet::new(), at(start, 31)));
        assert!(raycast.opened(HashSet::from([LAUNCHER]), at(start, 32)));
    }

    #[test]
    fn a_window_already_up_when_mxr_starts_is_not_an_opening() {
        let start = Instant::now();
        let mut raycast = Raycast::default();
        assert!(!raycast.opened(HashSet::from([LAUNCHER]), start));
        assert!(!raycast.opened(HashSet::from([LAUNCHER]), at(start, 1)));
    }

    #[test]
    fn the_launcher_counts_while_another_raycast_window_floats() {
        let start = Instant::now();
        let mut raycast = Raycast::default();
        assert!(!raycast.opened(HashSet::from([NOTES]), start));
        assert!(raycast.opened(HashSet::from([NOTES, LAUNCHER]), at(start, 1)));
    }

    #[test]
    fn opening_twice_within_ten_seconds_syncs_once() {
        let start = Instant::now();
        let mut raycast = Raycast::default();
        assert!(!raycast.opened(HashSet::new(), start));
        assert!(raycast.opened(HashSet::from([LAUNCHER]), at(start, 1)));
        assert!(!raycast.opened(HashSet::new(), at(start, 2)));
        assert!(!raycast.opened(HashSet::from([LAUNCHER]), at(start, 3)));
        assert!(!raycast.opened(HashSet::new(), at(start, 11)));
        assert!(raycast.opened(HashSet::from([LAUNCHER]), at(start, 12)));
    }

    #[test]
    fn only_the_mxr_extension_turns_the_check_on() {
        let home = tempfile::tempdir().unwrap();
        assert!(!extension_installed(&home.path().join("missing")));
        let install = |folder: &str, manifest: &str| {
            let folder = home.path().join(folder);
            std::fs::create_dir(&folder).unwrap();
            std::fs::write(folder.join("package.json"), manifest).unwrap();
        };
        install("slack", r#"{"name":"slack","author":"mommertf"}"#);
        install("broken", "{");
        install("other", r#"{"name":"mxr","author":"someone-else"}"#);
        assert!(!extension_installed(home.path()));
        install(
            "0e43920f-bbf6-4582-bc3f-5f63092c915f",
            r#"{"name":"mxr","author":"bhekanik","commands":[]}"#,
        );
        assert!(extension_installed(home.path()));
    }

    #[tokio::test]
    async fn opening_raycast_wakes_accounts_except_those_told_to_wait() {
        let state = AppState::in_memory().await.unwrap();
        let account_id = state.default_provider().account_id().clone();
        let notify = state.idle_notify_for_account(&account_id);
        let woken = || async {
            tokio::time::timeout(Duration::from_millis(50), notify.notified())
                .await
                .is_ok()
        };

        wake_accounts(&state).await;
        assert!(woken().await);

        let wait_until = |until| mxr_store::SyncRuntimeStatusUpdate {
            backoff_until: Some(Some(until)),
            ..Default::default()
        };
        let now = chrono::Utc::now();
        let minute = chrono::Duration::minutes(1);
        state
            .store
            .upsert_sync_runtime_status(&account_id, &wait_until(now + minute))
            .await
            .unwrap();
        wake_accounts(&state).await;
        assert!(!woken().await);

        state
            .store
            .upsert_sync_runtime_status(&account_id, &wait_until(now - minute))
            .await
            .unwrap();
        wake_accounts(&state).await;
        assert!(woken().await);
    }
}
