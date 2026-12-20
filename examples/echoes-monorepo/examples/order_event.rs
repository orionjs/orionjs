use std::time::Duration;

use orders_api::OrderCreated;
use orionrs::prelude::*;
use orionrs::pulse::ConnectOptions;
use tokio::{sync::mpsc, time::timeout};

#[tokio::main(flavor = "current_thread")]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    let db = orionrs::mongo::connect_url(&std::env::var("MONGO_URL")?).await?;
    let (received, mut deliveries) = mpsc::unbounded_channel();
    let echoes = Echoes::new()
        .pulse(ConnectOptions::new(db, "order-example"))
        .protobuf_event(move |order: OrderCreated, ctx: EventContext| {
            let _ = received.send((ctx.event_id, order.order_id));
            async { Ok(()) }
        });

    // Subscribe before publishing. A new Pulse group starts at the latest event.
    let (_, handle) = echoes.start().await?;
    let result = timeout(Duration::from_secs(15), async {
        let order = OrderCreated { order_id: "o1".into() };
        let sent = handle.publisher().publish_protobuf(&order).await?;
        println!("Published {}", sent.id);
        while let Some((id, order_id)) = deliveries.recv().await {
            if id == sent.id {
                println!("Received {id} for order {order_id}");
                return Ok(());
            }
        }
        Err(Error::internal("Order subscription stopped"))
    }).await;
    handle.stop().await;
    result??;
    Ok(())
}
