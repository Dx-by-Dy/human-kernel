//! The chat session machine (R-CHAT-1, R-CHAT-4 to R-CHAT-6, R-CHAT-8).
//!
//! One message at a time:
//!
//! ```text
//!   Open --SendMessage--> Reserving --UnitGranted--> Assessing --safe--> Answering --CoachReplied--> Open
//!                            |                          |                    |
//!                            +--UnitDenied--> Open      +--crisis--> Open    +--CoachFailed--> Open
//! ```
//!
//! Reserving asks the access machine for a unit (RequestUnit). Crisis, coach failure
//! and a missing answer give the unit back (ReleaseUnit). The classifier and the coach
//! each have 300 seconds to answer (AnswerDeadline timer); after that the message fails.

use hk::{
    Decision, Identity, InconsistentLog, Input, Key, Lifecycle, Machine, guard, ignore, no_change, record, reject, rule,
};

use crate::calc::coach::{CoachPrompt, RiskCheck, answer_deadline, coach_prompt};
use crate::data::chat::{Accepted, Chat, Pending, Sphere};
use crate::data::keys::{ChatSession, MessageId, User};
use crate::data::risk::{RiskVerdict, Verdict::*};
use crate::data::text::{CoachText, MessageText};
use crate::data::units::{Denial, DenialReason, Grant, Held, UnitRelease, UnitRequest};

pub struct Session(pub(crate) State);

pub(crate) enum State {
    /// Ready for the next message.
    Open(Chat),
    /// A message waits for a unit of the daily limit.
    Reserving(Chat, Pending),
    /// The message holds a unit and waits for the risk classifier.
    Assessing(Chat, Accepted),
    /// The message was judged safe and waits for the coach.
    Answering(Chat, Accepted),
}
use State::*;

impl State {
    pub(crate) fn chat(&self) -> &Chat {
        match self {
            Open(chat) | Reserving(chat, _) | Assessing(chat, _) | Answering(chat, _) => chat,
        }
    }
}

pub enum SessionEvent {
    /// The user creates a session (R-CHAT-1).
    Create {
        actor: Key<User>,
        sphere: Sphere,
    },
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
}
use SessionEvent::*;

impl hk::Declares for SessionEvent {
    type Facts = ();
}

pub enum SessionChange {
    Created { owner: Key<User>, sphere: Sphere },
    MessageSubmitted(Pending),
    MessageAccepted(Held),
    MessageRejected(DenialReason),
    CrisisAnswered,
    RiskCleared,
    CoachAnswered(CoachText),
    MessageFailed,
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
    AlreadyExists,
    NotYourSession,
    MessageInFlight,
}
use SessionRejection::*;

