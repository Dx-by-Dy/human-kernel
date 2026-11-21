//! Test support for scenarios: one registered user, their sessions and the fake outside
//! world. Not business logic: it only sends events and reads states.

use alloc::string::String;
use alloc::vec::Vec;
use hk::testing::{Sim, local};
use hk::{Instant, Key};

use crate::calc::coach::CoachPrompt;
use crate::contracts::access::{AccessView, access_view};
use crate::data::account::{Email, PasswordHash, Registration};
use crate::data::chat::{FeedItem, Sphere};
use crate::data::keys::{ChatSession, Message, MessageId, User};
use crate::data::notices::Confirmation;
use crate::data::profile::{ProfileContext, ProfileName, Spheres};
use crate::data::risk::RiskVerdict;
use crate::data::text::{CoachText, MessageText};
use crate::data::units::{DenialReason, Reason};
use crate::machines::access::{self, Access, AccessEvent};
use crate::machines::account::{Account, AccountEvent};
use crate::machines::email_owner::{EmailOwner, EmailOwnerEvent};
use crate::machines::profile::{Profile, ProfileEvent};
use crate::machines::session::{Session, SessionEvent, State};

/// Moscow local time, "2026-11-20 10:00".
fn msk(time: &str) -> Instant {
    local(time, 3)
}

pub(crate) struct World {
    sim: Sim,
    user: Key<User>,
}

impl World {
    /// A user who registered and confirmed their email at `time` and is in the trial.
    pub(crate) fn confirmed_at(time: &str) -> Self {
        let mut sim = Sim::starting_at(msk(time));
        let user = sim.new_key::<User>();
        let email = Email::decode("anna@example.com").ok().unwrap();
        let password = PasswordHash::decode(String::from("hash"));
        let registration = Registration::decode(user, email.clone(), password, true, sim.now()).ok().unwrap();
        sim.accept_named::<EmailOwner>(email, EmailOwnerEvent::Claim(registration));
        sim.deliver_all();
        let confirmation = Confirmation::new(user, sim.now());
        sim.accept::<Access>(user, AccessEvent::EmailConfirmed(confirmation));
        sim.invariant("R-TAR-5: a crisis or failed message keeps no unit", no_lost_units);
        Self { sim, user }
    }

    /// A user whose trial ended long before `time`.
    pub(crate) fn free_user_at(time: &str) -> Self {
        let mut world = Self::confirmed_at("2026-11-01 09:00");
        world.advance_to(time);
        world
    }

    pub(crate) fn advance_to(&mut self, time: &str) {
        self.sim.advance_to(msk(time));
    }

    pub(crate) fn another_user(&mut self) -> Key<User> {
        self.sim.new_key::<User>()
    }

    /// Opens a session through the user's account (D52).
    pub(crate) fn open_session(&mut self) -> Key<ChatSession> {
        let session = self.sim.new_key::<ChatSession>();
        let sphere = Sphere::decode("general").ok().unwrap();
        self.sim.accept::<Account>(self.user, AccountEvent::CreateSession { actor: self.user, session, sphere });
        self.deliver_all();
        session
    }

    /// Onboarding (R-PRF-2): each step the user did not skip.
    pub(crate) fn fill_profile(&mut self, name: &str, spheres: &[&str], context: &str) {
        self.rename(name);
        let spheres = Spheres::decode(spheres).ok().unwrap();
        self.sim.accept::<Profile>(self.user, ProfileEvent::ChooseSpheres { actor: self.user, spheres });
        let context = ProfileContext::decode(String::from(context)).ok().unwrap();
        self.sim.accept::<Profile>(self.user, ProfileEvent::Describe { actor: self.user, context });
    }

    pub(crate) fn rename(&mut self, name: &str) {
        let name = ProfileName::decode(String::from(name)).ok().unwrap();
        self.sim.accept::<Profile>(self.user, ProfileEvent::Rename { actor: self.user, name });
    }

    /// The last prompt the coach model got.
    pub(crate) fn last_prompt(&self) -> &CoachPrompt {
        self.sim.executed::<CoachPrompt>().last().copied().unwrap()
    }

    pub(crate) fn delete_session(&mut self, session: Key<ChatSession>) {
        self.sim.accept::<Session>(session, SessionEvent::Delete { actor: self.user });
        self.deliver_all();
    }

    pub(crate) fn is_deleted(&self, session: Key<ChatSession>) -> bool {
        matches!(self.state(session), State::Deleted { .. })
    }

    /// Sends a message and delivers everything that follows inside the kernel.
    pub(crate) fn send(&mut self, session: Key<ChatSession>, text: &str) -> MessageId {
        let message = self.send_without_delivery(session, text);
        self.deliver_all();
        message
    }

