use alloc::string::String;
use alloc::vec::Vec;

use hk::{Contract, rule};
use serde::Serialize;

use crate::machine::{Order, State};

/// What a customer sees of an order.
#[derive(Serialize)]
pub struct OrderView {
    pub status: &'static str,
    pub notes: Vec<Note>,
}
impl Contract for OrderView {}

#[derive(Serialize)]
pub struct Note {
    pub text: String,
}

#[rule("R-ORD-4")]
pub fn order_view(order: &Order) -> OrderView {
    let status = match &order.0 {
        State::Placed { .. } => "placed",
        State::Paid { .. } => "paid",
        State::Cancelled { .. } => "cancelled",
    };
    OrderView { status, notes: Vec::new() }
}
