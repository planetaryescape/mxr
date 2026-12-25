use std::time::Duration;

const MAX_RATE_LIMIT_WAIT_SECS: u64 = 15 * 60;
#[cfg(not(test))]
pub(super) const PROVIDER_MUTATION_TIMEOUT: Duration = Duration::from_secs(60);
#[cfg(test)]
pub(super) const PROVIDER_MUTATION_TIMEOUT: Duration = Duration::from_millis(50);

pub(super) fn rate_limit_wait(retry_after_secs: u64) -> Duration {
    let secs = retry_after_secs.clamp(1, MAX_RATE_LIMIT_WAIT_SECS);
    #[cfg(test)]
    {
        Duration::from_millis(secs * 10)
    }
    #[cfg(not(test))]
    {
        Duration::from_secs(secs)
    }
}

pub(super) fn is_gone(message: &str) -> bool {
    let lower = message.to_lowercase();
    ["not found", "expunge", "does not exist", "no such message"]
        .iter()
        .any(|sign| lower.contains(sign))
}
