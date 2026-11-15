//! What the user sees about their access (R-TAR-1, R-TAR-2, R-TAR-7).

use hk::Instant;
use serde::Serialize;

use crate::calc::tariff::DAILY_LIMIT;
use crate::data::time::MoscowDate;
use crate::machines::access::{Access, State};

/// A snapshot for the client. The final word is still the access machine's (D20).
// Contracts are transparent by design, so `derive(Serialize)` is allowed here.
#[derive(Serialize)]
pub struct AccessView {
    /// "unconfirmed", "trial", "subscribed" or "free".
    pub regime: &'static str,
    /// Seconds of the trial left (R-TAR-1).
    pub trial_seconds_left: Option<i64>,
    /// Messages used and left today in the free regime (R-TAR-2).
    pub messages_used_today: Option<usize>,
    pub messages_left_today: Option<usize>,
    /// When the daily counter resets, as Unix seconds (R-TAR-2, R-TAR-7).
    pub resets_at: Option<i64>,
}

#[rule("R-TAR-1", "R-TAR-2")]
pub fn access_view(access: Option<&Access>, now: Instant) -> AccessView {
    match access.map(|access| &access.0) {
        None => AccessView::only("unconfirmed"),
        Some(State::Subscribed) => AccessView::only("subscribed"),
        Some(State::Trial { ends_at }) => AccessView {
            trial_seconds_left: Some(ends_at.seconds().saturating_sub(now.seconds()).max(0)),
            ..AccessView::only("trial")
        },
        Some(State::Free(usage)) => {
            let today = MoscowDate::of(now);
            let used = usage.used_on(today);
            AccessView {
                messages_used_today: Some(used),
                messages_left_today: Some(DAILY_LIMIT.saturating_sub(used)),
                resets_at: Some(today.end().seconds()),
                ..AccessView::only("free")
            }
        }
    }
}

impl AccessView {
    fn only(regime: &'static str) -> Self {
        Self {
            regime,
            trial_seconds_left: None,
            messages_used_today: None,
            messages_left_today: None,
            resets_at: None,
        }
    }
}
