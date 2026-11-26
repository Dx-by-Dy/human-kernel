//! The chat session machine (R-CHAT-1, R-CHAT-3 to R-CHAT-6, R-CHAT-8, R-ACC-9).
//!
//! One message at a time:
//!
//! ```text
//!   Open --SendMessage--> Reserving --UnitGranted--> Assessing --safe--> Answering --CoachReplied--> Open
//!                            |                          |                    |
//!                            +--UnitDenied--> Open      +--crisis--> Open    +--CoachFailed--> Open
//!
//!   any state --Delete (by the owner) or Purge (from the owner's account)--> Deleted
//! ```
//!
//! Reserving asks the access machine for a unit (RequestUnit). Crisis, coach failure,
//! a missing answer and deleting the session give the unit back (ReleaseUnit). The
//! classifier and the coach each have 300 seconds to answer (AnswerDeadline timer);
//! after that the message fails.
//!
//! A session is created only by its owner's account, which keeps its key (D52).

use hk::{
    Decision, Identity, InconsistentLog, Input, Instant, Key, Lifecycle, Machine, Needs, guard, ignore, no_change,
    record, reject, rule,
};
use hk_query::{Column, Columns, Indexed};
use serde::{Deserialize, Serialize};

use crate::calc::coach::{CoachPrompt, RiskCheck, answer_deadline, coach_profile, coach_prompt};
use crate::data::account::{AccountDeleted, SessionOpened};
use crate::data::chat::{Accepted, Chat, Pending, Sphere};
use crate::data::keys::{ChatSession, MessageId, User};
use crate::data::risk::{RiskVerdict, Verdict::*};
use crate::data::text::{CoachText, MessageText};
use crate::data::units::{Denial, DenialReason, Grant, Held, UnitRelease, UnitRequest};
use crate::queries::profile_of;

#[derive(Serialize, Deserialize)]
pub struct Session(pub(crate) State);

#[derive(Serialize, Deserialize)]
pub(crate) enum State {
    /// Ready for the next message.
    Open(Chat),
    /// A message waits for a unit of the daily limit.
    Reserving(Chat, Pending),
    /// The message holds a unit and waits for the risk classifier.
    Assessing(Chat, Accepted),
    /// The message was judged safe and waits for the coach.
    Answering(Chat, Accepted),
    /// Messages and feed are gone (R-CHAT-3, R-ACC-9). Only the owner is kept, so that a
    /// later request from someone else still gets `not_your_session`.
    Deleted { owner: Key<User> },
}
use State::*;

impl State {
    /// The chat of a session that is not deleted.
    pub(crate) fn chat(&self) -> Option<&Chat> {
        match self {
            Open(chat) | Reserving(chat, _) | Assessing(chat, _) | Answering(chat, _) => Some(chat),
            Deleted { .. } => None,
        }
    }

    pub(crate) fn owner(&self) -> Key<User> {
        match self {
            Open(chat) | Reserving(chat, _) | Assessing(chat, _) | Answering(chat, _) => chat.owner(),
            Deleted { owner } => *owner,
        }
    }
}

#[derive(Serialize, Deserialize)]
pub enum SessionEvent {
    /// The owner's account opened this session (R-CHAT-1). Routed from the account
    /// machine, which keeps the key of every session it opens (D52).
    Create(SessionOpened),
    /// The user sends a message (R-CHAT-4).
    SendMessage {
        actor: Key<User>,
        message: MessageId,
        text: MessageText,
    },
    /// The access machine granted a unit for a message.
    UnitGranted(Grant),
    /// The access machine refused a unit.
    UnitDenied(Denial),
    /// The risk classifier answered.
    RiskAssessed {
        message: MessageId,
        verdict: RiskVerdict,
    },
    /// The coach model answered.
    CoachReplied {
        message: MessageId,
        reply: CoachText,
    },
    /// The coach model failed.
    CoachFailed {
        message: MessageId,
    },
    TimerFired(SessionTimer),
    /// The user deletes their session (R-CHAT-3).
    Delete {
        actor: Key<User>,
    },
    /// The owner's account was deleted (R-ACC-9). Routed from the account machine;
    /// never refused.
    Purge(AccountDeleted),
}
use SessionEvent::*;

pub enum SessionChange {
    /// The creation instant is the business time of the account's step: the event is
    /// routed, so the session's step runs later (D43).
    Created {
        owner: Key<User>,
        sphere: Sphere,
        at: Instant,
    },
    MessageSubmitted(Pending),
    MessageAccepted(Held),
    MessageRejected(DenialReason),
    CrisisAnswered,
    RiskCleared,
    CoachAnswered(CoachText),
    MessageFailed,
    SessionDeleted,
}
use SessionChange::*;

