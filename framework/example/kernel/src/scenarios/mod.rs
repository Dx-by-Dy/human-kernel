//! Business scenarios: each one is named after the rule it checks (R-ORD-2 →
//! `r_ord_2_...`). They run on the simulator: no database, no network.

use alloc::string::String;
use alloc::vec::Vec;

use hk::testing::Sim;
use hk::{Duration, Instant, Key};

use crate::data::{Amount, Customer, OrderKind, Shipment, Sku, Units};
use crate::order::{Order, OrderEvent, OrderRejection, State, orders_of};
use crate::stock::{Stock, StockEvent, StockRejection};
use crate::view::order_list;

const START: Instant = Instant::from_seconds(1_767_261_600); // 2026-01-01 10:00 UTC

/// A simulator whose every quiet moment checks that no reservation is lost.
fn world() -> Sim {
    let mut sim = Sim::starting_at(START);
    sim.invariant("R-ORD-6: every reserved unit is held by an order or shipped", reservations_kept);
    sim
}

/// The units a stock counts as reserved are exactly those that orders hold or shipped.
fn reservations_kept(sim: &Sim) -> bool {
    let orders = sim.all::<Order>();
    sim.all::<Stock>().into_iter().all(|(stock, level)| {
        let held = orders
            .iter()
            .filter(|(_, order)| match &order.0 {
                State::AwaitingPayment { held, .. } | State::Paid { held, .. } => held.stock == stock,
                State::AwaitingStock { .. } | State::Cancelled { .. } | State::Unavailable { .. } => false,
            })
            .count();
        u32::try_from(held) == Ok(level.0.reserved)
    })
}

fn sku(code: &str) -> Sku {
    Sku::decode(String::from(code)).ok().unwrap()
}

fn cents(amount: u64) -> Amount {
    Amount::decode(amount).ok().unwrap()
}

fn add(sim: &mut Sim, code: &str, count: u32) {
    let units = Units::decode(count).ok().unwrap();
    sim.accept_named::<Stock>(sku(code), StockEvent::Add(units));
}

/// Places an order and delivers what it starts.
fn place(sim: &mut Sim, customer: Key<Customer>, code: &str, amount: u64) -> Key<OrderKind> {
    let order = sim.new_key();
    sim.accept::<Order>(order, OrderEvent::Place { customer, sku: sku(code), amount: cents(amount) });
    sim.deliver_all();
    order
}

fn state(sim: &Sim, order: Key<OrderKind>) -> &State {
    &sim.state::<Order>(order).unwrap().0
}

fn available(sim: &Sim, code: &str) -> u32 {
    sim.state_named::<Stock>(&sku(code)).unwrap().0.available
}

#[test]
fn r_ord_1_an_amount_is_positive_and_a_sku_is_well_formed() {
    assert!(Amount::decode(0).is_err());
    assert!(Amount::decode(1).is_ok());
    assert!(Sku::decode(String::from("a-1")).is_err());
    assert!(Sku::decode(String::from("")).is_err());
    assert!(Sku::decode(String::from("A-1234567890ABCD")).is_ok());
    assert!(Sku::decode(String::from("A-1234567890ABCDE")).is_err());
}

#[test]
fn r_ord_2_placing_an_order_reserves_a_unit() {
    let mut sim = world();
    add(&mut sim, "A-1", 2);
    let customer = sim.new_key();
    let order = place(&mut sim, customer, "A-1", 500);
    assert!(matches!(state(&sim, order), State::AwaitingPayment { .. }));
    assert_eq!(available(&sim, "A-1"), 1);
}

#[test]
fn r_ord_2_an_item_nobody_stocked_ends_out_of_stock() {
    let mut sim = world();
    let customer = sim.new_key();
    let order = place(&mut sim, customer, "A-1", 500);
    assert!(matches!(state(&sim, order), State::Unavailable { .. }));
}

#[test]
fn r_ord_2_of_two_orders_for_the_last_unit_one_gets_it() {
    let mut sim = world();
    add(&mut sim, "A-1", 1);
    let (anna, boris) = (sim.new_key(), sim.new_key());
    let first = sim.new_key();
    let second = sim.new_key();
    sim.accept::<Order>(first, OrderEvent::Place { customer: anna, sku: sku("A-1"), amount: cents(500) });
    sim.accept::<Order>(second, OrderEvent::Place { customer: boris, sku: sku("A-1"), amount: cents(500) });
    sim.deliver_all();
    assert!(matches!(state(&sim, first), State::AwaitingPayment { .. }));
    assert!(matches!(state(&sim, second), State::Unavailable { .. }));
}

#[test]
fn r_ord_3_an_order_not_paid_in_24_hours_is_cancelled_and_its_unit_goes_back() {
    let mut sim = world();
    add(&mut sim, "A-1", 1);
    let customer = sim.new_key();
    let order = place(&mut sim, customer, "A-1", 500);
    sim.advance_to(START.saturating_add(Duration::hours(24)).saturating_add(Duration::seconds(-60)));
    assert!(matches!(state(&sim, order), State::AwaitingPayment { .. }));
    sim.advance_to(START.saturating_add(Duration::hours(24)));
    assert!(matches!(state(&sim, order), State::Cancelled { .. }));
    assert_eq!(available(&sim, "A-1"), 1);
}

