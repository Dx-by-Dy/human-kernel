//! The order: placed, reserved, paid or cancelled.

use hk::{
    Decision, Dispatch, Duration, Facts, Identity, InconsistentLog, Input, Instant, Key, Lifecycle, Machine, Needs,
    Outgoing, guard, ignore, no_change, record, reject, rule,
};
use hk_query::{Column, Columns, Indexed, Query};
use serde::{Deserialize, Serialize};

use crate::data::{Amount, Customer, Held, OrderKind, Reservation, Shipment, Sku};
use crate::stock::{Stock, StockEvent};

/// How long an order waits for its payment (R-ORD-3).
const PAYMENT_WINDOW: Duration = Duration::hours(24);
/// How many orders of one customer may wait for payment (R-ORD-7).
const MAX_WAITING: usize = 3;

#[derive(Serialize, Deserialize)]
pub struct Order(pub(crate) State);

#[derive(Serialize, Deserialize)]
pub(crate) enum State {
    /// Placed, waiting for the stock to answer.
    AwaitingStock {
        customer: Key<Customer>,
        sku: Sku,
        amount: Amount,
    },
    /// A unit is set aside; waiting for the payment.
    AwaitingPayment {
        customer: Key<Customer>,
        sku: Sku,
        amount: Amount,
        held: Held,
    },
    Paid {
        customer: Key<Customer>,
        sku: Sku,
        held: Held,
    },
    Cancelled {
        customer: Key<Customer>,
        sku: Sku,
    },
    Unavailable {
        customer: Key<Customer>,
        sku: Sku,
    },
}
use State::*;

#[derive(Serialize, Deserialize)]
pub enum OrderEvent {
    Place {
        customer: Key<Customer>,
        sku: Sku,
        amount: Amount,
    },
    /// From the stock: a unit is set aside for this order.
    Reserved(Reservation),
    /// From the stock: the item has no units left.
    OutOfStock,
    Pay {
        actor: Key<Customer>,
        paid: Amount,
    },
    Cancel {
        actor: Key<Customer>,
    },
    TimerFired(OrderTimer),
}
use OrderEvent::*;

pub enum OrderChange {
    Placed { customer: Key<Customer>, sku: Sku, amount: Amount },
    Reserved(Held),
    Paid,
    Cancelled,
    OutOfStock,
}

pub enum OrderCommand {
    Reserve { order: Key<OrderKind>, sku: Sku },
    Release(Reservation),
    Ship(Shipment),
}

pub enum OrderRejection {
    NoSuchOrder,
    NotYours,
    TooManyWaiting,
    NotReserved,
    WrongAmount,
    AlreadyPaid,
    Closed,
}

