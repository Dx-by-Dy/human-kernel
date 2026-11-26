//! Notices from machines that are not in this sketch: account and subscription.
//! They are witnesses, so the shell cannot start a trial or a subscription on its own.

use hk::{Instant, Key, Witness};
use serde::{Deserialize, Serialize};

use super::keys::User;

/// The account machine reports that the user confirmed their email.
#[allow(dead_code)]
#[derive(Serialize, Deserialize)]
pub struct Confirmation {
    user: Key<User>,
    at: Instant,
}
impl Witness for Confirmation {}

// The account and subscription machines build these and route them by `user`; they
// are not in this slice, so here only scenarios build them.
#[allow(dead_code)]
impl Confirmation {
    pub(crate) fn new(user: Key<User>, at: Instant) -> Self {
        Self { user, at }
    }

    pub(crate) fn user(&self) -> Key<User> {
        self.user
    }

    /// When the email was confirmed. The trial starts here, not when the notice is
    /// processed (README, finding 9).
    pub(crate) fn at(&self) -> Instant {
        self.at
    }
}

/// The subscription machine reports that a subscription began or ended.
#[allow(dead_code)]
#[derive(Serialize, Deserialize)]
pub struct SubscriptionNotice {
    user: Key<User>,
}
impl Witness for SubscriptionNotice {}

// The account and subscription machines build these and route them by `user`; they
// are not in this slice, so here only scenarios build them.
#[allow(dead_code)]
impl SubscriptionNotice {
    pub(crate) fn new(user: Key<User>) -> Self {
        Self { user }
    }

    pub(crate) fn user(&self) -> Key<User> {
        self.user
    }
}
