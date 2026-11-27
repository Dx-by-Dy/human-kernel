//! Domain types: values with their decoders, witnesses and command data.

use alloc::string::String;

use hk::{Key, Obligation, Payload, Value, Witness, rule};
use serde::{Deserialize, Serialize};

/// The kind of entity of a customer: `Key<Customer>`.
pub enum Customer {}
/// The kind of entity of an order.
pub enum OrderKind {}
/// The kind of entity of the stock of one item.
pub enum StockKind {}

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

impl core::fmt::Display for AmountError {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.write_str(self.code())
    }
}

impl Amount {
    #[rule("R-ORD-1")]
    pub fn decode(cents: u64) -> Result<Self, AmountError> {
        match cents {
            0 => Err(AmountError::Zero),
            cents => Ok(Self(cents)),
        }
    }

    pub(crate) fn same_as(&self, other: &Amount) -> bool {
        self.0 == other.0
    }
}

// review: construction. Stored and incoming amounts pass the same check.
impl TryFrom<u64> for Amount {
    type Error = AmountError;

    fn try_from(cents: u64) -> Result<Self, AmountError> {
        Self::decode(cents)
    }
}

/// The code of an item: 1 to 16 capital letters, digits and dashes.
#[derive(Clone, Serialize, Deserialize)]
#[serde(try_from = "String")]
#[cfg_attr(any(test, feature = "testing"), derive(PartialEq, Debug))]
pub struct Sku(String);
impl Value for Sku {}

pub enum SkuError {
    Malformed,
}

impl SkuError {
    pub fn code(&self) -> &'static str {
        match self {
            SkuError::Malformed => "malformed_sku",
        }
    }
}

impl core::fmt::Display for SkuError {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.write_str(self.code())
    }
}

impl Sku {
    #[rule("R-ORD-1")]
    pub fn decode(raw: String) -> Result<Self, SkuError> {
        let fits = (1..=16).contains(&raw.len())
            && raw.chars().all(|c| c.is_ascii_uppercase() || c.is_ascii_digit() || c == '-');
        match fits {
            true => Ok(Self(raw)),
            false => Err(SkuError::Malformed),
        }
    }

    pub(crate) fn text(&self) -> &str {
        &self.0
    }
}

// review: construction
impl TryFrom<String> for Sku {
    type Error = SkuError;

    fn try_from(raw: String) -> Result<Self, SkuError> {
        Self::decode(raw)
    }
}

/// A number of units the warehouse adds: 1 to 1000000.
#[derive(Clone, Copy, Serialize, Deserialize)]
#[serde(try_from = "u32")]
pub struct Units(u32);
impl Value for Units {}

pub enum UnitsError {
    OutOfRange,
}

impl UnitsError {
    pub fn code(&self) -> &'static str {
        match self {
            UnitsError::OutOfRange => "units_out_of_range",
        }
    }
}

impl core::fmt::Display for UnitsError {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.write_str(self.code())
    }
}

/// The most units of one item the stock holds (R-STK-1).
pub(crate) const MAX_UNITS: u32 = 1_000_000;

impl Units {
    #[rule("R-STK-1")]
    pub fn decode(count: u32) -> Result<Self, UnitsError> {
        match (1..=MAX_UNITS).contains(&count) {
            true => Ok(Self(count)),
            false => Err(UnitsError::OutOfRange),
        }
    }

    pub(crate) fn count(self) -> u32 {
        self.0
    }
}

// review: construction
impl TryFrom<u32> for Units {
    type Error = UnitsError;

    fn try_from(count: u32) -> Result<Self, UnitsError> {
        Self::decode(count)
    }
}

/// One unit of an item set aside for an order. Only the stock makes one, and it must
/// not be lost: it ships with the order or goes back to stock.
#[derive(Serialize, Deserialize)]
pub struct Reservation {
    order: Key<OrderKind>,
    stock: Key<StockKind>,
}
impl Witness for Reservation {}
impl Obligation for Reservation {}

impl Reservation {
    pub(crate) fn of(order: Key<OrderKind>, stock: Key<StockKind>) -> Self {
        Self { order, stock }
    }

    pub(crate) fn order(&self) -> Key<OrderKind> {
        self.order
    }

    pub(crate) fn stock(&self) -> Key<StockKind> {
        self.stock
    }
}

/// A reservation an order keeps in its state. A decision sees the state by reference
/// and cannot move a witness out of it, so the state keeps the reservation as a value
/// and hands a reservation on with `release`. A scenario invariant checks that none
/// is lost (`scenarios::world`).
#[derive(Clone, Copy, Serialize, Deserialize)]
pub struct Held {
    pub(crate) stock: Key<StockKind>,
}
impl Value for Held {}

impl Held {
    pub(crate) fn keep(reservation: Reservation) -> Self {
        Self { stock: reservation.stock }
    }

    pub(crate) fn release(&self, order: Key<OrderKind>) -> Reservation {
        Reservation::of(order, self.stock)
    }
}

/// What the warehouse ships: the order and the item.
#[derive(Serialize, Deserialize)]
pub struct Shipment {
    sku: Sku,
    reservation: Reservation,
}
impl Witness for Shipment {}
impl Payload for Shipment {}

impl Shipment {
    pub(crate) fn of(sku: Sku, reservation: Reservation) -> Self {
        Self { sku, reservation }
    }

    pub fn order(&self) -> Key<OrderKind> {
        self.reservation.order
    }

    pub fn sku(&self) -> &str {
        self.sku.text()
    }
}
