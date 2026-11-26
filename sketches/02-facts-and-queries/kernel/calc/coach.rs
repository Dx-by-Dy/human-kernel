//! Data for the risk classifier and the coach model.
//!
//! Command data is transparent (D7): fields are private, getters return primitives.
//! The shell can read it but cannot build it.

use alloc::string::String;
use alloc::vec::Vec;
use hk::{Duration, Instant, Key, Payload, Witness, rule};
use hk_query::Rows;
use serde::{Deserialize, Serialize};

use crate::data::chat::{Accepted, Chat, FeedItem, Pending};
use crate::data::keys::{ChatSession, MessageId};
use crate::data::profile::CoachProfile;
use crate::machines::profile::Profile;

/// How long the classifier, and then the coach, may take to answer (R-CHAT-8).
const ANSWER_WAIT: Duration = Duration::seconds(300);

#[rule("R-CHAT-8")]
pub(crate) fn answer_deadline(asked_at: Instant) -> Instant {
    asked_at.saturating_add(ANSWER_WAIT)
}

/// What the risk classifier gets: the text of one message (R-CHAT-5).
#[derive(Serialize, Deserialize)]
pub struct RiskCheck {
    session: Key<ChatSession>,
    message: MessageId,
    text: String,
}
impl Witness for RiskCheck {}
impl Payload for RiskCheck {}

impl RiskCheck {
    pub(crate) fn new(session: Key<ChatSession>, pending: &Pending) -> Self {
        Self { session, message: pending.id(), text: pending.text().to_plain() }
    }

    pub fn session(&self) -> Key<ChatSession> {
        self.session
    }

    pub fn message(&self) -> MessageId {
        self.message
    }

    pub fn text(&self) -> &str {
        &self.text
    }
}

/// What the coach model gets (R-CHAT-7).
#[derive(Serialize, Deserialize)]
pub struct CoachPrompt {
    session: Key<ChatSession>,
    message: MessageId,
    profile: Option<CoachProfile>,
    lines: Vec<PromptLine>,
}
impl Witness for CoachPrompt {}
impl Payload for CoachPrompt {}

#[derive(Serialize, Deserialize)]
pub struct PromptLine {
    from_user: bool,
    text: String,
}

impl CoachPrompt {
    pub fn session(&self) -> Key<ChatSession> {
        self.session
    }

    pub fn message(&self) -> MessageId {
        self.message
    }

    pub fn lines(&self) -> &[PromptLine] {
        &self.lines
    }

    /// The user's name, if they gave one (R-PRF-2).
    pub fn profile_name(&self) -> Option<&str> {
        self.profile.as_ref().and_then(|profile| profile.name())
    }

    pub fn profile_spheres(&self) -> Vec<&'static str> {
        self.profile.as_ref().map(|profile| profile.spheres()).unwrap_or_default()
    }

    pub fn profile_context(&self) -> Option<&str> {
        self.profile.as_ref().and_then(|profile| profile.context())
    }
}

impl PromptLine {
    /// "user" or "coach", as the model expects.
    pub fn role(&self) -> &'static str {
        if self.from_user { "user" } else { "coach" }
    }

    pub fn text(&self) -> &str {
        &self.text
    }
}

/// R-CHAT-7, in part: the profile and the messages of the current session, the new one
/// included. The goal tree and summaries of closed sessions are stage 2 of the
/// requirements and not in this sketch.
#[rule("R-CHAT-7")]
pub(crate) fn coach_prompt(session: Key<ChatSession>, chat: &Chat, accepted: &Accepted) -> CoachPrompt {
    let lines = chat.feed().iter().filter_map(prompt_line).collect();
    CoachPrompt { session, message: accepted.id(), profile: accepted.profile().cloned(), lines }
}

/// The profile for the prompt from the answer of `profile_of`: at most one row.
#[rule("R-CHAT-7", "R-PRF-2")]
pub(crate) fn coach_profile(answer: &Rows<Profile>) -> Option<CoachProfile> {
    answer.iter().next().map(|(_, row)| row.profile().clone())
}

fn prompt_line(item: &FeedItem) -> Option<PromptLine> {
    match item {
        FeedItem::Message { text, .. } => Some(PromptLine { from_user: true, text: text.to_plain() }),
        FeedItem::Reply { text, .. } => Some(PromptLine { from_user: false, text: text.to_plain() }),
        // The user's text of every message, a crisis one included, stays in
        // later prompts as a Message entry; crisis help and status marks are not sent (R-CHAT-7).
        FeedItem::CrisisHelp { .. } | FeedItem::Rejected { .. } | FeedItem::Failed { .. } => None,
    }
}
