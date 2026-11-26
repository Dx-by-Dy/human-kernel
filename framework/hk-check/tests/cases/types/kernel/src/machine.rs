use hk::{Decision, InconsistentLog, Input, Instant, Key, Lifecycle, Machine, Never, ignore, no_change, record, rule};
use serde::{Deserialize, Serialize};

use crate::data::{Customer, Hold, Parcel};

#[derive(Serialize, Deserialize)]
pub struct Stock(pub(crate) Level);

#[derive(Serialize, Deserialize)]
pub(crate) struct Level {
    held: u32,
}

#[derive(Serialize, Deserialize)]
pub enum StockEvent {
    Granted(Hold),
    Returned { hold: Hold, count: u32 },
    Many(u32, Hold, u32),
    Look,
}
use StockEvent::*;

pub enum StockChange {
    Kept(Hold),
}

pub enum StockCommand {
    Ship(Parcel),
    Give(Hold),
}

impl Machine for Stock {
    type Key = Key<Customer>;
    type Event = StockEvent;
    type Change = StockChange;
    type Command = StockCommand;
    type Timer = Never;
    type Rejection = Never;

    fn fired(timer: Never, _due: Instant) -> StockEvent {
        match timer {}
    }

    fn needs(_key: &Key<Customer>, event: &StockEvent) -> hk::Needs {
        // Matching a reference throws nothing away.
        match event {
            Granted(_) | Returned { .. } | Many(..) | Look => hk::Needs::nothing(),
        }
    }
}

impl Lifecycle for Stock {
    #[rule("R-ORD-3")]
    fn decide_new(input: Input<Self>) -> Decision<Self> {
        match input.event {
            Granted(hold) => record(StockChange::Kept(hold)),
            Returned { .. } => ignore(), //~ hk::B2
            Many(_, hold, _) => no_change().emit(StockCommand::Give(hold)),
            Look => ignore(),
        }
    }

    #[rule("R-ORD-3")]
    fn decide(&self, input: Input<Self>) -> Decision<Self> {
        match (&self.0, input.event) {
            (Level { .. }, Granted(_hold)) => ignore(), //~ hk::B2
            (Level { .. }, Returned { hold: _, count }) => ignore(), //~ hk::B2
            (Level { .. }, Many(..)) => ignore(), //~ hk::B2
            (Level { .. }, Look) => ignore(),
        }
    }

    fn created(change: StockChange) -> Result<Self, InconsistentLog> {
        match change {
            StockChange::Kept(hold) => {
                let _ = hold; //~ hk::B2
                Ok(Stock(Level { held: 1 }))
            }
        }
    }

    fn evolve(self, change: StockChange) -> Result<Self, InconsistentLog> {
        match change {
            StockChange::Kept(hold) => {
                drop(hold); //~ hk::B2
                core::mem::forget(self); //~ hk::B2
                Err(InconsistentLog)
            }
        }
    }
}
