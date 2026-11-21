//! Tariff numbers and calculations.

use hk::{Duration, Instant, rule};

/// 72 hours of unlimited messages from email confirmation (R-TAR-1).
const TRIAL_LENGTH: Duration = Duration::hours(72);

/// Messages per Moscow calendar day in the free regime (R-TAR-2).
pub(crate) const DAILY_LIMIT: usize = 10;

#[rule("R-TAR-1")]
pub(crate) fn trial_end(confirmed_at: Instant) -> Instant {
    confirmed_at.saturating_add(TRIAL_LENGTH)
}
