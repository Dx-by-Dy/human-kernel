//! The daily limit counter (R-TAR-2, R-TAR-5).

use alloc::vec::Vec;
use hk::{Value, rule};
use serde::{Deserialize, Serialize};

use super::keys::MessageId;
use super::time::MoscowDate;

/// Units counted on the most recent Moscow day that had a reservation.
#[derive(Clone, Serialize, Deserialize)]
pub struct DailyUsage {
    day: Option<MoscowDate>,
    messages: Vec<MessageId>,
}
impl Value for DailyUsage {}

impl DailyUsage {
    pub(crate) fn empty() -> Self {
        Self { day: None, messages: Vec::new() }
    }

    /// Units used on `day`. Units of an earlier day do not count: the counter resets
    /// at 00:00 Moscow time.
    #[rule("R-TAR-2")]
    pub(crate) fn used_on(&self, day: MoscowDate) -> usize {
        match self.day {
            Some(counted) if counted.is(day) => self.messages.len(),
            Some(_) | None => 0,
        }
    }

    /// The usage after one more unit for `message` on `day`.
    #[rule("R-TAR-2")]
    pub(crate) fn reserve(&self, day: MoscowDate, message: MessageId) -> Self {
        let mut messages = match self.day {
            Some(counted) if counted.is(day) => self.messages.clone(),
            Some(_) | None => Vec::new(),
        };
        messages.push(message);
        Self { day: Some(day), messages }
    }

    /// Whether the unit of `message` is still counted. A unit of a day that has ended
    /// is either gone or no longer matters, so returning it has no effect on the new day.
    #[rule("R-TAR-5")]
    pub(crate) fn holds(&self, message: MessageId) -> bool {
        self.messages.contains(&message)
    }

    /// Messages whose units are in the counter, for the scenario invariant (D41).
    #[cfg(test)]
    pub(crate) fn counted(&self) -> &[MessageId] {
        &self.messages
    }

    /// The usage after the unit of `message` is given back.
    #[rule("R-TAR-5")]
    pub(crate) fn without(&self, message: MessageId) -> Self {
        let mut messages = self.messages.clone();
        messages.retain(|counted| *counted != message);
        Self { day: self.day, messages }
    }
}
