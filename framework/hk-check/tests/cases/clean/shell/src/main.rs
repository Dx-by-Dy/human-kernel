use axum::Json;
use hk_driver::{Driver, Sent};
use orders_kernel::data::Amount;
use orders_kernel::machine::{Order, OrderEvent};
use serde::Deserialize;

/// The body of a request: amounts come through their kernel decoder.
#[derive(Deserialize)]
struct PlaceRequest {
    customer: String,
    amount: Amount,
}

async fn place(driver: &Driver, Json(request): Json<PlaceRequest>) -> Response {
    let customer = match Key::try_from(request.customer.as_str()) {
        Ok(key) => key,
        Err(_) => return bad_request("malformed_key"),
    };
    let event = OrderEvent::Place { customer, amount: request.amount };
    match driver.send::<Order>(uid(), new_key(), event) {
        Ok(Sent::Done) => ok(),
        Ok(Sent::Rejected(reason)) => conflict(reason.code()),
        Ok(Sent::Duplicate) => ok(),
        Err(error) => server_error(error),
    }
}

fn parse(body: &str) -> Option<PlaceRequest> {
    serde_json::from_str::<PlaceRequest>(body).ok()
}

fn main() {
    let label = "select a plan from the list";
    println!("{label}");
}

#[cfg(test)]
mod tests {
    // Tests may branch on kernel types to assert.
    use orders_kernel::machine::OrderRejection;

    fn is_not_yours(reason: &OrderRejection) -> bool {
        matches!(reason, OrderRejection::NotYours)
    }

    fn named(reason: OrderRejection) -> bool {
        match reason {
            OrderRejection::NotYours => true,
            OrderRejection::AlreadyPaid => false,
        }
    }
}
