mod choice;
mod release;

use flow_kernel::machine::{Order, OrderEvent};
use flow_kernel::order::{Notice, Shipment};
use hk_driver::{Builder, Delivery, Reply};

fn main() {
    let _driver = Builder::open("orders.db", clock())
        .machine::<Order>("order")
        .executor::<Shipment>("ship", release::ship)
        .executor("notify", |delivery: Delivery<Notice>| {
            let _ = delivery.payload().text();
            Ok(Reply::to::<Order>(key(), OrderEvent::Downgrade))
        })
        .start();
}
