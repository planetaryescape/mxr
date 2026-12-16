use crate::navigation::{classify, Nav, BROWSER_LAUNCH_PATH};
use std::sync::{Condvar, Mutex};
use std::time::{Duration, Instant};
use tauri::Url;

pub const HIDDEN_UNLOAD_DELAY: Duration = Duration::from_secs(60);

#[derive(Default)]
struct State {
    hidden: bool,
    generation: u64,
    unloaded_while_hidden: bool,
    pending_deadline: Option<(Instant, u64)>,
    timer_started: bool,
}

#[derive(Default)]
pub struct WindowLifecycle {
    state: Mutex<State>,
    wakeup: Condvar,
}

impl WindowLifecycle {
    pub fn mark_hidden(&self, delay: Duration) -> (u64, bool) {
        let mut state = self.state.lock().unwrap_or_else(|e| e.into_inner());
        state.generation = state.generation.wrapping_add(1);
        state.hidden = true;
        let generation = state.generation;
        state.pending_deadline = Some((Instant::now() + delay, generation));
        let should_spawn = !state.timer_started;
        state.timer_started = true;
        self.wakeup.notify_one();
        (generation, should_spawn)
    }

    pub fn mark_shown(&self) {
        let mut state = self.state.lock().unwrap_or_else(|e| e.into_inner());
        state.generation = state.generation.wrapping_add(1);
        state.hidden = false;
        state.unloaded_while_hidden = false;
        state.pending_deadline = None;
        self.wakeup.notify_one();
    }

    pub fn wait_for_next_due(&self) -> u64 {
        let mut state = self.state.lock().unwrap_or_else(|e| e.into_inner());
        loop {
            let Some((deadline, generation)) = state.pending_deadline else {
                state = self.wakeup.wait(state).unwrap_or_else(|e| e.into_inner());
                continue;
            };
            let now = Instant::now();
            if now >= deadline {
                state.pending_deadline = None;
                if state.hidden && state.generation == generation && !state.unloaded_while_hidden {
                    return generation;
                }
                continue;
            }
            let wait = deadline.saturating_duration_since(now);
            let (next, _) = self
                .wakeup
                .wait_timeout(state, wait)
                .unwrap_or_else(|e| e.into_inner());
            state = next;
        }
    }

    pub fn try_begin_unload(&self, generation: u64) -> bool {
        let mut state = self.state.lock().unwrap_or_else(|e| e.into_inner());
        if state.hidden && state.generation == generation && !state.unloaded_while_hidden {
            state.unloaded_while_hidden = true;
            true
        } else {
            false
        }
    }

    pub fn cancel_failed_unload(&self, generation: u64) {
        let mut state = self.state.lock().unwrap_or_else(|e| e.into_inner());
        if state.generation == generation {
            state.unloaded_while_hidden = false;
        }
    }

    pub fn is_unloaded_while_hidden(&self) -> bool {
        self.state
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .unloaded_while_hidden
    }
}

pub fn restorable_bridge_url(current: &Url, bridge: Option<&Url>) -> Option<Url> {
    let bridge = bridge?;
    if classify(current, Some(bridge)) != Nav::Allow {
        return None;
    }
    if current.origin() != bridge.origin() || current.path() == BROWSER_LAUNCH_PATH {
        return None;
    }
    Some(current.clone())
}

pub fn restore_navigation_target(
    launched_url: &Url,
    has_browser_code: bool,
    saved_url: Option<&Url>,
) -> Url {
    if has_browser_code {
        let mut navigate = launched_url.clone();
        navigate.set_path(BROWSER_LAUNCH_PATH);
        return navigate;
    }
    if let Some(saved) = saved_url {
        if restorable_bridge_url(saved, Some(launched_url)).is_some() {
            return saved.clone();
        }
    }
    launched_url.clone()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Arc;

    fn u(s: &str) -> Url {
        Url::parse(s).unwrap()
    }

    #[test]
    fn hide_then_show_cancels_stale_generation() {
        let lifecycle = WindowLifecycle::default();
        let (gen1, spawned1) = lifecycle.mark_hidden(Duration::from_secs(60));
        assert!(spawned1);
        lifecycle.mark_shown();
        assert!(!lifecycle.try_begin_unload(gen1));
        assert!(!lifecycle.is_unloaded_while_hidden());

        let (gen2, spawned2) = lifecycle.mark_hidden(Duration::from_secs(60));
        assert!(!spawned2);
        assert_ne!(gen1, gen2);
        assert!(!lifecycle.try_begin_unload(gen1));
        assert!(lifecycle.try_begin_unload(gen2));
        assert!(lifecycle.is_unloaded_while_hidden());
        assert!(!lifecycle.try_begin_unload(gen2));

        lifecycle.mark_shown();
        assert!(!lifecycle.is_unloaded_while_hidden());
    }

    #[test]
    fn failed_unload_resets_unloaded_flag_for_matching_generation() {
        let lifecycle = WindowLifecycle::default();
        let (gen1, _) = lifecycle.mark_hidden(Duration::from_secs(60));
        assert!(lifecycle.try_begin_unload(gen1));
        assert!(lifecycle.is_unloaded_while_hidden());
        lifecycle.cancel_failed_unload(gen1.wrapping_add(1));
        assert!(lifecycle.is_unloaded_while_hidden());
        lifecycle.cancel_failed_unload(gen1);
        assert!(!lifecycle.is_unloaded_while_hidden());
    }

    #[test]
    fn timer_wakes_with_active_generation_when_deadline_elapses() {
        let lifecycle = Arc::new(WindowLifecycle::default());
        let (gen1, _) = lifecycle.mark_hidden(Duration::from_millis(15));
        let worker = Arc::clone(&lifecycle);
        let handle = std::thread::spawn(move || worker.wait_for_next_due());
        let due = handle.join().unwrap();
        assert_eq!(due, gen1);
        assert!(lifecycle.try_begin_unload(due));
    }

    #[test]
    fn restorable_bridge_url_keeps_same_origin_routes_and_skips_down_or_launch() {
        let bridge = u("http://127.0.0.1:42829/");
        assert_eq!(
            restorable_bridge_url(&u("http://127.0.0.1:42829/m/inbox"), Some(&bridge)),
            Some(u("http://127.0.0.1:42829/m/inbox"))
        );
        assert_eq!(
            restorable_bridge_url(&u("tauri://localhost/down.html"), Some(&bridge)),
            None
        );
        assert_eq!(
            restorable_bridge_url(&u("http://127.0.0.1:9999/m/inbox"), Some(&bridge)),
            None
        );
        assert_eq!(
            restorable_bridge_url(
                &u("https://mail.example.test/api/v1/remote/browser-launch"),
                Some(&u("https://mail.example.test/"))
            ),
            None
        );
    }

    #[test]
    fn restore_navigation_target_prefers_saved_local_route_and_keeps_remote_launch() {
        let local = u("http://127.0.0.1:42829/");
        let saved = u("http://127.0.0.1:42829/t/thread-1");
        assert_eq!(
            restore_navigation_target(&local, false, Some(&saved)),
            saved
        );
        assert_eq!(
            restore_navigation_target(&u("http://127.0.0.1:42830/"), false, Some(&saved)),
            u("http://127.0.0.1:42830/")
        );

        let remote = u("https://mail.example.test/");
        let remote_saved = u("https://mail.example.test/m/inbox");
        assert_eq!(
            restore_navigation_target(&remote, true, Some(&remote_saved)),
            u("https://mail.example.test/api/v1/remote/browser-launch")
        );
    }
}
