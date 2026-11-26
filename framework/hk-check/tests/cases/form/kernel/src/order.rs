use hk::{Decision, InconsistentLog, Input, Instant, Key, Lifecycle, Machine, Never, guard, ignore, no_change, record, reject, rule};
use serde::{Deserialize, Serialize};

pub enum Customer {}

#[derive(Serialize, Deserialize)]
pub struct Order(pub(crate) State);

#[derive(Serialize, Deserialize)]
pub(crate) enum State {
    Open { customer: Key<Customer>, total: u32 },
    Closed,
}
use State::*;

#[derive(Serialize, Deserialize)]
pub enum OrderEvent {
    Open { customer: Key<Customer> },
    Add { actor: Key<Customer>, price: u32 },
    Close,
    Note,
}
use OrderEvent::*;

pub enum OrderChange {
    Opened(Key<Customer>),
    Added(u32),
    Closed,
}

pub enum OrderCommand {
    Notify,
}

pub enum OrderRejection {
    NotYours,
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

#[guard]
#[rule("R-ORD-1")]
fn owns(state: &State, actor: &Key<Customer>) -> bool {
    matches!(state, Open { customer, .. } if customer == actor)
}

fn small(price: u32) -> bool {
    price < 100
}

fn helper() -> Decision<Order> {
    ignore()
}

impl Lifecycle for Order {
    #[rule("R-ORD-1")]
    fn decide_new(input: Input<Self>) -> Decision<Self> {
        match input.event {
            OrderEvent::Open { customer } => record(OrderChange::Opened(customer)),
            other => reject(OrderRejection::NotYours), //~ hk::A1
        }
    }

    #[rule("R-ORD-1")]
    fn decide(&self, input: Input<Self>) -> Decision<Self> {
        match (&self.0, input.event) {
            (state, Add { actor, .. }) if !owns(state, &actor) => reject(OrderRejection::NotYours),
            (Open { .. }, Add { price, .. }) if small(price) => record(OrderChange::Added(price)), //~ hk::A2
            (Open { .. }, Add { price, .. }) if price > 1000 => reject(OrderRejection::NotYours), //~ hk::A2
            (Open { .. }, Add { price, .. }) => {
                if price == 0 { //~ hk::A4
                    ignore()
                } else {
                    record(OrderChange::Added(price))
                }
            }
            (Open { .. }, Close) => record(OrderChange::Closed),
            (Closed, Close) => no_change(), //~ hk::A3
            (Closed, Note) => no_change().emit(OrderCommand::Notify),
            (Open { .. }, Note) => helper(), //~ hk::A4
            (_, OrderEvent::Open { .. }) => ignore(), //~ hk::A1
            (state, Add { .. }) => ignore(), //~ hk::A1
        }
    }

    fn created(change: OrderChange) -> Result<Self, InconsistentLog> {
        match change {
            OrderChange::Opened(customer) => Ok(Order(Open { customer, total: 0 })),
            _ => Err(InconsistentLog),
        }
    }

    fn evolve(self, change: OrderChange) -> Result<Self, InconsistentLog> {
        let next = match (self.0, change) {
            (Open { customer, total }, OrderChange::Added(price)) if total < 10 => Open { customer, total }, //~ hk::A5
            (Open { customer, total }, OrderChange::Added(price)) => {
                if total > 5 { Closed } else { Open { customer, total } } //~ hk::A5
            }
            (_, OrderChange::Closed) => Closed, //~ hk::A5
            _ => Closed, //~ hk::A5
        };
        Ok(Order(next))
    }
}

/// A second machine whose decision is not a single `match`.
#[derive(Serialize, Deserialize)]
pub struct Tally(pub(crate) u32);

impl Machine for Tally {
    type Key = Key<Customer>;
    type Event = OrderEvent;
    type Change = u32;
    type Command = Never;
    type Timer = Never;
    type Rejection = Never;

    fn fired(timer: Never, _due: Instant) -> OrderEvent {
        match timer {}
    }
}

impl Lifecycle for Tally {
    #[rule("R-ORD-1")]
    fn decide_new(input: Input<Self>) -> Decision<Self> { //~ hk::A4
        let start = 1;
        record(start)
    }

    #[rule("R-ORD-1")]
    fn decide(&self, input: Input<Self>) -> Decision<Self> {
        match input.event {
            Note => record(1),
            Close | Add { .. } => ignore(),
            _ => ignore(), //~ hk::A1
        }
    }

    fn created(change: u32) -> Result<Self, InconsistentLog> {
        Ok(Tally(change))
    }

    fn evolve(self, change: u32) -> Result<Self, InconsistentLog> {
        match change {
            0 => Ok(self),
            _ => Err(InconsistentLog),
        }
    }
}
