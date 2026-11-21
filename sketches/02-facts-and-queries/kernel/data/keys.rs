//! Entity kinds and identifiers: what this sketch adds to step 1.

/// The owner entity of an email address. Named by the address; the driver issues its
/// key and the kernel never uses it.
pub enum EmailAddress {}

/// The record of a payment at the provider. Named by the provider's payment ID.
pub enum ExternalPayment {}

// From step 1: User, ChatSession, Message, MessageId.
