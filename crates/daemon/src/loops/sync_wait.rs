use nix::time::ClockId;
use tokio::time::{sleep, Duration, Instant};

fn boot_time() -> Option<Duration> {
    #[cfg(target_os = "linux")]
    let clock = ClockId::CLOCK_BOOTTIME;
    #[cfg(target_os = "macos")]
    let clock = ClockId::from_raw(libc::CLOCK_MONOTONIC_RAW);
    #[cfg(not(any(target_os = "linux", target_os = "macos")))]
    let clock = ClockId::CLOCK_MONOTONIC;
    clock.now().ok().map(Duration::from)
}

pub(super) async fn until_due(wait: Duration) {
    wait_with_clock(wait, boot_time).await;
}

async fn wait_with_clock(wait: Duration, now: impl Fn() -> Option<Duration>) {
    let start = Instant::now();
    let Some(boot_start) = now() else {
        return sleep(wait).await;
    };
    let mut remaining = wait;
    while !remaining.is_zero() {
        sleep(remaining.min(Duration::from_secs(2))).await;
        let elapsed = now()
            .map(|current| current.saturating_sub(boot_start))
            .unwrap_or_default();
        remaining = wait.saturating_sub(elapsed.max(start.elapsed()));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn platform_clock_is_available() {
        assert!(boot_time().is_some());
    }

    async fn awake_time(wait_secs: u64, suspended_secs: u64) -> Duration {
        let start = Instant::now();
        wait_with_clock(Duration::from_secs(wait_secs), || {
            let awake = start.elapsed();
            let suspended = if awake.is_zero() { 0 } else { suspended_secs };
            Some(awake + Duration::from_secs(suspended))
        })
        .await;
        start.elapsed()
    }

    #[tokio::test(start_paused = true)]
    async fn overdue_poll_and_retry_run_within_two_seconds_of_resume() {
        for wait in [30, 60, 300, 3600] {
            assert!(awake_time(wait, 70_200).await <= Duration::from_secs(2));
        }
    }

    #[tokio::test(start_paused = true)]
    async fn short_sleep_only_consumes_elapsed_time_from_retry_after() {
        assert_eq!(awake_time(909, 600).await, Duration::from_secs(309));
    }

    #[tokio::test(start_paused = true)]
    async fn uninterrupted_poll_keeps_its_interval() {
        assert_eq!(awake_time(31, 0).await, Duration::from_secs(31));
    }

    #[tokio::test(start_paused = true)]
    async fn unavailable_boot_clock_still_polls_on_time() {
        let start = Instant::now();
        wait_with_clock(Duration::from_secs(60), || None).await;
        assert_eq!(start.elapsed(), Duration::from_secs(60));
    }
}
