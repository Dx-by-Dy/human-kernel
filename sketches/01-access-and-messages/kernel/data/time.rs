//! Moscow calendar days (R-COM-2).

use hk::{Instant, Value, rule};

/// Moscow time is UTC+03:00 with no daylight saving.
const MOSCOW_OFFSET_SECONDS: i64 = 10_800;
const DAY_SECONDS: i64 = 86_400;

/// A calendar date in Moscow time.
#[derive(Clone, Copy)]
pub struct MoscowDate {
    days_since_epoch: i64,
}
impl Value for MoscowDate {}

impl MoscowDate {
    /// The Moscow date of an instant.
    #[rule("R-COM-2")]
    pub(crate) fn of(at: Instant) -> Self {
        let local = at.seconds().saturating_add(MOSCOW_OFFSET_SECONDS);
        Self { days_since_epoch: local.div_euclid(DAY_SECONDS) }
    }

    /// 00:00 Moscow time of the next day: when this date ends.
    #[rule("R-COM-2")]
    pub(crate) fn end(self) -> Instant {
        let next_day = self.days_since_epoch.saturating_add(1);
        let local = next_day.saturating_mul(DAY_SECONDS);
        Instant::from_seconds(local.saturating_sub(MOSCOW_OFFSET_SECONDS))
    }

    pub(crate) fn is(self, other: MoscowDate) -> bool {
        self.days_since_epoch == other.days_since_epoch
    }
}
