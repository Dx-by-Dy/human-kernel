use alloc::string::String;
use alloc::vec::Vec;

use hk::{Identity, Key, Obligation, Payload, Value, Witness, rule};
use serde::{Deserialize, Serialize};

pub enum Customer {}

/// B4: a value with a public constructor restored without it.
#[derive(Clone, Serialize, Deserialize)]
pub struct Sku(String); //~ hk::B4
impl Value for Sku {}

impl Sku {
    #[rule("R-ORD-1")]
    pub fn decode(raw: String) -> Result<Self, SkuError> {
        Ok(Self(raw))
    }
}

pub struct SkuError;

/// B4: restored through `try_from`, but the conversion skips the constructor.
#[derive(Clone, Serialize, Deserialize)]
#[serde(try_from = "String")]
pub struct Coupon(String); //~ hk::B4
impl Value for Coupon {}

impl Coupon {
    #[rule("R-ORD-1")]
    pub fn decode(raw: String) -> Result<Self, SkuError> {
        Ok(Self(raw))
    }
}

impl TryFrom<String> for Coupon {
    type Error = SkuError;

    fn try_from(raw: String) -> Result<Self, SkuError> {
        Ok(Coupon(raw))
    }
}

/// Fine: restored through its constructor.
#[derive(Clone, Serialize, Deserialize)]
#[serde(try_from = "String")]
pub struct Label(String);
impl Value for Label {}

impl Label {
    #[rule("R-ORD-1")]
    pub fn decode(raw: String) -> Result<Self, SkuError> {
        Ok(Self(raw))
    }

    pub(crate) fn text(&self) -> &str {
        &self.0
    }

    pub fn length(&self) -> usize { //~ hk::B5
        self.0.len()
    }

    pub fn shown(&self) -> &str { //~ hk::B5
        &self.0
    }
}

impl TryFrom<String> for Label {
    type Error = SkuError;

    fn try_from(raw: String) -> Result<Self, SkuError> {
        Label::decode(raw)
    }
}

/// B4: a witness made by a decoder, restored without it (D59, item 9).
#[derive(Serialize, Deserialize)]
pub struct Approval { //~ hk::B4
    by: Key<Customer>,
}
impl Witness for Approval {}

impl Approval {
    #[rule("R-ORD-2")]
    pub fn decode(by: Key<Customer>, approved: bool) -> Option<Self> {
        approved.then_some(Self { by })
    }
}

/// B1: a witness that copies.
#[derive(Clone, Serialize, Deserialize)] //~ hk::B1
pub struct Receipt {
    by: Key<Customer>,
}
impl Witness for Receipt {}

#[derive(Serialize, Deserialize)]
pub struct Token(u64);
impl Witness for Token {}
impl Copy for Token {} //~ hk::B1
impl Clone for Token { //~ hk::B1
    fn clone(&self) -> Self {
        *self
    }
}

/// B5: a value with a public field and an observing trait outside tests.
#[derive(Clone, Serialize, Deserialize)]
pub struct Weight {
    pub grams: u32, //~ hk::B5
}
impl Value for Weight {}
impl PartialEq for Weight { //~ hk::B5
    fn eq(&self, other: &Self) -> bool {
        self.grams == other.grams
    }
}
#[cfg(any(test, feature = "testing"))]
impl core::fmt::Debug for Weight {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.write_str("weight")
    }
}

/// Command data is transparent: public fields and getters are fine.
#[derive(Serialize, Deserialize)]
pub struct Parcel {
    pub to: String,
    lines: Vec<ParcelLine>,
}
impl Witness for Parcel {}
impl Payload for Parcel {}

impl Parcel {
    pub fn lines(&self) -> &[ParcelLine] {
        &self.lines
    }
}

#[derive(Serialize, Deserialize)]
pub struct ParcelLine {
    pub sku: String,
}

/// An obligation.
#[derive(Serialize, Deserialize)]
pub struct Hold {
    unit: u32,
}
impl Witness for Hold {}
impl Obligation for Hold {}

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub struct Ticket(u32);
impl Identity for Ticket {}

/// B3: public types of no kind.
pub struct Summary { //~ hk::B3
    pub lines: u32,
}

pub enum Mood { //~ hk::B3
    Happy,
}

pub(crate) struct Internal {
    lines: u32,
}
