//! Where step time comes from (D43). The kernel has no clock; the driver has this one.

use std::sync::{Arc, Mutex};
use std::time::{SystemTime, UNIX_EPOCH};

use hk_core::Instant;

pub trait Clock: Send + Sync + 'static {
    fn now(&self) -> Instant;
}

/// The system clock, in whole seconds.
pub struct SystemClock;

impl Clock for SystemClock {
    fn now(&self) -> Instant {
        let seconds = SystemTime::now().duration_since(UNIX_EPOCH).map(|since| since.as_secs()).unwrap_or(0);
        Instant::from_seconds(i64::try_from(seconds).unwrap_or(i64::MAX))
    }
}

/// A clock a test moves by hand. Clones share one time.
#[derive(Clone)]
pub struct ManualClock(Arc<Mutex<Instant>>);

impl ManualClock {
    pub fn starting_at(now: Instant) -> Self {
        Self(Arc::new(Mutex::new(now)))
    }

    /// Moves the clock to `at`. Time never goes back: an earlier `at` does nothing.
    pub fn advance_to(&self, at: Instant) {
        let mut now = self.0.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
        if at > *now {
            *now = at;
        }
    }
}

impl Clock for ManualClock {
    fn now(&self) -> Instant {
        *self.0.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
    }
}
