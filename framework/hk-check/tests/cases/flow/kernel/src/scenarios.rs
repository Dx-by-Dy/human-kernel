use hk::rule;

#[test]
fn r_ord_1_an_order_has_a_positive_amount() {}

#[test]
fn r_ord_9_a_rule_that_does_not_exist() {} //~ hk::E1

#[test]
#[rule("R-ORD-2")]
fn a_paid_order_keeps_its_receipt() {}

fn world(sim: &mut Sim) {
    sim.invariant("R-ORD-3: every order has a view", |_| true);
}
