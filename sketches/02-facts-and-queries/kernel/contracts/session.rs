//! What the user sees of a session (R-CHAT-1, R-CHAT-4 to R-CHAT-6, R-TAR-7).

use alloc::string::String;
use alloc::vec::Vec;
use hk::{Contract, Instant, rule};
use serde::Serialize;

use crate::data::chat::FeedItem;
use crate::data::keys::MessageId;
use crate::machines::session::{Session, State};

/// A snapshot for the client. The final word is still the session machine's (D20).
#[derive(Serialize)]
pub struct SessionView {
    /// "business", "career", "life" or "general" (R-COM-4).
    pub sphere: &'static str,
    /// Whether a message waits for its answer, so the next one would be refused (R-CHAT-4).
    pub answer_pending: bool,
    pub feed: Vec<FeedEntry>,
}
impl Contract for SessionView {}

/// One entry of the feed.
#[derive(Serialize)]
pub struct FeedEntry {
    /// "message", "reply", "crisis_help", "rejected" or "failed".
    pub kind: &'static str,
    /// The user message the entry is about.
    pub message: MessageId,
    /// The text of a message or a reply.
    pub text: Option<String>,
    /// Why a message was refused, as a rejection code (R-TAR-7).
    pub reason: Option<&'static str>,
    /// When the client may try again after a refusal (R-TAR-7).
    pub retry_at: Option<Instant>,
}

/// `None` for a deleted session: the client gets `no_such_session` (R-CHAT-3).
#[rule("R-CHAT-3", "R-CHAT-4", "R-TAR-7")]
pub fn session_view(session: &Session) -> Option<SessionView> {
    let chat = session.0.chat()?;
    Some(SessionView {
        sphere: chat.sphere().name(),
        answer_pending: match &session.0 {
            State::Open(_) | State::Deleted { .. } => false,
            State::Reserving(..) | State::Assessing(..) | State::Answering(..) => true,
        },
        feed: chat.feed().iter().map(feed_entry).collect(),
    })
}

fn feed_entry(item: &FeedItem) -> FeedEntry {
    match item {
        FeedItem::Message { id, text } => FeedEntry { text: Some(text.to_plain()), ..FeedEntry::only("message", *id) },
        FeedItem::Reply { to, text } => FeedEntry { text: Some(text.to_plain()), ..FeedEntry::only("reply", *to) },
        FeedItem::CrisisHelp { to } => FeedEntry::only("crisis_help", *to),
        FeedItem::Rejected { id, reason } => {
            FeedEntry { reason: Some(reason.code()), retry_at: reason.resets_at(), ..FeedEntry::only("rejected", *id) }
        }
        FeedItem::Failed { id } => FeedEntry::only("failed", *id),
    }
}

impl FeedEntry {
    fn only(kind: &'static str, message: MessageId) -> Self {
        Self { kind, message, text: None, reason: None, retry_at: None }
    }
}
