use flow_kernel::machine::{Order, OrderEvent};
use flow_kernel::order::{Amount, Receipt, Shipment};
use hk_driver::{Delivery, Driver, Reply, Retry};
use serde::Deserialize;

#[derive(Deserialize)]
pub struct PlanRequest {
    plan: String,
    amount: Amount,
}

/// The rule hides in the choice.
fn choose(request: &PlanRequest) -> OrderEvent {
    if request.plan == "pro" { //~ hk::D5
        OrderEvent::Upgrade
    } else {
        OrderEvent::Downgrade
    }
}

/// The same choice, with the event sent from each branch.
fn send_each(driver: &Driver, request: PlanRequest) {
    let key = driver.new_key();
    if request.plan == "pro" { //~ hk::D5
        let _ = driver.send::<Order>(driver.new_uid(), key, OrderEvent::Upgrade);
    } else if request.plan == "basic" {
        let _ = driver.send::<Order>(driver.new_uid(), key, OrderEvent::Downgrade);
    }
}

/// A branch whose value is an event, next to a technical one: `let .. else` instead.
fn decoded(raw: u64) -> Result<OrderEvent, String> {
    let event = match Amount::decode(raw) { //~ hk::D5
        Ok(amount) => OrderEvent::Place(amount),
        Err(_) => return Err("zero_amount".into()),
    };
    Ok(event)
}

fn decoded_once(raw: u64) -> Result<OrderEvent, String> {
    let Ok(amount) = Amount::decode(raw) else { return Err("zero_amount".into()) };
    Ok(OrderEvent::Place(amount))
}

/// A wrapped event next to `None` is technical.
fn wrapped(raw: Option<u64>) -> Option<OrderEvent> {
    match raw {
        Some(cents) => Some(OrderEvent::Place(Amount::decode(cents).ok()?)),
        None => None,
    }
}

/// Wrapped events in two branches are a choice.
fn two_wrapped(pro: bool) -> Option<OrderEvent> {
    match pro { //~ hk::D5
        true => Some(OrderEvent::Upgrade),
        false => Some(OrderEvent::Downgrade),
    }
}

/// A default value is a choice too.
fn defaulted(raw: Option<u64>) -> Amount {
    match raw { //~ hk::D5
        Some(cents) => Amount::decode(cents).unwrap(),
        None => Amount::decode(100).unwrap(),
    }
}

/// The budget of retries is infrastructure: one branch replies, the other retries.
fn budget(delivery: Delivery<Shipment>) -> Result<Reply, Retry> {
    if delivery.attempt() > 3 {
        return Ok(Reply::to::<Order>(key(), OrderEvent::PaymentFailed));
    }
    Err(retry())
}

/// Turning an outcome into one of two events is a rule: it belongs to the kernel.
fn outcome(result: Result<String, String>) -> Result<Reply, Retry> {
    match result { //~ hk::D5
        Ok(raw) => Ok(Reply::to::<Order>(key(), OrderEvent::Paid(Receipt::decode(raw).map_err(|_| retry())?))),
        Err(_) => Ok(Reply::to::<Order>(key(), OrderEvent::PaymentFailed)),
    }
}

fn combinators(pro: bool, event: Option<OrderEvent>) {
    let _ = pro.then(|| OrderEvent::Upgrade); //~ hk::D5
    let _ = pro.then_some(OrderEvent::Upgrade); //~ hk::D5
    let _ = event.unwrap_or(OrderEvent::Downgrade); //~ hk::D5
    let _ = event.map(|e| e);
}

fn technical(result: Result<u32, String>) -> u32 {
    match result {
        Ok(n) => n,
        Err(_) => 0,
    }
}
