//! Units of the daily limit as they travel between a session and the access machine.
//!
//! All of them are created only in the kernel: the shell cannot request, grant or
//! return a unit on its own.

use hk::{Instant, Key, Obligation, Value, Witness, rule};
use serde::{Deserialize, Serialize};

use super::keys::{ChatSession, MessageId, User};
use super::time::MoscowDate;

/// A session asks for a unit for one message. Created only by the session machine.
#[derive(Serialize, Deserialize)]
pub struct UnitRequest {
    user: Key<User>,
    session: Key<ChatSession>,
    message: MessageId,
    sent_at: Instant,
}
impl Witness for UnitRequest {}

impl UnitRequest {
    pub(crate) fn new(user: Key<User>, session: Key<ChatSession>, message: MessageId, sent_at: Instant) -> Self {
        Self { user, session, message, sent_at }
    }

    pub(crate) fn user(&self) -> Key<User> {
        self.user
    }

    pub(crate) fn message(&self) -> MessageId {
        self.message
    }

    /// The Moscow day the message was sent on. A counted unit belongs to this day
    /// even if the request is processed after midnight (R-TAR-2).
    pub(crate) fn sent_on(&self) -> MoscowDate {
        MoscowDate::of(self.sent_at)
    }
}

/// A unit granted for a message. It must not be lost: the session either keeps it
/// while the message is processed or gives it back (R-TAR-5).
#[derive(Serialize, Deserialize)]
pub struct Grant {
    user: Key<User>,
    session: Key<ChatSession>,
    message: MessageId,
}
impl Witness for Grant {}
impl Obligation for Grant {}

impl Grant {
    pub(crate) fn new(request: UnitRequest) -> Self {
        Self { user: request.user, session: request.session, message: request.message }
    }

    pub(crate) fn session(&self) -> Key<ChatSession> {
        self.session
    }

    pub(crate) fn message(&self) -> MessageId {
        self.message
    }

    /// The message keeps the unit while it is processed.
    pub(crate) fn hold(self) -> Held {
        Held { user: self.user, message: self.message }
    }
}

/// A unit held by a message in a session.
#[derive(Clone, Copy, Serialize, Deserialize)]
pub struct Held {
    user: Key<User>,
    message: MessageId,
}
impl Value for Held {}

/// A session gives a unit back. Created only by the session machine.
#[derive(Serialize, Deserialize)]
pub struct UnitRelease {
    user: Key<User>,
    message: MessageId,
}
impl Witness for UnitRelease {}

impl UnitRelease {
    /// Gives back the unit a message holds.
    pub(crate) fn of(held: Held) -> Self {
        Self { user: held.user, message: held.message }
    }

    /// Gives back a unit nobody needs any more.
    pub(crate) fn returning(grant: Grant) -> Self {
        Self { user: grant.user, message: grant.message }
    }

    pub(crate) fn user(&self) -> Key<User> {
        self.user
    }

    pub(crate) fn message(&self) -> MessageId {
        self.message
    }
}

/// Why a unit was refused.
#[derive(Clone, Copy, Serialize, Deserialize)]
#[cfg_attr(any(test, feature = "testing"), derive(PartialEq, Debug))]
pub struct DenialReason(pub(crate) Reason);
impl Value for DenialReason {}

#[derive(Clone, Copy, Serialize, Deserialize)]
#[cfg_attr(any(test, feature = "testing"), derive(PartialEq, Debug))]
pub(crate) enum Reason {
    /// No access before email confirmation (R-TAR-1, R-CHAT-4).
    EmailNotConfirmed,
    /// The daily limit is used up until `resets_at` (R-TAR-7).
    DailyLimitReached { resets_at: Instant },
}

impl DenialReason {
    /// The rejection code the client gets (R-TAR-7).
    pub(crate) fn code(self) -> &'static str {
        match self.0 {
            Reason::EmailNotConfirmed => "email_not_confirmed",
            Reason::DailyLimitReached { .. } => "daily_limit_reached",
        }
    }

    /// When the client may try again, if the reason has such a time (R-TAR-7).
    pub(crate) fn resets_at(self) -> Option<Instant> {
        match self.0 {
            Reason::EmailNotConfirmed => None,
            Reason::DailyLimitReached { resets_at } => Some(resets_at),
        }
    }
}

/// A refused unit, sent back to the session.
#[derive(Clone, Copy, Serialize, Deserialize)]
pub struct Denial {
    session: Key<ChatSession>,
    message: MessageId,
    reason: DenialReason,
}
impl Value for Denial {}

impl Denial {
    #[rule("R-TAR-1", "R-CHAT-4")]
    pub(crate) fn email_not_confirmed(request: UnitRequest) -> Self {
        Self::new(request, Reason::EmailNotConfirmed)
    }

    /// Refused until the end of the Moscow day the message was sent on.
    #[rule("R-TAR-7")]
    pub(crate) fn limit_reached(request: UnitRequest) -> Self {
        let resets_at = request.sent_on().end();
        Self::new(request, Reason::DailyLimitReached { resets_at })
    }

    fn new(request: UnitRequest, reason: Reason) -> Self {
        Self { session: request.session, message: request.message, reason: DenialReason(reason) }
    }

    pub(crate) fn session(&self) -> Key<ChatSession> {
        self.session
    }

    pub(crate) fn message(&self) -> MessageId {
        self.message
    }

    pub(crate) fn reason(&self) -> DenialReason {
        self.reason
    }
}
