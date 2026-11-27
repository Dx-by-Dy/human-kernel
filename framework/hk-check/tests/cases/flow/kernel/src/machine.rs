use hk::{Decision, InconsistentLog, Input, Instant, Key, Lifecycle, Machine, Never, ignore, record, rule};
use serde::{Deserialize, Serialize};

use crate::order::{Amount, Customer, Notice, Receipt, Shipment};

#[derive(Serialize, Deserialize)]
pub struct Order(pub(crate) Open);

#[derive(Serialize, Deserialize)]
pub(crate) struct Open;

#[derive(Serialize, Deserialize)]
pub enum OrderEvent {
    Place(Amount),
    Upgrade,
    Downgrade,
    Paid(Receipt),
    PaymentFailed,
}

pub enum OrderChange {
    Placed,
}

pub enum OrderCommand {
    Ship(Shipment),
    Notify(Notice),
}

pub enum OrderRejection {
    Closed,
}

impl Machine for Order {
    type Key = Key<Customer>;
    type Event = OrderEvent;
    type Change = OrderChange;
    type Command = OrderCommand;
    type Timer = Never;
    type Rejection = OrderRejection;

    fn fired(timer: Never, _due: Instant) -> OrderEvent {
        match timer {}
    }
}

impl Lifecycle for Order {
    #[rule("R-ORD-1")]
    fn decide_new(input: Input<Self>) -> Decision<Self> {
        match input.event {
            OrderEvent::Place(_) => record(OrderChange::Placed),
            OrderEvent::Upgrade | OrderEvent::Downgrade | OrderEvent::Paid(_) | OrderEvent::PaymentFailed => ignore(),
        }
    }

    #[rule("R-ORD-1")]
    fn decide(&self, input: Input<Self>) -> Decision<Self> {
        match (&self.0, input.event) {
            (
                Open,
                OrderEvent::Place(_)
                | OrderEvent::Upgrade
                | OrderEvent::Downgrade
                | OrderEvent::Paid(_)
                | OrderEvent::PaymentFailed,
            ) => ignore(),
        }
    }

    fn created(change: OrderChange) -> Result<Self, InconsistentLog> {
        match change {
            OrderChange::Placed => Ok(Order(Open)),
        }
    }

    fn evolve(self, change: OrderChange) -> Result<Self, InconsistentLog> {
        match change {
            OrderChange::Placed => Ok(self),
        }
    }
}
