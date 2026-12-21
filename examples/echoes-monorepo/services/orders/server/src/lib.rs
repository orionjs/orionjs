use orders_api::{GetOrder, Order, OrdersClient};
use orionrs::prelude::*;
use shop_types::Money;

// The storage representation stays private to Orders.
struct OrderRecord {
    id: &'static str,
    subtotal: i64,
    shipping: i64,
}

const SAMPLE: OrderRecord = OrderRecord { id: "o1", subtotal: 1200, shipping: 90 };

async fn get_order(query: GetOrder) -> Result<Order> {
    if query.order_id != SAMPLE.id {
        return Err(Error::user("orderNotFound", "Order not found"));
    }
    Ok(Order {
        id: SAMPLE.id.into(),
        total: Money { amount_minor: SAMPLE.subtotal + SAMPLE.shipping, currency: "USD".into() },
    })
}

pub fn register(echoes: Echoes) -> Echoes {
    echoes.strict_requests::<OrdersClient>().dual_request(get_order)
}
