//! The stock of one item: a resource entity, so two orders never take the same unit.
//! It is named by its SKU (D51): the first event for a SKU creates it.

use hk::{
    Decision, Dispatch, InconsistentLog, Input, Instant, Key, Lifecycle, Machine, Named, Never, Outgoing, Value, guard,
    no_change, record, reject, rule,
};
use serde::{Deserialize, Serialize};

use crate::data::{MAX_UNITS, OrderKind, Reservation, Sku, StockKind, Units};
use crate::order::{Order, OrderEvent};

#[derive(Serialize, Deserialize)]
pub struct Stock(pub(crate) Level);

/// Units on the shelf and units reserved by orders.
#[derive(Clone, Copy, Serialize, Deserialize)]
pub struct Level {
    pub(crate) available: u32,
    pub(crate) reserved: u32,
}
impl Value for Level {}

impl Level {
    const EMPTY: Level = Level { available: 0, reserved: 0 };

    fn added(self, units: Units) -> Level {
        Level { available: self.available.saturating_add(units.count()), ..self }
    }

    fn taken(self) -> Level {
        Level { available: self.available.saturating_sub(1), reserved: self.reserved.saturating_add(1) }
    }

    /// The level after a reservation comes back; the reservation ends here.
    fn returned(self, reservation: Reservation) -> Level {
        let Reservation { .. } = reservation;
        Level { available: self.available.saturating_add(1), reserved: self.reserved.saturating_sub(1) }
    }
}

#[derive(Serialize, Deserialize)]
pub enum StockEvent {
    /// The warehouse adds units (R-STK-1).
    Add(Units),
    Reserve {
        order: Key<OrderKind>,
    },
    Release(Reservation),
}
use StockEvent::*;

pub enum StockChange {
    Counted(Level),
}

pub enum StockCommand {
    Reserved(Reservation),
    OutOfStock(Key<OrderKind>),
}

pub enum StockRejection {
    TooMany,
}

impl StockRejection {
    pub fn code(&self) -> &'static str {
        match self {
            StockRejection::TooMany => "too_many_units",
        }
    }
}

impl Machine for Stock {
    type Key = Key<StockKind>;
    type Event = StockEvent;
    type Change = StockChange;
    type Command = StockCommand;
    type Timer = Never;
    type Rejection = StockRejection;

    fn fired(timer: Never, _due: Instant) -> StockEvent {
        match timer {}
    }
}

impl Named for Stock {
    type Name = Sku;
}

#[guard]
#[rule("R-STK-1")]
fn fits(level: &Level, units: &Units) -> bool {
    level.available.checked_add(units.count()).is_some_and(|total| total <= MAX_UNITS)
}

#[guard]
#[rule("R-ORD-2")]
fn has_units(level: &Level) -> bool {
    level.available > 0
}

impl Lifecycle for Stock {
    #[rule("R-STK-1", "R-ORD-2", "R-ORD-6")]
    fn decide_new(input: Input<Self>) -> Decision<Self> {
        match input.event {
            Add(units) => record(StockChange::Counted(Level::EMPTY.added(units))).because("R-STK-1"),
            Reserve { order } => no_change().because("R-ORD-2").emit(StockCommand::OutOfStock(order)),
            Release(reservation) => record(StockChange::Counted(Level::EMPTY.returned(reservation))).because("R-ORD-6"),
        }
    }

    #[rule("R-STK-1", "R-ORD-2", "R-ORD-6")]
    fn decide(&self, input: Input<Self>) -> Decision<Self> {
        match (&self.0, input.event) {
            (level, Add(units)) if !fits(level, &units) => reject(StockRejection::TooMany).because("R-STK-1"),
            (Level { .. }, Add(units)) => record(StockChange::Counted(self.0.added(units))).because("R-STK-1"),
            (level, Reserve { order }) if !has_units(level) => {
                no_change().because("R-ORD-2").emit(StockCommand::OutOfStock(order))
            }
            (Level { .. }, Reserve { order }) => record(StockChange::Counted(self.0.taken()))
                .because("R-ORD-2")
                .emit(StockCommand::Reserved(Reservation::of(order, input.key))),
            (Level { .. }, Release(reservation)) => {
                record(StockChange::Counted(self.0.returned(reservation))).because("R-ORD-6")
            }
        }
    }

    fn created(change: StockChange) -> Result<Self, InconsistentLog> {
        match change {
            StockChange::Counted(level) => Ok(Stock(level)),
        }
    }

    fn evolve(self, change: StockChange) -> Result<Self, InconsistentLog> {
        match change {
            StockChange::Counted(level) => Ok(Stock(level)),
        }
    }
}

impl Dispatch for Stock {
    #[rule("R-ORD-2")]
    fn dispatch(command: StockCommand) -> Outgoing {
        match command {
            StockCommand::Reserved(reservation) => {
                Outgoing::route::<Order>(reservation.order(), OrderEvent::Reserved(reservation))
            }
            StockCommand::OutOfStock(order) => Outgoing::route::<Order>(order, OrderEvent::OutOfStock),
        }
    }
}