impl SessionRejection {
    /// The error code the API returns (REQUIREMENTS, "Interface and environment").
    pub fn code(&self) -> &'static str {
        match self {
            NoSuchSession => "no_such_session",
            AlreadyExists => "session_already_exists",
            NotYourSession => "not_your_session",
            MessageInFlight => "message_in_flight",
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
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

    fn fired(timer: SessionTimer) -> SessionEvent {
        TimerFired(timer)
    }
}

// ---- guards ------------------------------------------------------------------------

#[guard]
#[rule("R-CHAT-4")]
fn owned_by(state: &State, actor: &Key<User>) -> bool {
    state.chat().owner() == *actor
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
            Create { actor, sphere } => record(Created { owner: actor, sphere }),
            SendMessage { .. } => reject(NoSuchSession),
            // A unit for a session that does not exist is not needed and goes back.
            UnitGranted(grant) => no_change().emit(ReleaseUnit(UnitRelease::returning(grant))),
            UnitDenied(_) => ignore(),
            RiskAssessed { .. } => ignore(),
            CoachReplied { .. } => ignore(),
            CoachFailed { .. } => ignore(),
            TimerFired(_) => ignore(),
        }
    }

    #[rule("R-CHAT-4", "R-CHAT-5", "R-CHAT-6", "R-CHAT-8", "R-TAR-5")]
    fn decide(&self, input: Input<Self>) -> Decision<Self> {
        match (&self.0, input.event) {
            // R-CHAT-4: only the owner writes to a session, in any state (README, finding 5).
            (state, SendMessage { actor, .. }) if !owned_by(state, &actor) => reject(NotYourSession),
            // R-CHAT-4: the message waits for a unit of the daily limit.
            (Open(chat), SendMessage { message, text, .. }) => {
                let request = UnitRequest::new(chat.owner(), input.key, message, input.now);
                record(MessageSubmitted(Pending::new(message, text))).emit(RequestUnit(request))
            }
            // R-CHAT-4: one message at a time.
            (Reserving(..) | Assessing(..) | Answering(..), SendMessage { .. }) => reject(MessageInFlight),

            (Open(_) | Reserving(..) | Assessing(..) | Answering(..), Create { .. }) => reject(AlreadyExists),

            // R-CHAT-5, R-CHAT-8: with a unit, the message goes to the risk classifier first.
            (Reserving(_, pending), UnitGranted(grant)) if awaits_unit(pending, grant.message()) => {
                record(MessageAccepted(grant.hold()))
                    .emit(AssessRisk(RiskCheck::new(input.key, pending)))
                    .schedule(AnswerDeadline(pending.id()), answer_deadline(input.now))
            }
            // R-TAR-5: a unit for any other message is not needed and goes back.
            (Open(_) | Reserving(..) | Assessing(..) | Answering(..), UnitGranted(grant)) => {
                no_change().emit(ReleaseUnit(UnitRelease::returning(grant)))
            }

            // R-TAR-7: the refusal and its reason appear in the feed.
            (Reserving(_, pending), UnitDenied(denial)) if awaits_unit(pending, denial.message()) => {
                record(MessageRejected(denial.reason()))
            }
            (Open(_) | Reserving(..) | Assessing(..) | Answering(..), UnitDenied(_)) => ignore(),

            // R-CHAT-5, R-TAR-5: a crisis gets the fixed help message, no coaching, and the unit goes back.
            (Assessing(_, accepted), RiskAssessed { message, verdict: RiskVerdict(Crisis) })
                if awaits_answer(accepted, message) =>
            {
                record(CrisisAnswered)
                    .emit(ReleaseUnit(UnitRelease::of(accepted.held())))
                    .cancel(AnswerDeadline(message))
            }
            // R-CHAT-6, R-CHAT-8: a safe message goes to the coach, who gets its own 300 seconds.
            (Assessing(chat, accepted), RiskAssessed { message, verdict: RiskVerdict(Safe) })
                if awaits_answer(accepted, message) =>
            {
                record(RiskCleared)
                    .emit(AskCoach(coach_prompt(input.key, chat, accepted.id())))
                    .schedule(AnswerDeadline(message), answer_deadline(input.now))
            }
            (Open(_) | Reserving(..) | Assessing(..) | Answering(..), RiskAssessed { .. }) => ignore(),

            (Answering(_, accepted), CoachReplied { message, reply }) if awaits_answer(accepted, message) => {
                record(CoachAnswered(reply)).cancel(AnswerDeadline(message))
            }
            (Open(_) | Reserving(..) | Assessing(..) | Answering(..), CoachReplied { .. }) => ignore(),

            // R-CHAT-6, R-TAR-5: a failed reply marks the message failed and gives the unit back.
            (Answering(_, accepted), CoachFailed { message }) if awaits_answer(accepted, message) => {
                record(MessageFailed)
                    .emit(ReleaseUnit(UnitRelease::of(accepted.held())))
                    .cancel(AnswerDeadline(message))
            }
            (Open(_) | Reserving(..) | Assessing(..) | Answering(..), CoachFailed { .. }) => ignore(),

            // R-CHAT-8, R-TAR-5: no answer in time counts as a failure and gives the unit back.
            (Assessing(_, accepted) | Answering(_, accepted), TimerFired(AnswerDeadline(message)))
                if awaits_answer(accepted, message) =>
            {
                record(MessageFailed).emit(ReleaseUnit(UnitRelease::of(accepted.held())))
            }
            (Open(_) | Reserving(..) | Assessing(..) | Answering(..), TimerFired(AnswerDeadline(_))) => ignore(),
        }
    }

    fn created(change: SessionChange) -> Result<Self, InconsistentLog> {
        match change {
            Created { owner, sphere } => Ok(Session(Open(Chat::new(owner, sphere)))),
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
            _ => return Err(InconsistentLog),
        };
        Ok(Session(next))
    }
}
