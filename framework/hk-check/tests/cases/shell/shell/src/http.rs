use axum::{Json, extract::Path};
use hk_query::Query;
use serde::Deserialize;
use shop_kernel::machine::{ShopEvent, ShopRejection, Shop};
use shop_kernel::order::{Approval, Basket, Email, Ticket};
use shop_kernel::order;

/// Fine: an email comes through its decoder, a ticket is an identifier.
#[derive(Deserialize)]
struct JoinRequest {
    email: Email,
    ticket: Ticket,
}

#[derive(Deserialize)]
struct ApproveRequest {
    approval: Approval, //~ hk::D3
}

#[derive(Deserialize)]
enum Incoming {
    Approve(order::Approval), //~ hk::D3
    Join(Email),
}

async fn join(Json(request): Json<JoinRequest>) {}

async fn raw(Json(event): Json<ShopEvent>) {} //~ hk::D3

async fn by_path(Path(ticket): Path<Ticket>, lookup: Query<Shop>) {}

fn parse(body: &str) {
    let event: ShopEvent = serde_json::from_str(body).unwrap(); //~ hk::D3
    let fine: JoinRequest = serde_json::from_str(body).unwrap();
    let turbofish = serde_json::from_slice::<Approval>(body.as_bytes()); //~ hk::D3
    let unnamed = serde_json::from_str(body); //~ hk::D3
    let basket = Basket::deserialize(body); //~ hk::D3
    let email = serde_json::from_str::<Email>(body);
}

fn respond(reason: ShopRejection) -> u16 {
    match reason {
        ShopRejection::Closed => 409, //~ hk::D4
        ShopRejection::Full => 429, //~ hk::D4
    }
}

fn joined(event: &ShopEvent) -> bool {
    if let ShopEvent::Join(_) = event { //~ hk::D4
        return true;
    }
    false
}

fn technical(result: Result<u32, String>) -> u32 {
    match result {
        Ok(n) => n,
        Err(_) => 0,
    }
}
