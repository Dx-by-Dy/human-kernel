use alloc::string::String;
use alloc::vec::Vec;

use hk::{Contract, Key, Payload, Value, Witness, rule};
use serde::{Deserialize, Serialize};

use crate::machine::Order;

pub enum Customer {}

#[derive(Clone, Serialize, Deserialize)]
#[serde(try_from = "u64")]
pub struct Amount(u64);
impl Value for Amount {}

pub enum AmountError {
    Zero,
}

impl Amount {
    #[rule("R-ORD-1")]
    pub fn decode(raw: u64) -> Result<Self, AmountError> {
        match raw {
            0 => Err(AmountError::Zero),
            cents => Ok(Self(cents)),
        }
    }
}

impl TryFrom<u64> for Amount {
    type Error = AmountError;

    fn try_from(raw: u64) -> Result<Self, AmountError> {
        Self::decode(raw)
    }
}

#[derive(Serialize, Deserialize)]
#[serde(try_from = "String")]
pub struct Receipt(String);
impl Value for Receipt {}

pub enum ReceiptError {
    Empty,
}

impl Receipt {
    #[rule("R-ORD-2")]
    pub fn decode(raw: String) -> Result<Self, ReceiptError> {
        match raw.is_empty() {
            true => Err(ReceiptError::Empty),
            false => Ok(Self(raw)),
        }
    }
}

impl TryFrom<String> for Receipt {
    type Error = ReceiptError;

    fn try_from(raw: String) -> Result<Self, ReceiptError> {
        Self::decode(raw)
    }
}

/// What a customer sees of an order.
#[derive(Serialize)]
pub struct OrderView {
    pub status: &'static str,
    pub notes: Vec<Note>,
}
impl Contract for OrderView {}

#[derive(Serialize)]
pub struct Note {
    pub text: String,
}

#[rule("R-ORD-3")]
pub fn order_view(_order: &Order) -> OrderView {
    OrderView { status: "open", notes: Vec::new() }
}

/// What the warehouse ships: a witness, so it stays opaque.
#[derive(Serialize, Deserialize)]
pub struct Shipment {
    customer: Key<Customer>,
    lines: Vec<Line>,
}
impl Witness for Shipment {}
impl Payload for Shipment {}

#[derive(Serialize, Deserialize)]
pub struct Line {
    pub sku: String,
}

impl Shipment {
    pub fn lines(&self) -> &[Line] {
        &self.lines
    }
}

/// A notice to a customer.
#[derive(Serialize, Deserialize)]
pub struct Notice {
    text: String,
}
impl Witness for Notice {}
impl Payload for Notice {}

impl Notice {
    pub fn text(&self) -> &str {
        &self.text
    }
}