#[test]
fn r_ord_4_only_the_customer_pays_or_cancels() {
    let mut sim = world();
    add(&mut sim, "A-1", 1);
    let (anna, boris) = (sim.new_key(), sim.new_key());
    let order = place(&mut sim, anna, "A-1", 500);
    let paid = sim.send::<Order>(order, OrderEvent::Pay { actor: boris, paid: cents(500) });
    assert!(matches!(paid, Err(OrderRejection::NotYours)));
    let cancelled = sim.send::<Order>(order, OrderEvent::Cancel { actor: boris });
    assert!(matches!(cancelled, Err(OrderRejection::NotYours)));
}

#[test]
fn r_ord_5_paying_the_exact_amount_ships_the_order() {
    let mut sim = world();
    add(&mut sim, "A-1", 1);
    let customer = sim.new_key();
    let order = place(&mut sim, customer, "A-1", 500);
    sim.accept::<Order>(order, OrderEvent::Pay { actor: customer, paid: cents(500) });
    assert!(matches!(state(&sim, order), State::Paid { .. }));
    let shipped: Vec<(Key<OrderKind>, &str)> =
        sim.executed::<Shipment>().iter().map(|s| (s.order(), s.sku())).collect();
    assert_eq!(shipped, [(order, "A-1")]);
    // The trace says which rule shipped it.
    assert_eq!(sim.trace().last().map(|step| step.rules.clone()), Some(Vec::from(["R-ORD-5"])));
}

#[test]
fn r_ord_5_a_payment_of_another_amount_is_refused() {
    let mut sim = world();
    add(&mut sim, "A-1", 1);
    let customer = sim.new_key();
    let order = place(&mut sim, customer, "A-1", 500);
    let paid = sim.send::<Order>(order, OrderEvent::Pay { actor: customer, paid: cents(499) });
    assert!(matches!(paid, Err(OrderRejection::WrongAmount)));
    assert!(sim.executed::<Shipment>().is_empty());
}

#[test]
fn r_ord_6_a_cancelled_order_gives_its_unit_back() {
    let mut sim = world();
    add(&mut sim, "A-1", 1);
    let customer = sim.new_key();
    let order = place(&mut sim, customer, "A-1", 500);
    assert_eq!(available(&sim, "A-1"), 0);
    sim.accept::<Order>(order, OrderEvent::Cancel { actor: customer });
    sim.deliver_all();
    assert_eq!(available(&sim, "A-1"), 1);
}

#[test]
fn r_ord_6_an_order_cancelled_before_the_stock_answers_gives_the_unit_back() {
    let mut sim = world();
    add(&mut sim, "A-1", 1);
    let customer = sim.new_key();
    let order = sim.new_key();
    sim.accept::<Order>(order, OrderEvent::Place { customer, sku: sku("A-1"), amount: cents(500) });
    sim.accept::<Order>(order, OrderEvent::Cancel { actor: customer });
    sim.deliver_all();
    assert!(matches!(state(&sim, order), State::Cancelled { .. }));
    assert_eq!(available(&sim, "A-1"), 1);
}

#[test]
fn r_ord_7_a_fourth_order_waiting_for_payment_is_refused() {
    let mut sim = world();
    add(&mut sim, "A-1", 10);
    let customer = sim.new_key();
    let first = place(&mut sim, customer, "A-1", 500);
    place(&mut sim, customer, "A-1", 500);
    place(&mut sim, customer, "A-1", 500);
    let fourth = sim.new_key();
    let placed = sim.send::<Order>(fourth, OrderEvent::Place { customer, sku: sku("A-1"), amount: cents(500) });
    assert!(matches!(placed, Err(OrderRejection::TooManyWaiting)));
    sim.accept::<Order>(first, OrderEvent::Pay { actor: customer, paid: cents(500) });
    place(&mut sim, customer, "A-1", 500);
}

#[test]
fn r_ord_8_a_customer_sees_their_orders() {
    let mut sim = world();
    add(&mut sim, "A-1", 1);
    let (anna, boris) = (sim.new_key(), sim.new_key());
    let paid = place(&mut sim, anna, "A-1", 500);
    sim.accept::<Order>(paid, OrderEvent::Pay { actor: anna, paid: cents(500) });
    let missing = place(&mut sim, anna, "A-1", 500);
    place(&mut sim, boris, "A-1", 500);
    let list = order_list(&sim.answer(orders_of(anna)));
    let mut seen: Vec<(Key<OrderKind>, &str)> = list.orders.iter().map(|line| (line.order, line.status)).collect();
    seen.sort();
    let mut expected = Vec::from([(paid, "paid"), (missing, "out_of_stock")]);
    expected.sort();
    assert_eq!(seen, expected);
}

#[test]
fn r_stk_1_stock_holds_at_most_a_million_units() {
    let mut sim = world();
    add(&mut sim, "A-1", 1_000_000);
    let more = sim.send_named::<Stock>(sku("A-1"), StockEvent::Add(Units::decode(1).ok().unwrap()));
    assert!(matches!(more, Err(StockRejection::TooMany)));
    assert!(Units::decode(0).is_err());
    assert!(Units::decode(1_000_001).is_err());
}
