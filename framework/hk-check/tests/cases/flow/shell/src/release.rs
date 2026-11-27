use flow_kernel::machine::Order;
use flow_kernel::order::{Amount, Notice, OrderView, Shipment, order_view};
use hk_driver::{Delivery, Reply, Retry};
use serde::Serialize;

#[derive(Serialize)]
struct Body {
    text: String,
}

/// A shell struct that holds a kernel value.
#[derive(Serialize)]
struct Wrapped {
    amount: Amount,
}

fn launder(amount: Amount, view: OrderView, notice: &Notice, shipment: &Shipment, body: Body, wrapped: Wrapped) {
    let _ = serde_json::to_value(&amount); //~ hk::D6
    let _ = serde_json::to_string(&view);
    let _ = serde_json::to_string(notice); //~ hk::D6
    let _ = serde_json::to_vec(shipment); //~ hk::D6
    let _ = serde_json::to_string(&body);
    let _ = serde_json::to_string(&wrapped); //~ hk::D6
    let _ = serde_json::to_string(&wrapped.amount); //~ hk::D6
    let unknown = make();
    let _ = serde_json::to_string(&unknown); //~ hk::D6
    let named: Body = make();
    let _ = serde_json::to_string(&named);
    let _ = amount.to_string(); //~ hk::D6
    let _ = serde_json::json!({ "amount": amount }); //~ hk::D6
    let decoded = Amount::decode(5).unwrap();
    let _ = postcard::to_allocvec(&decoded); //~ hk::D6
    let copy = amount.clone();
    let _ = serde_json::to_string(&copy); //~ hk::D6
}

pub fn ship(delivery: Delivery<Shipment>) -> Result<Reply, Retry> {
    let shipment = delivery.payload();
    let _ = serde_json::to_string(shipment); //~ hk::D6
    for line in shipment.lines() {
        let _ = serde_json::to_string(line);
        let _ = serde_json::to_string(&line.sku);
    }
    Ok(Reply::nothing())
}

fn status(view: OrderView, order: &Order) -> u16 {
    if view.status == "open" { //~ hk::D7
        return 200;
    }
    for note in &view.notes {
        if note.text.is_empty() { //~ hk::D7
            return 204;
        }
    }
    let fresh = order_view(order);
    while fresh.notes.is_empty() {} //~ hk::D7
    let _ = matches!(view.status, "open"); //~ hk::D7
    match view.status { //~ hk::D7
        "open" => 200,
        _ => 404,
    }
}

fn respond(view: OrderView) -> axum::Json<OrderView> {
    axum::Json(view)
}