impl OrderRejection {
    pub fn code(&self) -> &'static str {
        match self {
            OrderRejection::NoSuchOrder => "no_such_order",
            OrderRejection::NotYours => "not_yours",
            OrderRejection::TooManyWaiting => "too_many_waiting_orders",
            OrderRejection::NotReserved => "not_reserved_yet",
            OrderRejection::WrongAmount => "wrong_amount",
            OrderRejection::AlreadyPaid => "already_paid",
            OrderRejection::Closed => "order_closed",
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

    #[rule("R-ORD-7")]
    fn needs(_key: &Key<OrderKind>, event: &OrderEvent) -> Needs {
        match event {
            Place { customer, .. } => Needs::query(orders_of(*customer)),
            Reserved(_) | OutOfStock | Pay { .. } | Cancel { .. } | TimerFired(_) => Needs::nothing(),
        }
    }
}

impl State {
    fn customer(&self) -> Key<Customer> {
        match self {
            AwaitingStock { customer, .. }
            | AwaitingPayment { customer, .. }
            | Paid { customer, .. }
            | Cancelled { customer, .. }
            | Unavailable { customer, .. } => *customer,
        }
    }
}

#[guard]
#[rule("R-ORD-4")]
fn owns(state: &State, actor: &Key<Customer>) -> bool {
    state.customer() == *actor
}

#[guard]
#[rule("R-ORD-5")]
fn pays_in_full(state: &State, paid: &Amount) -> bool {
    match state {
        AwaitingStock { amount, .. } | AwaitingPayment { amount, .. } => amount.same_as(paid),
        Paid { .. } | Cancelled { .. } | Unavailable { .. } => false,
    }
}

#[guard]
#[rule("R-ORD-7")]
fn too_many_waiting(facts: &Facts, customer: &Key<Customer>) -> bool {
    let rows = facts.get(&orders_of(*customer));
    rows.iter().filter(|(_, row)| row.waiting).count() >= MAX_WAITING
}

impl Lifecycle for Order {
    #[rule("R-ORD-1", "R-ORD-2", "R-ORD-3", "R-ORD-6", "R-ORD-7")]
    fn decide_new(input: Input<Self>) -> Decision<Self> {
        match input.event {
            Place { customer, .. } if too_many_waiting(&input.facts, &customer) => {
                reject(OrderRejection::TooManyWaiting).because("R-ORD-7")
            }
            Place { customer, sku, amount } => {
                let reserve = OrderCommand::Reserve { order: input.key, sku: sku.clone() };
                record(OrderChange::Placed { customer, sku, amount })
                    .because("R-ORD-1")
                    .because("R-ORD-2")
                    .emit(reserve)
                    .schedule(OrderTimer::PaymentDue, input.now.saturating_add(PAYMENT_WINDOW))
                    .because("R-ORD-3")
            }
            // A unit for an order that does not exist goes back.
            Reserved(reservation) => no_change().because("R-ORD-6").emit(OrderCommand::Release(reservation)),
            Pay { .. } | Cancel { .. } => reject(OrderRejection::NoSuchOrder),
            OutOfStock | TimerFired(_) => ignore(),
        }
    }

    #[rule("R-ORD-2", "R-ORD-3", "R-ORD-4", "R-ORD-5", "R-ORD-6")]
    fn decide(&self, input: Input<Self>) -> Decision<Self> {
        match (&self.0, input.event) {
            (state, Pay { actor, .. } | Cancel { actor }) if !owns(state, &actor) => {
                reject(OrderRejection::NotYours).because("R-ORD-4")
            }
            (AwaitingStock { .. }, Reserved(reservation)) => record(OrderChange::Reserved(Held::keep(reservation))),
            (AwaitingStock { .. }, OutOfStock) => {
                record(OrderChange::OutOfStock).because("R-ORD-2").cancel(OrderTimer::PaymentDue)
            }
            // The stock answered twice, or too late: the unit goes back.
            (AwaitingPayment { .. } | Paid { .. } | Cancelled { .. } | Unavailable { .. }, Reserved(reservation)) => {
                no_change().because("R-ORD-6").emit(OrderCommand::Release(reservation))
            }
            (AwaitingPayment { .. } | Paid { .. } | Cancelled { .. } | Unavailable { .. }, OutOfStock) => ignore(),
            (AwaitingStock { .. }, Pay { .. }) => reject(OrderRejection::NotReserved),
            (state, Pay { paid, .. }) if !pays_in_full(state, &paid) => {
                reject(OrderRejection::WrongAmount).because("R-ORD-5")
            }
            (AwaitingPayment { sku, held, .. }, Pay { .. }) => record(OrderChange::Paid)
                .because("R-ORD-5")
                .emit(OrderCommand::Ship(Shipment::of(sku.clone(), held.release(input.key))))
                .cancel(OrderTimer::PaymentDue),
            (Paid { .. }, Pay { .. } | Cancel { .. }) => reject(OrderRejection::AlreadyPaid),
            (Cancelled { .. } | Unavailable { .. }, Pay { .. }) => reject(OrderRejection::Closed),
            (AwaitingStock { .. }, Cancel { .. }) => record(OrderChange::Cancelled).cancel(OrderTimer::PaymentDue),
            (AwaitingPayment { held, .. }, Cancel { .. }) => record(OrderChange::Cancelled)
                .because("R-ORD-6")
                .emit(OrderCommand::Release(held.release(input.key)))
                .cancel(OrderTimer::PaymentDue),
            (Cancelled { .. } | Unavailable { .. }, Cancel { .. }) => ignore(),
            (AwaitingStock { .. }, TimerFired(OrderTimer::PaymentDue)) => {
                record(OrderChange::Cancelled).because("R-ORD-3")
            }
            (AwaitingPayment { held, .. }, TimerFired(OrderTimer::PaymentDue)) => record(OrderChange::Cancelled)
                .because("R-ORD-3")
                .because("R-ORD-6")
                .emit(OrderCommand::Release(held.release(input.key))),
            (Paid { .. } | Cancelled { .. } | Unavailable { .. }, TimerFired(OrderTimer::PaymentDue)) => ignore(),
            (
                AwaitingStock { .. } | AwaitingPayment { .. } | Paid { .. } | Cancelled { .. } | Unavailable { .. },
                Place { .. },
            ) => ignore(),
        }
    }

