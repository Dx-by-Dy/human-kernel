//! The shell on the real driver over SQLite, with a fake warehouse and a clock the
//! test moves.

use std::sync::{Arc, Mutex};

use hk_core::{Duration, Instant, Key};
use hk_driver::{Decided, Driver, ManualClock};
use orders_kernel::data::{Amount, Customer, OrderKind, Sku, Units};
use orders_kernel::order::Order;
use orders_shell::{
    CancelRequest, PaymentReport, PlaceRequest, Response, StockDelivery, Unavailable, Warehouse, add_stock, cancel,
    open, orders, paid, place,
};

const START: Instant = Instant::from_seconds(1_767_261_600);

#[derive(Default)]
struct FakeWarehouse {
    shipped: Mutex<Vec<(Key<OrderKind>, String)>>,
    down: Mutex<bool>,
}

impl Warehouse for FakeWarehouse {
    fn ship(&self, order: Key<OrderKind>, sku: &str) -> Result<(), Unavailable> {
        if *self.down.lock().unwrap() {
            return Err(Unavailable);
        }
        self.shipped.lock().unwrap().push((order, sku.to_string()));
        Ok(())
    }
}

fn shop(name: &str) -> (Driver, ManualClock, Arc<FakeWarehouse>) {
    let path = std::env::temp_dir().join(format!("orders-shell-{name}-{}.db", std::process::id()));
    for suffix in ["", "-wal", "-shm"] {
        let _ = std::fs::remove_file(format!("{}{suffix}", path.display()));
    }
    let clock = ManualClock::starting_at(START);
    let warehouse = Arc::new(FakeWarehouse::default());
    let driver = open(&path, clock.clone(), warehouse.clone()).unwrap();
    (driver, clock, warehouse)
}

fn sku() -> Sku {
    Sku::decode("A-1".to_string()).ok().unwrap()
}

fn stock(driver: &Driver, units: u32) {
    let delivery = StockDelivery { delivery: "d-1".into(), sku: sku(), units: Units::decode(units).ok().unwrap() };
    assert_eq!(add_stock(driver, delivery), Response::Done(()));
}

fn order(driver: &Driver, request: &str, customer: Key<Customer>) -> Key<OrderKind> {
    let request =
        PlaceRequest { request: request.into(), customer, sku: sku(), amount: Amount::decode(500).ok().unwrap() };
    let Response::Done(order) = place(driver, request) else { panic!("the order was not placed") };
    driver.run_until_idle().unwrap();
    order
}

fn statuses(driver: &Driver, customer: Key<Customer>) -> Vec<&'static str> {
    let Response::Done(list) = orders(driver, customer) else { panic!("no order list") };
    list.orders.iter().map(|line| line.status).collect()
}

#[test]
fn a_paid_order_ships_once_even_when_the_payment_is_reported_twice() {
    let (driver, _clock, warehouse) = shop("paid");
    stock(&driver, 1);
    let customer = driver.new_key();
    let placed = order(&driver, "r-1", customer);
    let report =
        || PaymentReport { payment: "p-1".into(), order: placed, customer, amount: Amount::decode(500).ok().unwrap() };
    assert_eq!(paid(&driver, report()), Response::Done(()));
    assert_eq!(paid(&driver, report()), Response::Done(()));
    driver.run_until_idle().unwrap();
    assert_eq!(*warehouse.shipped.lock().unwrap(), [(placed, "A-1".to_string())]);
    assert_eq!(statuses(&driver, customer), ["paid"]);
}

#[test]
fn a_shipment_waits_while_the_warehouse_is_down() {
    let (driver, clock, warehouse) = shop("down");
    stock(&driver, 1);
    let customer = driver.new_key();
    let placed = order(&driver, "r-1", customer);
    *warehouse.down.lock().unwrap() = true;
    let report =
        PaymentReport { payment: "p-1".into(), order: placed, customer, amount: Amount::decode(500).ok().unwrap() };
    assert_eq!(paid(&driver, report), Response::Done(()));
    driver.run_until_idle().unwrap();
    assert!(warehouse.shipped.lock().unwrap().is_empty());
    *warehouse.down.lock().unwrap() = false;
    clock.advance_to(START.saturating_add(Duration::seconds(30)));
    driver.run_until_idle().unwrap();
    assert_eq!(warehouse.shipped.lock().unwrap().len(), 1);
}

#[test]
fn a_refusal_comes_back_as_its_code() {
    let (driver, _clock, _warehouse) = shop("refused");
    stock(&driver, 1);
    let (anna, boris) = (driver.new_key(), driver.new_key());
    let placed = order(&driver, "r-1", anna);
    let request = CancelRequest { request: "c-1".into(), order: placed, customer: boris };
    assert_eq!(cancel(&driver, request), Response::Refused("not_yours"));
}

#[test]
fn an_unpaid_order_is_cancelled_after_24_hours_and_the_trace_says_why() {
    let (driver, clock, _warehouse) = shop("expired");
    stock(&driver, 1);
    let customer = driver.new_key();
    let placed = order(&driver, "r-1", customer);
    clock.advance_to(START.saturating_add(Duration::hours(24)));
    driver.run_until_idle().unwrap();
    assert_eq!(statuses(&driver, customer), ["cancelled"]);
    let trace = driver.trace_of::<Order>(placed).unwrap();
    let last = trace.last().unwrap();
    assert_eq!(last.decided, Decided::Record);
    assert_eq!(last.rules, ["R-ORD-3", "R-ORD-6"]);
    assert_eq!(last.commands, ["stock"]);
}
