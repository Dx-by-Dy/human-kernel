use shop_kernel::machine::{ShopEvent, ShopRejection};

#[test]
fn tests_may_branch_and_write_sql() {
    let sql = "SELECT * FROM entity";
    let reason = ShopRejection::Closed;
    assert!(matches!(reason, ShopRejection::Closed));
    match reason {
        ShopRejection::Closed => {}
        ShopRejection::Full => {}
    }
}

#[test]
fn but_not_forge_kernel_types() {
    let event: ShopEvent = serde_json::from_str("{}").unwrap(); //~ hk::D3
    hk::__driver::step(); //~ hk::D2
}