    fn created(change: OrderChange) -> Result<Self, InconsistentLog> {
        match change {
            OrderChange::Placed { customer, sku, amount } => Ok(Order(AwaitingStock { customer, sku, amount })),
            _ => Err(InconsistentLog),
        }
    }

    fn evolve(self, change: OrderChange) -> Result<Self, InconsistentLog> {
        let next = match (self.0, change) {
            (AwaitingStock { customer, sku, amount }, OrderChange::Reserved(held)) => {
                AwaitingPayment { customer, sku, amount, held }
            }
            (AwaitingStock { customer, sku, .. }, OrderChange::OutOfStock) => Unavailable { customer, sku },
            (AwaitingPayment { customer, sku, held, .. }, OrderChange::Paid) => Paid { customer, sku, held },
            (AwaitingStock { customer, sku, .. } | AwaitingPayment { customer, sku, .. }, OrderChange::Cancelled) => {
                Cancelled { customer, sku }
            }
            _ => return Err(InconsistentLog),
        };
        Ok(Order(next))
    }
}

impl Dispatch for Order {
    #[rule("R-ORD-2", "R-ORD-5", "R-ORD-6")]
    fn dispatch(command: OrderCommand) -> Outgoing {
        match command {
            OrderCommand::Reserve { order, sku } => Outgoing::route_named::<Stock>(sku, StockEvent::Reserve { order }),
            OrderCommand::Release(reservation) => {
                Outgoing::route::<Stock>(reservation.stock(), StockEvent::Release(reservation))
            }
            OrderCommand::Ship(shipment) => Outgoing::execute(shipment),
        }
    }
}

/// What queries see of an order.
#[derive(Serialize, Deserialize)]
pub struct OrderRow {
    pub(crate) customer: Key<Customer>,
    pub(crate) sku: Sku,
    pub(crate) status: Status,
    /// Waiting for payment (R-ORD-7).
    pub(crate) waiting: bool,
}

#[derive(Clone, Copy, Serialize, Deserialize)]
pub(crate) enum Status {
    Placed,
    Paid,
    Cancelled,
    OutOfStock,
}

impl Indexed for Order {
    type Row = OrderRow;

    #[rule("R-ORD-7", "R-ORD-8")]
    fn row(&self) -> Option<OrderRow> {
        let (status, waiting) = match &self.0 {
            AwaitingStock { .. } | AwaitingPayment { .. } => (Status::Placed, true),
            Paid { .. } => (Status::Paid, false),
            Cancelled { .. } => (Status::Cancelled, false),
            Unavailable { .. } => (Status::OutOfStock, false),
        };
        let sku = match &self.0 {
            AwaitingStock { sku, .. }
            | AwaitingPayment { sku, .. }
            | Paid { sku, .. }
            | Cancelled { sku, .. }
            | Unavailable { sku, .. } => sku.clone(),
        };
        Some(OrderRow { customer: self.0.customer(), sku, status, waiting })
    }

    fn columns() -> Columns<OrderRow> {
        Columns::of(CUSTOMER)
    }
}

pub const CUSTOMER: Column<OrderRow, Key<Customer>> = Column::new("customer", |row| row.customer);

/// The orders of a customer.
#[rule("R-ORD-7", "R-ORD-8")]
pub fn orders_of(customer: Key<Customer>) -> Query<Order> {
    Query::by(CUSTOMER, customer)
}
