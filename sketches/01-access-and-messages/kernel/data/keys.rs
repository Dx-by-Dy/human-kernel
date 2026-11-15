//! Entity kinds and identifiers.

use hk::Id;

/// Entity kinds. Used only as type parameters of `Key`: `Key<User>`, `Key<ChatSession>`.
pub enum User {}
pub enum ChatSession {}

/// What a `MessageId` names. A message is not an entity, it lives in a session.
pub enum Message {}

/// A message ID. The driver issues it when the user sends a message, so the shell
/// cannot give two messages one ID (D44). It also identifies the unit of the daily
/// limit reserved for that message.
pub type MessageId = Id<Message>;
