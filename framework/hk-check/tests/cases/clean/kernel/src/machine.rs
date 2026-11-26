use hk::{
    Decision, Identity, InconsistentLog, Input, Instant, Key, Lifecycle, Machine, guard, ignore, no_change, record,
    reject, rule,
};
use hk_query::{Column, Columns, Indexed, Query};
use serde::{Deserialize, Serialize};

use crate::data::{Amount, Customer, OrderKind, Release, Reservation, ShipRequest};

#[derive(Serialize, Deserialize)]
pub struct Order(pub(crate) State);

#[derive(Serialize, Deserialize)]
pub(crate) enum State {
    Placed { customer: Key<Customer>, amount: Amount },
    Paid { customer: Key<Customer> },
    Cancelled { customer: Key<Customer> },
}
use State::*;

#[derive(Serialize, Deserialize)]
pub enum OrderEvent {
    Place { customer: Key<Customer>, amount: Amount },
    Reserved(Reservation),
    Cancel { actor: Key<Customer> },
    TimerFired(OrderTimer),
}
use OrderEvent::*;

pub enum OrderChange {
    Placed { customer: Key<Customer>, amount: Amount },
    Paid,
    Cancelled,
}

pub enum OrderCommand {
    Ship(ShipRequest),
    Release(Release),
}

pub enum OrderRejection {
    NotYours,
    AlreadyPaid,
}

impl OrderRejection {
    pub fn code(&self) -> &'static str {
        match self {
            OrderRejection::NotYours => "not_yours",
            OrderRejection::AlreadyPaid => "already_paid",
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Debug, Serialize, Deserialize)]
pub enum OrderTimer {
    PaymentDue,
}
impl Identity for OrderTimer {}

impl Machine for Order {
    type Key = Key<OrderKind>;
    type Event = OrderEvent;
    type Change = OrderChange;
    type Command = OrderCommand;
    type Timer = OrderTimer;
    type Rejection = OrderRejection;

    fn fired(timer: OrderTimer, _due: Instant) -> OrderEvent {
        TimerFired(timer)
    }
}

impl State {
    fn customer(&self) -> Key<Customer> {
        match self {
            Placed { customer, .. } | Paid { customer } | Cancelled { customer } => *customer,
        }
    }
}

#[guard]
fn owns(state: &State, actor: &Key<Customer>) -> bool {
    state.customer() == *actor
}

impl Lifecycle for Order {
    #[rule("R-ORD-1")]
    fn decide_new(input: Input<Self>) -> Decision<Self> {
        match input.event {
            // A placed order waits for its payment.
            Place { customer, amount } => record(OrderChange::Placed { customer, amount })
                .because("R-ORD-1")
                .schedule(OrderTimer::PaymentDue, input.now),
            Reserved(reservation) => no_change().emit(OrderCommand::Release(Release::of(reservation))),
            Cancel { .. } => reject(OrderRejection::NotYours),
            TimerFired(_) => ignore(),
        }
    }

    #[rule("R-ORD-2", "R-ORD-3", "PROPOSED-1")]
    fn decide(&self, input: Input<Self>) -> Decision<Self> {
        match (&self.0, input.event) {
            // Only the customer cancels, in any state.
            (state, Cancel { actor }) if !owns(state, &actor) => reject(OrderRejection::NotYours).because("R-ORD-3"),
            (Placed { .. }, Cancel { .. }) => record(OrderChange::Cancelled).cancel(OrderTimer::PaymentDue),
            (Paid { .. }, Cancel { .. }) => reject(OrderRejection::AlreadyPaid),
            (Cancelled { .. }, Cancel { .. }) => ignore(),
            // The reserved stock ships with the order.
            (Placed { .. }, Reserved(reservation)) => {
                let request = ShipRequest::new(input.key, reservation);
                record(OrderChange::Paid)
                    .because("R-ORD-2")
                    .emit(OrderCommand::Ship(request))
                    .cancel(OrderTimer::PaymentDue)
            }
            // Stock reserved for an order that does not ship goes back; the mark before
            // the effect keeps `no_change()` with its effect.
            (Paid { .. } | Cancelled { .. }, Reserved(reservation)) => {
                no_change().because("R-ORD-2").emit(OrderCommand::Release(Release::of(reservation)))
            }
            (Placed { .. } | Paid { .. } | Cancelled { .. }, Place { .. }) => ignore(),
            // An order not paid in time is cancelled.
            (Placed { .. }, TimerFired(OrderTimer::PaymentDue)) => record(OrderChange::Cancelled).because("PROPOSED-1"),
            (Paid { .. } | Cancelled { .. }, TimerFired(OrderTimer::PaymentDue)) => ignore(),
        }
    }

    fn created(change: OrderChange) -> Result<Self, InconsistentLog> {
        match change {
            OrderChange::Placed { customer, amount } => Ok(Order(Placed { customer, amount })),
            _ => Err(InconsistentLog),
        }
    }

    fn evolve(self, change: OrderChange) -> Result<Self, InconsistentLog> {
        let next = match (self.0, change) {
            (Placed { customer, .. }, OrderChange::Paid) => Paid { customer },
            (Placed { customer, .. }, OrderChange::Cancelled) => Cancelled { customer },
            _ => return Err(InconsistentLog),
        };
        Ok(Order(next))
    }
}

#[derive(Serialize, Deserialize)]
pub struct OrderRow {
    customer: Key<Customer>,
}

impl Indexed for Order {
    type Row = OrderRow;

    fn row(&self) -> Option<OrderRow> {
        Some(OrderRow { customer: self.0.customer() })
    }

    fn columns() -> Columns<OrderRow> {
        Columns::of(CUSTOMER)
    }
}

pub const CUSTOMER: Column<OrderRow, Key<Customer>> = Column::new("customer", |row| row.customer);

#[rule("R-ORD-4")]
pub fn orders_of(customer: Key<Customer>) -> Query<Order> {
    Query::by(CUSTOMER, customer)
}
