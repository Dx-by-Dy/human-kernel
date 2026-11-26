//! The data of a coaching session (R-CHAT-1).

use alloc::string::String;
use alloc::vec::Vec;
use hk::{Instant, Key, Value, rule};
use serde::{Deserialize, Serialize};

use super::keys::{MessageId, User};
use super::profile::CoachProfile;
use super::text::{CoachText, MessageText};
use super::units::{DenialReason, Held};

/// Coaching sphere (R-COM-4). The variants are not visible outside the kernel.
#[derive(Clone, Copy, Serialize, Deserialize)]
#[serde(try_from = "String")]
pub struct Sphere(Kind);
impl Value for Sphere {}

// review: transport. Written in the form `Sphere::decode` reads.
#[derive(Clone, Copy, Serialize)]
#[serde(rename_all = "lowercase")]
enum Kind {
    Business,
    Career,
    Life,
    General,
}

pub struct UnknownSphere;

impl core::fmt::Display for UnknownSphere {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.write_str("unknown sphere")
    }
}

// review: construction. Restoring from storage goes through the decoder.
impl TryFrom<String> for Sphere {
    type Error = UnknownSphere;

    fn try_from(raw: String) -> Result<Self, UnknownSphere> {
        Self::decode(&raw)
    }
}

impl Sphere {
    // review: construction
    #[rule("R-COM-4")]
    pub fn decode(raw: &str) -> Result<Self, UnknownSphere> {
        match raw {
            "business" => Ok(Self(Kind::Business)),
            "career" => Ok(Self(Kind::Career)),
            "life" => Ok(Self(Kind::Life)),
            "general" => Ok(Self(Kind::General)),
            _ => Err(UnknownSphere),
        }
    }

    /// The name the client shows.
    pub(crate) fn name(self) -> &'static str {
        match self.0 {
            Kind::Business => "business",
            Kind::Career => "career",
            Kind::Life => "life",
            Kind::General => "general",
        }
    }
}

/// Owner, sphere, creation instant and the feed of a session.
#[derive(Clone, Serialize, Deserialize)]
pub struct Chat {
    owner: Key<User>,
    sphere: Sphere,
    created_at: Instant,
    feed: Vec<FeedItem>,
}
impl Value for Chat {}

/// One entry of the feed as the user sees it.
#[derive(Clone, Serialize, Deserialize)]
#[cfg_attr(any(test, feature = "testing"), derive(PartialEq, Debug))]
pub(crate) enum FeedItem {
    Message { id: MessageId, text: MessageText },
    Reply { to: MessageId, text: CoachText },
    CrisisHelp { to: MessageId },
    Rejected { id: MessageId, reason: DenialReason },
    Failed { id: MessageId },
}

impl Chat {
    pub(crate) fn new(owner: Key<User>, sphere: Sphere, created_at: Instant) -> Self {
        Self { owner, sphere, created_at, feed: Vec::new() }
    }

    pub(crate) fn owner(&self) -> Key<User> {
        self.owner
    }

    pub(crate) fn sphere(&self) -> Sphere {
        self.sphere
    }

    pub(crate) fn created_at(&self) -> Instant {
        self.created_at
    }

    pub(crate) fn feed(&self) -> &[FeedItem] {
        &self.feed
    }

    pub(crate) fn with_message(mut self, pending: &Pending) -> Self {
        self.feed.push(FeedItem::Message { id: pending.id, text: pending.text.clone() });
        self
    }

    pub(crate) fn with_rejection(mut self, pending: &Pending, reason: DenialReason) -> Self {
        self.feed.push(FeedItem::Rejected { id: pending.id, reason });
        self
    }

    pub(crate) fn with_crisis_help(mut self, accepted: &Accepted) -> Self {
        self.feed.push(FeedItem::CrisisHelp { to: accepted.id });
        self
    }

    pub(crate) fn with_reply(mut self, accepted: &Accepted, reply: CoachText) -> Self {
        self.feed.push(FeedItem::Reply { to: accepted.id, text: reply });
        self
    }

    pub(crate) fn with_failure(mut self, accepted: &Accepted) -> Self {
        self.feed.push(FeedItem::Failed { id: accepted.id });
        self
    }
}

/// A message waiting for a unit of the daily limit, with the profile as it was when the
/// message was sent (R-CHAT-7).
#[derive(Clone, Serialize, Deserialize)]
pub struct Pending {
    id: MessageId,
    text: MessageText,
    profile: Option<CoachProfile>,
}
impl Value for Pending {}

impl Pending {
    pub(crate) fn new(id: MessageId, text: MessageText, profile: Option<CoachProfile>) -> Self {
        Self { id, text, profile }
    }

    pub(crate) fn id(&self) -> MessageId {
        self.id
    }

    pub(crate) fn text(&self) -> &MessageText {
        &self.text
    }

    /// The message got its unit.
    pub(crate) fn accept(self, held: Held) -> Accepted {
        Accepted { id: self.id, held, profile: self.profile }
    }
}

/// A message that holds a unit and waits for the classifier or the coach. Its text
/// is already in the feed.
#[derive(Serialize, Deserialize)]
pub struct Accepted {
    id: MessageId,
    held: Held,
    profile: Option<CoachProfile>,
}
impl Value for Accepted {}

impl Accepted {
    pub(crate) fn id(&self) -> MessageId {
        self.id
    }

    pub(crate) fn held(&self) -> Held {
        self.held
    }

    pub(crate) fn profile(&self) -> Option<&CoachProfile> {
        self.profile.as_ref()
    }
}
