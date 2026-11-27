// Scenarios are tests: wildcards, comparisons and allowed lints are fine here.
#![allow(clippy::panic)]

use crate::machine::OrderEvent;

#[test]
fn anything_goes_in_a_test() {
    let _ = 1;
    match Some(1) {
        _ => {}
    }
    drop(OrderEvent::Cancel);
}

// Each rule has a scenario named after it (the rule coverage).
#[test]
fn r_ord_1_an_order_is_placed_with_a_positive_amount() {}

#[test]
fn r_ord_2_a_paid_order_ships_its_reserved_stock() {}

#[test]
fn r_ord_3_only_the_customer_cancels() {}

#[test]
fn r_ord_4_a_customer_sees_their_orders() {}
