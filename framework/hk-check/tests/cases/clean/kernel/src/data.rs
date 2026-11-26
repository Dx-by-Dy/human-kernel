use alloc::string::String;
use alloc::vec::Vec;

use hk::{Key, Obligation, Payload, Value, Witness, rule};
use serde::{Deserialize, Serialize};

pub enum Customer {}
pub enum OrderKind {}

/// A positive amount in cents.
#[derive(Clone, Copy, Serialize, Deserialize)]
#[serde(try_from = "u64")]
#[cfg_attr(any(test, feature = "testing"), derive(PartialEq, Debug))]
pub struct Amount(u64);
impl Value for Amount {}

pub enum AmountError {
    Zero,
}

impl AmountError {
    pub fn code(&self) -> &'static str {
        match self {
            AmountError::Zero => "zero_amount",
        }
    }
}

impl Amount {
    #[rule("R-ORD-1")]
    pub fn decode(raw: u64) -> Result<Self, AmountError> {
        match raw {
            0 => Err(AmountError::Zero),
            cents => Ok(Self(cents)),
        }
    }

    pub(crate) fn cents(&self) -> u64 {
        self.0
    }
}

impl TryFrom<u64> for Amount {
    type Error = AmountError;

    fn try_from(raw: u64) -> Result<Self, AmountError> {
        Self::decode(raw)
    }
}

/// Stock held for an order: it goes to shipping or back to stock, never lost.
#[derive(Serialize, Deserialize)]
pub struct Reservation {
    order: Key<OrderKind>,
}
impl Witness for Reservation {}
impl Obligation for Reservation {}

/// What the warehouse ships.
#[derive(Serialize, Deserialize)]
pub struct ShipRequest {
    order: Key<OrderKind>,
    reservation: Reservation,
    lines: Vec<ShipLine>,
}
impl Witness for ShipRequest {}
impl Payload for ShipRequest {}

#[derive(Serialize, Deserialize)]
pub struct ShipLine {
    pub sku: String,
    pub count: u32,
}

impl ShipRequest {
    pub(crate) fn new(order: Key<OrderKind>, reservation: Reservation) -> Self {
        Self { order, reservation, lines: Vec::new() }
    }

    pub fn lines(&self) -> &[ShipLine] {
        &self.lines
    }
}

/// Stock that goes back.
#[derive(Serialize, Deserialize)]
pub struct Release {
    reservation: Reservation,
}
impl Witness for Release {}
impl Payload for Release {}

impl Release {
    pub(crate) fn of(reservation: Reservation) -> Self {
        Self { reservation }
    }
}
