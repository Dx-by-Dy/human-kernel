//! Message texts.
//!
//! `MessageText` shows the full codec form (D15). Other types in this sketch omit
//! their codecs.

use alloc::string::String;
use hk::{Value, rule};
use serde::{Serialize, Serializer};

/// The text of a user message: 1 to 4000 characters (R-CHAT-4).
#[derive(Clone)]
#[cfg_attr(any(test, feature = "testing"), derive(PartialEq, Debug))]
pub struct MessageText(String);
impl Value for MessageText {}

pub enum TextError {
    Empty,
    TooLong,
}

impl MessageText {
    // review: construction
    #[rule("R-CHAT-4")]
    pub fn decode(raw: String) -> Result<Self, TextError> {
        match raw.chars().count() {
            0 => Err(TextError::Empty),
            1..=4000 => Ok(Self(raw)),
            _ => Err(TextError::TooLong),
        }
    }

    /// The text for command data built inside the kernel.
    pub(crate) fn to_plain(&self) -> String {
        self.0.clone()
    }
}

// review: transport
impl Serialize for MessageText {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_str(&self.0)
    }
}

/// A reply of the coach model. Shown as is: there is no rule on it.
#[derive(Clone)]
#[cfg_attr(any(test, feature = "testing"), derive(PartialEq, Debug))]
pub struct CoachText(String);
impl Value for CoachText {}

impl CoachText {
    // review: construction
    pub fn decode(raw: String) -> Self {
        Self(raw)
    }

    pub(crate) fn to_plain(&self) -> String {
        self.0.clone()
    }
}