pub enum SessionCommand {
    RequestUnit(UnitRequest),
    ReleaseUnit(UnitRelease),
    AssessRisk(RiskCheck),
    AskCoach(CoachPrompt),
}
use SessionCommand::*;

pub enum SessionRejection {
    NoSuchSession,
    NotYourSession,
    MessageInFlight,
}
use SessionRejection::*;

impl SessionRejection {
    /// The error code the API returns (REQUIREMENTS, "Interface and environment").
    pub fn code(&self) -> &'static str {
        match self {
            NoSuchSession => "no_such_session",
            NotYourSession => "not_your_session",
            MessageInFlight => "message_in_flight",
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub enum SessionTimer {
    /// The classifier or the coach has to answer about this message by then (R-CHAT-8).
    AnswerDeadline(MessageId),
}
impl Identity for SessionTimer {}
use SessionTimer::*;

impl Machine for Session {
    type Key = Key<ChatSession>;
    type Event = SessionEvent;
    type Change = SessionChange;
    type Command = SessionCommand;
    type Timer = SessionTimer;
    type Rejection = SessionRejection;

    fn fired(timer: SessionTimer, _due: Instant) -> SessionEvent {
        TimerFired(timer)
    }

    // A message takes the sender's profile with it, for the coach prompt. The
    // sender is the only user the event names; the owner check comes in `decide` (R-CHAT-7).
    fn needs(_session: &Key<ChatSession>, event: &SessionEvent) -> Needs {
        match event {
            SendMessage { actor, .. } => Needs::query(profile_of(*actor)),
            Create(_)
            | UnitGranted(_)
            | UnitDenied(_)
            | RiskAssessed { .. }
            | CoachReplied { .. }
            | CoachFailed { .. }
            | TimerFired(_)
            | Delete { .. }
            | Purge(_) => Needs::nothing(),
        }
    }
}

// ---- guards ------------------------------------------------------------------------

#[guard]
#[rule("R-CHAT-3", "R-CHAT-4")]
fn owned_by(state: &State, actor: &Key<User>) -> bool {
    state.owner() == *actor
}

/// Whether the deleted account is the owner's. Another account may hold this key if
/// the shell put it into that account's request (README, finding 14).
#[guard]
#[rule("R-ACC-9")]
fn purged_by_owner(state: &State, deleted: &AccountDeleted) -> bool {
    state.owner() == deleted.owner()
}

/// Whether an answer from the access machine is about the message that waits for it.
#[guard]
fn awaits_unit(pending: &Pending, message: MessageId) -> bool {
    pending.id() == message
}

/// Whether an answer from the classifier or the coach is about the current message.
#[guard]
fn awaits_answer(accepted: &Accepted, message: MessageId) -> bool {
    accepted.id() == message
}

// ---- decisions and applications ----------------------------------------------------

impl Lifecycle for Session {
    #[rule("R-CHAT-1")]
    fn decide_new(input: Input<Self>) -> Decision<Self> {
        match input.event {
            // The account opened this session for its owner.
            Create(opened) => {
                record(Created { owner: opened.owner(), sphere: opened.sphere(), at: opened.at() }).because("R-CHAT-1")
            }
            SendMessage { .. } => reject(NoSuchSession),
            // A unit for a session that does not exist is not needed and goes back.
            UnitGranted(grant) => no_change().emit(ReleaseUnit(UnitRelease::returning(grant))),
            UnitDenied(_) => ignore(),
            RiskAssessed { .. } => ignore(),
            CoachReplied { .. } => ignore(),
            CoachFailed { .. } => ignore(),
            TimerFired(_) => ignore(),
            Delete { .. } => reject(NoSuchSession),
            // The account was deleted before this session was created: nothing to purge.
            // The account routes `Create` before `Purge`, and routes keep their order
            // (D54), so this comes only for a key the account never opened.
            Purge(_) => ignore(),
        }
    }

    #[rule("R-CHAT-3", "R-CHAT-4", "R-CHAT-5", "R-CHAT-6", "R-CHAT-8", "R-TAR-5", "R-ACC-9")]
    fn decide(&self, input: Input<Self>) -> Decision<Self> {
        match (&self.0, input.event) {
            // Only the owner writes to a session, in any state (README, finding 5).
            (state, SendMessage { actor, .. }) if !owned_by(state, &actor) => {
                reject(NotYourSession).because("R-CHAT-4")
            }
            // The message waits for a unit of the daily limit,
            // with the profile as it is now.
            (Open(chat), SendMessage { actor, message, text }) => {
                let profile = coach_profile(input.facts.get(&profile_of(actor)));
                let request = UnitRequest::new(chat.owner(), input.key, message, input.now);
                record(MessageSubmitted(Pending::new(message, text, profile)))
                    .because("R-CHAT-4")
                    .because("R-CHAT-7")
                    .emit(RequestUnit(request))
            }
            // One message at a time.
            (Reserving(..) | Assessing(..) | Answering(..), SendMessage { .. }) => {
                reject(MessageInFlight).because("R-CHAT-4")
            }
            // A deleted session takes no messages.
            (Deleted { .. }, SendMessage { .. }) => reject(NoSuchSession).because("R-CHAT-3"),

            // A repeated `Create` is routed, and a routed event is never refused (D45, item 4).
            (Open(_) | Reserving(..) | Assessing(..) | Answering(..) | Deleted { .. }, Create(_)) => ignore(),

            // With a unit, the message goes to the risk classifier first.
            (Reserving(_, pending), UnitGranted(grant)) if awaits_unit(pending, grant.message()) => {
                record(MessageAccepted(grant.hold()))
                    .because("R-CHAT-5")
                    .because("R-CHAT-8")
                    .emit(AssessRisk(RiskCheck::new(input.key, pending)))
                    .schedule(AnswerDeadline(pending.id()), answer_deadline(input.now))
            }
            // A unit for any other message is not needed and goes back.
            (Open(_) | Reserving(..) | Assessing(..) | Answering(..) | Deleted { .. }, UnitGranted(grant)) => {
                no_change().because("R-TAR-5").emit(ReleaseUnit(UnitRelease::returning(grant)))
            }

            // The refusal and its reason appear in the feed.
            (Reserving(_, pending), UnitDenied(denial)) if awaits_unit(pending, denial.message()) => {
                record(MessageRejected(denial.reason())).because("R-TAR-7")
            }
            (Open(_) | Reserving(..) | Assessing(..) | Answering(..) | Deleted { .. }, UnitDenied(_)) => ignore(),

            // A crisis gets the fixed help message, no coaching, and the unit goes back.
            (Assessing(_, accepted), RiskAssessed { message, verdict: RiskVerdict(Crisis) })
                if awaits_answer(accepted, message) =>
            {
                record(CrisisAnswered)
                    .because("R-CHAT-5")
                    .because("R-TAR-5")
                    .emit(ReleaseUnit(UnitRelease::of(accepted.held())))
                    .cancel(AnswerDeadline(message))
            }
            // A safe message goes to the coach, who gets its own 300 seconds.
            (Assessing(chat, accepted), RiskAssessed { message, verdict: RiskVerdict(Safe) })
                if awaits_answer(accepted, message) =>
            {
                record(RiskCleared)
                    .because("R-CHAT-6")
                    .because("R-CHAT-8")
                    .emit(AskCoach(coach_prompt(input.key, chat, accepted)))
                    .schedule(AnswerDeadline(message), answer_deadline(input.now))
            }
            (Open(_) | Reserving(..) | Assessing(..) | Answering(..) | Deleted { .. }, RiskAssessed { .. }) => ignore(),

            (Answering(_, accepted), CoachReplied { message, reply }) if awaits_answer(accepted, message) => {
                record(CoachAnswered(reply)).cancel(AnswerDeadline(message))
            }
            (Open(_) | Reserving(..) | Assessing(..) | Answering(..) | Deleted { .. }, CoachReplied { .. }) => ignore(),

            // A failed reply marks the message failed and gives the unit back.
            (Answering(_, accepted), CoachFailed { message }) if awaits_answer(accepted, message) => {
                record(MessageFailed)
                    .because("R-CHAT-6")
                    .because("R-TAR-5")
                    .emit(ReleaseUnit(UnitRelease::of(accepted.held())))
                    .cancel(AnswerDeadline(message))
            }
            (Open(_) | Reserving(..) | Assessing(..) | Answering(..) | Deleted { .. }, CoachFailed { .. }) => ignore(),

            // No answer in time counts as a failure and gives the unit back.
            (Assessing(_, accepted) | Answering(_, accepted), TimerFired(AnswerDeadline(message)))
                if awaits_answer(accepted, message) =>
            {
                record(MessageFailed)
                    .because("R-CHAT-8")
                    .because("R-TAR-5")
                    .emit(ReleaseUnit(UnitRelease::of(accepted.held())))
            }
            (
                Open(_) | Reserving(..) | Assessing(..) | Answering(..) | Deleted { .. },
                TimerFired(AnswerDeadline(_)),
            ) => ignore(),

            // Only the owner deletes a session, in any state.
            (state, Delete { actor }) if !owned_by(state, &actor) => reject(NotYourSession).because("R-CHAT-3"),
            (Open(_) | Reserving(..), Delete { .. }) => record(SessionDeleted),
            // A message in flight gives its unit back; its late answers are ignored.
            (Assessing(_, accepted) | Answering(_, accepted), Delete { .. }) => record(SessionDeleted)
                .because("R-CHAT-3")
                .because("R-TAR-5")
                .emit(ReleaseUnit(UnitRelease::of(accepted.held())))
                .cancel(AnswerDeadline(accepted.id())),
            (Deleted { .. }, Delete { .. }) => reject(NoSuchSession),

            // The same when the owner's account goes. A purge from another account is ignored.
            (state, Purge(deleted)) if !purged_by_owner(state, &deleted) => ignore(),
            (Open(_) | Reserving(..), Purge(_)) => record(SessionDeleted).because("R-ACC-9"),
            (Assessing(_, accepted) | Answering(_, accepted), Purge(_)) => record(SessionDeleted)
                .because("R-ACC-9")
                .emit(ReleaseUnit(UnitRelease::of(accepted.held())))
                .cancel(AnswerDeadline(accepted.id())),
            (Deleted { .. }, Purge(_)) => ignore(),
        }
    }

    fn created(change: SessionChange) -> Result<Self, InconsistentLog> {
        match change {
            Created { owner, sphere, at } => Ok(Session(Open(Chat::new(owner, sphere, at)))),
            _ => Err(InconsistentLog),
        }
    }

    fn evolve(self, change: SessionChange) -> Result<Self, InconsistentLog> {
        let next = match (self.0, change) {
            (Open(chat), MessageSubmitted(pending)) => Reserving(chat.with_message(&pending), pending),
            (Reserving(chat, pending), MessageAccepted(held)) => Assessing(chat, pending.accept(held)),
            (Reserving(chat, pending), MessageRejected(reason)) => Open(chat.with_rejection(&pending, reason)),
            (Assessing(chat, accepted), CrisisAnswered) => Open(chat.with_crisis_help(&accepted)),
            (Assessing(chat, accepted), RiskCleared) => Answering(chat, accepted),
            (Answering(chat, accepted), CoachAnswered(reply)) => Open(chat.with_reply(&accepted, reply)),
            (Assessing(chat, accepted), MessageFailed) => Open(chat.with_failure(&accepted)),
            (Answering(chat, accepted), MessageFailed) => Open(chat.with_failure(&accepted)),
            (Open(chat) | Reserving(chat, _) | Assessing(chat, _) | Answering(chat, _), SessionDeleted) => {
                Deleted { owner: chat.owner() }
            }
            _ => return Err(InconsistentLog),
        };
        Ok(Session(next))
    }
}

// ---- the row for queries --------------------------------------------------------------

/// What queries see of a session: whose it is, when it was created and its sphere.
/// Nothing from the feed: no query in the kernel needs it.
#[derive(Serialize, Deserialize)]
pub struct SessionRow {
    owner: Key<User>,
    created_at: Instant,
    sphere: Sphere,
}

impl SessionRow {
    pub(crate) fn created_at(&self) -> Instant {
        self.created_at
    }

    pub(crate) fn sphere(&self) -> Sphere {
        self.sphere
    }
}

impl Indexed for Session {
    type Row = SessionRow;

    // A deleted session is in no list (R-CHAT-3, R-ACC-9).
    #[rule("R-CHAT-2", "R-CHAT-3", "R-ACC-9")]
    fn row(&self) -> Option<SessionRow> {
        match &self.0 {
            Open(chat) | Reserving(chat, _) | Assessing(chat, _) | Answering(chat, _) => {
                Some(SessionRow { owner: chat.owner(), created_at: chat.created_at(), sphere: chat.sphere() })
            }
            Deleted { .. } => None,
        }
    }

    /// The session list looks up by owner (R-CHAT-2).
    fn columns() -> Columns<SessionRow> {
        Columns::of(OWNER)
    }
}

pub const OWNER: Column<SessionRow, Key<User>> = Column::new("owner", |row| row.owner);