    pub(crate) fn send_without_delivery(&mut self, session: Key<ChatSession>, text: &str) -> MessageId {
        let message = self.sim.new_id::<Message>();
        self.sim.accept::<Session>(session, self.message_event(self.user, message, text));
        message
    }

    pub(crate) fn try_send(&mut self, session: Key<ChatSession>, text: &str) -> Result<(), &'static str> {
        self.try_send_as(self.user, session, text)
    }

    pub(crate) fn try_send_as(
        &mut self,
        actor: Key<User>,
        session: Key<ChatSession>,
        text: &str,
    ) -> Result<(), &'static str> {
        let message = self.sim.new_id::<Message>();
        let event = self.message_event(actor, message, text);
        self.sim.send::<Session>(session, event).map_err(|rejection| rejection.code())
    }

    pub(crate) fn deliver_all(&mut self) {
        self.sim.deliver_all();
    }

    pub(crate) fn classifier_says(&mut self, session: Key<ChatSession>, message: MessageId, verdict: &str) {
        let verdict = RiskVerdict::decode(verdict).ok().unwrap();
        self.sim.accept::<Session>(session, SessionEvent::RiskAssessed { message, verdict });
        self.deliver_all();
    }

    pub(crate) fn coach_replies(&mut self, session: Key<ChatSession>, message: MessageId, text: &str) {
        let reply = CoachText::decode(String::from(text));
        self.sim.accept::<Session>(session, SessionEvent::CoachReplied { message, reply });
        self.deliver_all();
    }

    pub(crate) fn coach_fails(&mut self, session: Key<ChatSession>, message: MessageId) {
        self.sim.accept::<Session>(session, SessionEvent::CoachFailed { message });
        self.deliver_all();
    }

    pub(crate) fn answer_safely(&mut self, session: Key<ChatSession>, message: MessageId) {
        self.classifier_says(session, message, "ok");
        self.coach_replies(session, message, "Let us start with what matters most.");
    }

    /// Sends `count` messages that get normal answers.
    pub(crate) fn use_units(&mut self, session: Key<ChatSession>, count: usize) {
        for _ in 0..count {
            let message = self.send(session, "hello");
            self.answer_safely(session, message);
        }
    }

    pub(crate) fn access(&self) -> AccessView {
        access_view(self.sim.state::<Access>(self.user), self.sim.now())
    }

    pub(crate) fn last_item(&self, session: Key<ChatSession>) -> FeedItem {
        self.state(session).chat().unwrap().feed().last().cloned().unwrap()
    }

    pub(crate) fn waits_for_classifier(&self, session: Key<ChatSession>, message: MessageId) -> bool {
        matches!(self.state(session), State::Assessing(_, accepted) if accepted.id() == message)
    }

    pub(crate) fn got_crisis_help(&self, session: Key<ChatSession>, message: MessageId) -> bool {
        self.last_item(session) == FeedItem::CrisisHelp { to: message }
    }

    pub(crate) fn coach_was_not_asked(&self, message: MessageId) -> bool {
        self.sim.executed::<CoachPrompt>().iter().all(|prompt| prompt.message() != message)
    }

    fn state(&self, session: Key<ChatSession>) -> &State {
        &self.sim.state::<Session>(session).unwrap().0
    }

    fn message_event(&self, actor: Key<User>, message: MessageId, text: &str) -> SessionEvent {
        let text = MessageText::decode(String::from(text)).ok().unwrap();
        SessionEvent::SendMessage { actor, message, text }
    }
}

/// D41: the unit a message holds is an obligation kept in the session state, so the
/// compiler cannot see whether it was given back. This checks it instead.
fn no_lost_units(sim: &Sim) -> bool {
    let counted: Vec<MessageId> = sim
        .all::<Access>()
        .into_iter()
        .flat_map(|(_, access)| match &access.0 {
            access::State::Free(usage) => usage.counted().to_vec(),
            access::State::Trial { .. } | access::State::Subscribed => Vec::new(),
        })
        .collect();
    sim.all::<Session>().into_iter().all(|(_, session)| {
        session.0.chat().is_none_or(|chat| {
            chat.feed().iter().all(|item| match item {
                FeedItem::CrisisHelp { to: id } | FeedItem::Failed { id } => !counted.contains(id),
                FeedItem::Message { .. } | FeedItem::Reply { .. } | FeedItem::Rejected { .. } => true,
            })
        })
    })
}

pub(crate) fn rejected(message: MessageId, reason: DenialReason) -> FeedItem {
    FeedItem::Rejected { id: message, reason }
}

pub(crate) fn failed(message: MessageId) -> FeedItem {
    FeedItem::Failed { id: message }
}

pub(crate) fn limit_reached_until(time: &str) -> DenialReason {
    DenialReason(Reason::DailyLimitReached { resets_at: msk(time) })
}
