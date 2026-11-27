//! What a customer sees: contracts.

use alloc::string::String;
use alloc::vec::Vec;

use hk::{Contract, Key, rule};
use hk_query::Rows;
use serde::Serialize;

use crate::data::OrderKind;
use crate::order::{Order, Status};

/// The orders of a customer, as the client shows them.
#[derive(Serialize)]
pub struct OrderList {
    pub orders: Vec<OrderLine>,
}
impl Contract for OrderList {}

#[derive(Serialize)]
pub struct OrderLine {
    pub order: Key<OrderKind>,
    pub sku: String,
    /// `placed`, `paid`, `cancelled` or `out_of_stock`.
    pub status: &'static str,
}

/// The answer of `orders_of(customer)` as a list.
#[rule("R-ORD-8")]
pub fn order_list(rows: &Rows<Order>) -> OrderList {
    let orders = rows
        .iter()
        .map(|(order, row)| OrderLine { order, sku: String::from(row.sku.text()), status: status_text(row.status) })
        .collect();
    OrderList { orders }
}

fn status_text(status: Status) -> &'static str {
    match status {
        Status::Placed => "placed",
        Status::Paid => "paid",
        Status::Cancelled => "cancelled",
        Status::OutOfStock => "out_of_stock",
    }
}
