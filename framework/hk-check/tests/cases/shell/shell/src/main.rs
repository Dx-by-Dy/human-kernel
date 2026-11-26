mod http;

use hk::__driver::step; //~ hk::D2
use shop_kernel::machine::*; //~ hk::D3

fn main() {
    let sql = "SELECT key FROM entity WHERE machine = ?1"; //~ hk::D1
    let lower = "delete from entity where key = $1"; //~ hk::D1
    let prose = "select a plan from the list";
    let schema = include_str!("schema.sql"); //~ hk::D1
    let key = hk::__driver::entity_key_from_raw(1); //~ hk::D2
}
