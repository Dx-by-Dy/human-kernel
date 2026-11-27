//! The shell of the example: the wiring of the driver, the handlers an external
//! service calls and the executor of shipments. It makes no business decision: each
//! handler builds one event from decoded values, hands it to the driver and turns
//! what comes back into a response.
//!
//! There is no web framework here. A handler takes the request the service has
//! already parsed (values decode through their kernel decoders, `serde(try_from)`)
//! and returns a [`Response`] for the service to send.

use std::path::Path;
use std::sync::Arc;

use hk_core::{Duration, Key};
use hk_driver::{Clock, Delivery, Driver, DriverError, Reply, Retry, Sent};
use orders_kernel::data::{Amount, Customer, OrderKind, Shipment, Sku, Units};
use orders_kernel::order::{Order, OrderEvent, orders_of};
use orders_kernel::stock::{Stock, StockEvent};
use orders_kernel::view::{OrderList, order_list};
use serde::Deserialize;

/// The warehouse, an external service. A failure is transient: the driver retries.
pub trait Warehouse: Send + Sync + 'static {
    fn ship(&self, order: Key<OrderKind>, sku: &str) -> Result<(), Unavailable>;
}

pub struct Unavailable;

/// Opens the driver with every machine, collection and executor of the kernel.
pub fn open(path: impl AsRef<Path>, clock: impl Clock, warehouse: Arc<dyn Warehouse>) -> Result<Driver, DriverError> {
    Driver::open(path, clock)
        .machine::<Order>("order")
        .named::<Stock>("stock")
        .indexed::<Order>()
        .executor::<Shipment>("ship", move |delivery| ship(warehouse.as_ref(), delivery))
        .trace()
        .start()
}

/// The executor of shipments: it reads the command data and calls the warehouse.
fn ship(warehouse: &dyn Warehouse, delivery: Delivery<Shipment>) -> Result<Reply, Retry> {
    let shipment = delivery.payload();
    match warehouse.ship(shipment.order(), shipment.sku()) {
        Ok(()) => Ok(Reply::nothing()),
        Err(Unavailable) => Err(Retry { after: Duration::seconds(30) }),
    }
}

/// What a handler gives the external service to send back.
#[derive(Debug, PartialEq, Eq)]
pub enum Response<T> {
    Done(T),
    /// Refused by the kernel: the code of the rejection.
    Refused(&'static str),
    Failed(String),
}

/// `request` is the client's ID of the request: a retry with the same ID is the same
/// event, and the driver drops it.
#[derive(Deserialize)]
pub struct PlaceRequest {
    pub request: String,
    pub customer: Key<Customer>,
    pub sku: Sku,
    pub amount: Amount,
}

pub fn place(driver: &Driver, request: PlaceRequest) -> Response<Key<OrderKind>> {
    let uid = driver.uid_of("place", &request.request);
    let order = driver.new_key();
    let event = OrderEvent::Place { customer: request.customer, sku: request.sku, amount: request.amount };
    match driver.send::<Order>(uid, order, event) {
        Ok(Sent::Done | Sent::Duplicate) => Response::Done(order),
        Ok(Sent::Rejected(reason)) => Response::Refused(reason.code()),
        Err(error) => Response::Failed(error.to_string()),
    }
}

/// A payment the payment service reports, with its own ID.
#[derive(Deserialize)]
pub struct PaymentReport {
    pub payment: String,
    pub order: Key<OrderKind>,
    pub customer: Key<Customer>,
    pub amount: Amount,
}

pub fn paid(driver: &Driver, report: PaymentReport) -> Response<()> {
    let uid = driver.uid_of("payment", &report.payment);
    let event = OrderEvent::Pay { actor: report.customer, paid: report.amount };
    match driver.send::<Order>(uid, report.order, event) {
        Ok(Sent::Done | Sent::Duplicate) => Response::Done(()),
        Ok(Sent::Rejected(reason)) => Response::Refused(reason.code()),
        Err(error) => Response::Failed(error.to_string()),
    }
}

#[derive(Deserialize)]
pub struct CancelRequest {
    pub request: String,
    pub order: Key<OrderKind>,
    pub customer: Key<Customer>,
}

pub fn cancel(driver: &Driver, request: CancelRequest) -> Response<()> {
    let uid = driver.uid_of("cancel", &request.request);
    match driver.send::<Order>(uid, request.order, OrderEvent::Cancel { actor: request.customer }) {
        Ok(Sent::Done | Sent::Duplicate) => Response::Done(()),
        Ok(Sent::Rejected(reason)) => Response::Refused(reason.code()),
        Err(error) => Response::Failed(error.to_string()),
    }
}

#[derive(Deserialize)]
pub struct StockDelivery {
    pub delivery: String,
    pub sku: Sku,
    pub units: Units,
}

pub fn add_stock(driver: &Driver, delivery: StockDelivery) -> Response<()> {
    let uid = driver.uid_of("stock", &delivery.delivery);
    match driver.send_named::<Stock>(uid, delivery.sku, StockEvent::Add(delivery.units)) {
        Ok(Sent::Done | Sent::Duplicate) => Response::Done(()),
        Ok(Sent::Rejected(reason)) => Response::Refused(reason.code()),
        Err(error) => Response::Failed(error.to_string()),
    }
}

/// The orders of a customer, as a contract the service sends as it is.
pub fn orders(driver: &Driver, customer: Key<Customer>) -> Response<OrderList> {
    match driver.answer(orders_of(customer)) {
        Ok(rows) => Response::Done(order_list(&rows)),
        Err(error) => Response::Failed(error.to_string()),
    }
}

/// Background work: the shell runs it in a loop on its own threads.
pub fn work(driver: &Driver) -> Result<(), DriverError> {
    driver.run_steps()?;
    driver.run_commands()?;
    Ok(())
}
