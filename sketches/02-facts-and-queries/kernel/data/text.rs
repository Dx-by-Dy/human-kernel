//! Message texts.
//!
//! A value with an invariant is written by `derive(Serialize)` and restored through its
//! decoder (`serde(try_from)`), so stored data passes the same checks as input (D58).

use alloc::string::String;
use hk::{Value, rule};
use serde::{Deserialize, Serialize};

/// The text of a user message: 1 to 4000 characters (R-CHAT-4).
#[derive(Clone, Serialize, Deserialize)]
#[serde(try_from = "String")]
#[cfg_attr(any(test, feature = "testing"), derive(PartialEq, Debug))]
pub struct MessageText(String);
impl Value for MessageText {}

pub enum TextError {
    Empty,
    TooLong,
}

impl core::fmt::Display for TextError {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.write_str(match self {
            TextError::Empty => "the text is empty",
            TextError::TooLong => "the text is longer than 4000 characters",
        })
    }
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

// review: construction. Restoring from storage goes through the decoder (D58).
impl TryFrom<String> for MessageText {
    type Error = TextError;

    fn try_from(raw: String) -> Result<Self, TextError> {
        Self::decode(raw)
    }
}

/// A reply of the coach model. Shown as is: there is no rule on it.
#[derive(Clone, Serialize, Deserialize)]
#[serde(from = "String")]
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

// review: construction. Restoring from storage goes through the decoder (D58).
impl From<String> for CoachText {
    fn from(raw: String) -> Self {
        Self::decode(raw)
    }
}
