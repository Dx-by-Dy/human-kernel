use hk::{Decision, InconsistentLog, Input, Instant, Key, Lifecycle, Machine, Never, ignore, record, rule};
use serde::{Deserialize, Serialize};

use crate::order::{Approval, Customer, Email};

#[derive(Serialize, Deserialize)]
pub struct Shop(pub(crate) Open);

#[derive(Serialize, Deserialize)]
pub(crate) struct Open;

#[derive(Serialize, Deserialize)]
pub enum ShopEvent {
    Join(Email),
    Approve(Approval),
}

pub enum ShopChange {
    Joined,
}

pub enum ShopRejection {
    Closed,
    Full,
}

impl Machine for Shop {
    type Key = Key<Customer>;
    type Event = ShopEvent;
    type Change = ShopChange;
    type Command = Never;
    type Timer = Never;
    type Rejection = ShopRejection;

    fn fired(timer: Never, _due: Instant) -> ShopEvent {
        match timer {}
    }
}

impl Lifecycle for Shop {
    #[rule("R-SHOP-1")]
    fn decide_new(input: Input<Self>) -> Decision<Self> {
        match input.event {
            ShopEvent::Join(_) => record(ShopChange::Joined),
            ShopEvent::Approve(_) => ignore(),
        }
    }

    #[rule("R-SHOP-1")]
    fn decide(&self, input: Input<Self>) -> Decision<Self> {
        match (&self.0, input.event) {
            (Open, ShopEvent::Join(_) | ShopEvent::Approve(_)) => ignore(),
        }
    }

    fn created(change: ShopChange) -> Result<Self, InconsistentLog> {
        match change {
            ShopChange::Joined => Ok(Shop(Open)),
        }
    }

    fn evolve(self, change: ShopChange) -> Result<Self, InconsistentLog> {
        match change {
            ShopChange::Joined => Ok(self),
        }
    }
}
