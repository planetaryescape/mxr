use mxr_core::types::IndexingPowerSaving;
use std::sync::Arc;
use std::time::Duration;
use tokio::time::Instant;

const PAUSE_AT_PERCENT: u8 = 20;
const REST_PER_WORK: u32 = 3;
const POWER_CHECK_INTERVAL: Duration = Duration::from_secs(30);

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum PowerState {
    #[default]
    Mains,
    Battery {
        percent: Option<u8>,
    },
}

impl PowerState {
    fn saving(self) -> Option<IndexingPowerSaving> {
        match self {
            Self::Mains => None,
            Self::Battery {
                percent: Some(percent),
            } if percent <= PAUSE_AT_PERCENT => Some(IndexingPowerSaving::Paused),
            Self::Battery { .. } => Some(IndexingPowerSaving::Slower),
        }
    }
}

pub type PowerReader = Arc<dyn Fn() -> PowerState + Send + Sync>;

pub struct IndexingPace {
    read_power: PowerReader,
    check_interval: Duration,
    saving: Option<IndexingPowerSaving>,
    next_check: Option<Instant>,
    rest_until: Option<Instant>,
}

impl IndexingPace {
    pub fn new(read_power: PowerReader) -> Self {
        Self {
            read_power,
            check_interval: POWER_CHECK_INTERVAL,
            saving: None,
            next_check: None,
            rest_until: None,
        }
    }

    pub fn checking_every(mut self, check_interval: Duration) -> Self {
        self.check_interval = check_interval;
        self
    }

    pub fn saving(&self) -> Option<IndexingPowerSaving> {
        self.saving
    }

    pub fn worked(&mut self, took: Duration) {
        self.rest_until = Some(Instant::now() + took * REST_PER_WORK);
    }

    pub async fn hold(&mut self) -> Option<Instant> {
        let now = Instant::now();
        let next_check = match self.next_check.filter(|next_check| *next_check > now) {
            Some(next_check) => next_check,
            None => {
                let read_power = Arc::clone(&self.read_power);
                let power = tokio::task::spawn_blocking(move || read_power())
                    .await
                    .unwrap_or_default();
                self.saving = power.saving();
                let next_check = now + self.check_interval;
                self.next_check = Some(next_check);
                next_check
            }
        };
        match self.saving? {
            IndexingPowerSaving::Paused => Some(next_check),
            IndexingPowerSaving::Slower => self
                .rest_until
                .filter(|rest_until| *rest_until > now)
                .map(|rest_until| rest_until.min(next_check)),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::sync::Mutex;

    struct FakePower {
        state: Mutex<PowerState>,
        reads: AtomicUsize,
    }

    impl FakePower {
        fn new(state: PowerState) -> Arc<Self> {
            Arc::new(Self {
                state: Mutex::new(state),
                reads: AtomicUsize::new(0),
            })
        }

        fn set(&self, state: PowerState) {
            *self.state.lock().expect("fake power") = state;
        }

        fn pace(self: &Arc<Self>) -> IndexingPace {
            let power = Arc::clone(self);
            IndexingPace::new(Arc::new(move || {
                power.reads.fetch_add(1, Ordering::SeqCst);
                *power.state.lock().expect("fake power")
            }))
        }
    }

    fn battery(percent: u8) -> PowerState {
        PowerState::Battery {
            percent: Some(percent),
        }
    }

    #[tokio::test(start_paused = true)]
    async fn mains_power_never_holds_work() {
        let mut pace = FakePower::new(PowerState::Mains).pace();
        pace.worked(Duration::from_secs(4));
        assert_eq!(pace.hold().await, None);
        assert_eq!(pace.saving(), None);
    }

    #[tokio::test(start_paused = true)]
    async fn battery_power_rests_three_times_as_long_as_it_worked() {
        let mut pace = FakePower::new(battery(80)).pace();
        assert_eq!(pace.hold().await, None);
        pace.worked(Duration::from_secs(4));
        let finished = Instant::now();
        assert_eq!(pace.hold().await, Some(finished + Duration::from_secs(12)));
        assert_eq!(pace.saving(), Some(IndexingPowerSaving::Slower));
        tokio::time::advance(Duration::from_secs(12)).await;
        assert_eq!(pace.hold().await, None);
    }

    #[tokio::test(start_paused = true)]
    async fn a_low_battery_pauses_and_mains_power_resumes_at_the_next_check() {
        let power = FakePower::new(battery(21));
        let mut pace = power.pace();
        assert_eq!(pace.hold().await, None);
        power.set(battery(20));
        tokio::time::advance(POWER_CHECK_INTERVAL).await;
        let until = pace.hold().await.expect("paused");
        assert_eq!(pace.saving(), Some(IndexingPowerSaving::Paused));
        power.set(PowerState::Mains);
        tokio::time::advance(until - Instant::now()).await;
        assert_eq!(pace.hold().await, None);
        assert_eq!(pace.saving(), None);
    }

    #[tokio::test(start_paused = true)]
    async fn a_long_rest_ends_soon_after_the_charger_is_connected() {
        let power = FakePower::new(battery(80));
        let mut pace = power.pace();
        assert_eq!(pace.hold().await, None);
        pace.worked(Duration::from_secs(60));
        let until = pace.hold().await.expect("resting");
        assert!(until <= Instant::now() + POWER_CHECK_INTERVAL);
        power.set(PowerState::Mains);
        tokio::time::advance(until - Instant::now()).await;
        assert_eq!(pace.hold().await, None);
    }

    #[tokio::test(start_paused = true)]
    async fn a_battery_with_no_reported_charge_slows_and_never_pauses() {
        let mut pace = FakePower::new(PowerState::Battery { percent: None }).pace();
        assert_eq!(pace.hold().await, None);
        assert_eq!(pace.saving(), Some(IndexingPowerSaving::Slower));
    }

    #[tokio::test(start_paused = true)]
    async fn power_is_read_once_per_interval() {
        let power = FakePower::new(battery(80));
        let mut pace = power.pace();
        for _ in 0..100 {
            pace.hold().await;
        }
        assert_eq!(power.reads.load(Ordering::SeqCst), 1);
        tokio::time::advance(POWER_CHECK_INTERVAL).await;
        pace.hold().await;
        assert_eq!(power.reads.load(Ordering::SeqCst), 2);
    }
}
