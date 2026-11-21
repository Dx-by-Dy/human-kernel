//! Entity kinds and identifiers.

use hk::Id;

/// Entity kinds. Used only as type parameters of `Key`: `Key<User>`, `Key<ChatSession>`.
pub enum User {}
pub enum ChatSession {}

/// The owner entity of an email address. Named by the address; the driver issues its
/// key and the kernel never uses it.
pub enum EmailAddress {}

/// The record of a payment at the provider. Named by the provider's payment ID.
pub enum ExternalPayment {}

/// What a `MessageId` names. A message is not an entity, it lives in a session.
pub enum Message {}

/// A message ID. The driver issues it when the user sends a message, so the shell
/// cannot give two messages one ID (D44). It also identifies the unit of the daily
/// limit reserved for that message.
pub type MessageId = Id<Message>;
