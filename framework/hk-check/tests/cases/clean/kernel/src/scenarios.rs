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
