//! Moscow calendar days (R-COM-2).

use alloc::format;
use alloc::string::String;
use hk::{Instant, Value, rule};
use serde::{Deserialize, Serialize};

/// Moscow time is UTC+03:00 with no daylight saving.
const MOSCOW_OFFSET_SECONDS: i64 = 10_800;
const DAY_SECONDS: i64 = 86_400;

/// A calendar date in Moscow time.
#[derive(Clone, Copy, Serialize, Deserialize)]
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

    /// The day before.
    pub(crate) fn previous(self) -> Self {
        Self { days_since_epoch: self.days_since_epoch.saturating_sub(1) }
    }

    /// The date as "2026-11-20" (R-CHAT-2).
    #[rule("R-CHAT-2")]
    pub(crate) fn iso(self) -> String {
        let (year, month, day) = civil_from_days(self.days_since_epoch);
        format!("{year:04}-{month:02}-{day:02}")
    }
}

/// Year, month and day of the proleptic Gregorian calendar for days since 1970-01-01
/// (Howard Hinnant's `civil_from_days`). A calendar calculation, not a business rule.
fn civil_from_days(days: i64) -> (i64, i64, i64) {
    let shifted = days.saturating_add(719_468);
    let era = shifted.div_euclid(146_097);
    let day_of_era = shifted.rem_euclid(146_097);
    let year_of_era = day_of_era
        .saturating_sub(day_of_era / 1460)
        .saturating_add(day_of_era / 36_524)
        .saturating_sub(day_of_era / 146_096)
        / 365;
    let day_of_year = day_of_era.saturating_sub(
        year_of_era.saturating_mul(365).saturating_add(year_of_era / 4).saturating_sub(year_of_era / 100),
    );
    let month_from_march = day_of_year.saturating_mul(5).saturating_add(2) / 153;
    let day = day_of_year.saturating_sub(month_from_march.saturating_mul(153).saturating_add(2) / 5).saturating_add(1);
    let month =
        if month_from_march < 10 { month_from_march.saturating_add(3) } else { month_from_march.saturating_sub(9) };
    let year = year_of_era.saturating_add(era.saturating_mul(400));
    let year = if month <= 2 { year.saturating_add(1) } else { year };
    (year, month, day)
}
