//! The risk classifier's verdict (R-CHAT-5).

use alloc::string::String;
use hk::{Value, rule};
use serde::{Deserialize, Serialize};

/// The verdict on one user message. The variants are not visible outside the kernel,
/// so the shell can pass a verdict on but cannot branch on it (README, finding 11).
#[derive(Clone, Copy, Serialize, Deserialize)]
#[serde(try_from = "String")]
pub struct RiskVerdict(pub(crate) Verdict);
impl Value for RiskVerdict {}

// review: transport. Written in the form `RiskVerdict::decode` reads.
#[derive(Clone, Copy, Serialize)]
pub(crate) enum Verdict {
    #[serde(rename = "ok")]
    Safe,
    #[serde(rename = "crisis")]
    Crisis,
}

pub struct UnknownVerdict;

impl core::fmt::Display for UnknownVerdict {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.write_str("unknown verdict")
    }
}

// review: construction. Restoring from storage goes through the decoder.
impl TryFrom<String> for RiskVerdict {
    type Error = UnknownVerdict;

    fn try_from(raw: String) -> Result<Self, UnknownVerdict> {
        Self::decode(&raw)
    }
}

impl RiskVerdict {
    /// Decodes the classifier's answer. Anything except "ok" and "crisis" is an error.
    // review: construction
    #[rule("R-CHAT-5")]
    pub fn decode(raw: &str) -> Result<Self, UnknownVerdict> {
        match raw {
            "ok" => Ok(Self(Verdict::Safe)),
            "crisis" => Ok(Self(Verdict::Crisis)),
            _ => Err(UnknownVerdict),
        }
    }
}
