use alloc::string::String;

use hk::{Contract, Identity, Value, Witness, rule};
use serde::{Deserialize, Serialize};

pub enum Customer {}

#[derive(Clone, Serialize, Deserialize)]
#[serde(try_from = "String")]
pub struct Email(String);
impl Value for Email {}

impl Email {
    #[rule("R-SHOP-1")]
    pub fn decode(raw: String) -> Result<Self, EmailError> {
        Ok(Self(raw))
    }
}

impl TryFrom<String> for Email {
    type Error = EmailError;

    fn try_from(raw: String) -> Result<Self, EmailError> {
        Self::decode(raw)
    }
}

pub enum EmailError {
    Malformed,
}

/// Made only by a decision.
#[derive(Serialize, Deserialize)]
pub struct Approval {
    by: Email,
}
impl Witness for Approval {}

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub struct Ticket(u32);
impl Identity for Ticket {}

/// What a customer sees.
#[derive(Serialize)]
pub struct Basket {
    pub items: u32,
}
impl Contract for Basket {}
