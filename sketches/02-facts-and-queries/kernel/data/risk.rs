//! The risk classifier's verdict (R-CHAT-5).

use hk::{Value, rule};

/// The verdict on one user message. The variants are not visible outside the kernel,
/// so the shell can pass a verdict on but cannot branch on it (README, finding 11).
#[derive(Clone, Copy)]
pub struct RiskVerdict(pub(crate) Verdict);
impl Value for RiskVerdict {}

#[derive(Clone, Copy)]
pub(crate) enum Verdict {
    Safe,
    Crisis,
}

pub struct UnknownVerdict;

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
