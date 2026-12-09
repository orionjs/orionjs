//! Subscriptions over WebSocket, against a real server and `graphql-ws` messages.

use std::time::Duration;

use async_graphql::{Context, Data, EmptyMutation, Object, SimpleObject, Subscription};
use futures_util::{SinkExt, StreamExt};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use tokio_tungstenite::tungstenite::Message;
use tokio_tungstenite::tungstenite::client::IntoClientRequest;

use crate::{PubSub, PubSubStream, Subscriptions, channel_name};

#[derive(Clone, Serialize, Deserialize, SimpleObject)]
struct Call {
    #[graphql(name = "_id")]
    #[serde(rename = "_id")]
    id: String,
    status: String,
}

struct Role(String);

struct Query;

#[Object]
impl Query {
    async fn ping(&self) -> bool {
        true
    }
}

struct Subscriptions_;

#[Subscription(name = "Subscription")]
impl Subscriptions_ {
    async fn on_call_update(&self, context: &Context<'_>, channel: String) -> async_graphql::Result<PubSubStream<Call>> {
        let _ = channel;
        let can_subscribe = context.data_opt::<Role>().is_some_and(|role| role.0 == "admin");
        if !can_subscribe {
            return Ok(PubSubStream::closed());
        }
        Ok(context.data::<PubSub>()?.subscribe(context).await?)
    }
}

#[test]
fn names_channels_like_orionjs() {
    // `getChannelName` of @orion-js/graphql, computed with `hashObject` in JS.
    assert_eq!(
        channel_name("onCallUpdate", &json!({"channel": "all"})),
        "onCallUpdate_20990f91a5ad8e54d197d9e5873e89b4f9cf99f31b552e40897ed98a5eb6a2d0"
    );
    assert_eq!(channel_name("a", &json!({})), "a_44136fa355b3678a1146ad16f7e8649e94fb4fc21fe77e8310c060f61caaff8a");
    let params = json!({"filter": {"tags": ["a", "b"], "status": "open"}, "limit": 2, "channel": "all"});
    assert_eq!(channel_name("a", &params), "a_ace2b08bddf67b7263b8dbeb1f383f8901bc4cc7121263cdb5b48cab51d8f475");
}

async fn serve(pubsub: PubSub) -> String {
    let schema = crate::schema(Query, EmptyMutation, Subscriptions_).data(pubsub).finish();
    let subscriptions = Subscriptions::new(schema).on_connection_init(|params| async move {
        let mut data = Data::default();
        if let Some(jwt) = params.get("jwt").and_then(Value::as_str) {
            data.insert(Role(jwt.to_string()));
        }
        data
    });
    let router = axum::Router::new().route("/subscriptions", subscriptions.route());
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = listener.local_addr().unwrap();
    tokio::spawn(async move { axum::serve(listener, router).await.unwrap() });
    format!("ws://{address}/subscriptions")
}

type Client = tokio_tungstenite::WebSocketStream<tokio_tungstenite::MaybeTlsStream<tokio::net::TcpStream>>;

/// A `graphql-ws` client (what `createClient` of `graphql-ws` sends) subscribed to
/// `onCallUpdate` as `jwt`.
async fn subscribe(url: &str, jwt: &str) -> Client {
    let mut request = url.into_client_request().unwrap();
    request.headers_mut().insert("sec-websocket-protocol", "graphql-transport-ws".parse().unwrap());
    let (mut client, response) = tokio_tungstenite::connect_async(request).await.unwrap();
    assert_eq!(response.headers()["sec-websocket-protocol"], "graphql-transport-ws");
    send(&mut client, json!({"type": "connection_init", "payload": {"jwt": jwt}})).await;
    assert_eq!(receive(&mut client).await, json!({"type": "connection_ack"}));
    let query = r#"subscription { onCallUpdate(channel: "all") { _id status } }"#;
    send(&mut client, json!({"id": "1", "type": "subscribe", "payload": {"query": query}})).await;
    client
}

async fn send(client: &mut Client, message: Value) {
    client.send(Message::Text(message.to_string().into())).await.unwrap();
}

async fn receive(client: &mut Client) -> Value {
    loop {
        let message = tokio::time::timeout(Duration::from_secs(5), client.next()).await.unwrap().unwrap().unwrap();
        if let Message::Text(text) = message {
            return serde_json::from_str(&text).unwrap();
        }
    }
}

#[tokio::test]
async fn serves_subscriptions_over_graphql_ws() {
    let pubsub = PubSub::memory();
    let url = serve(pubsub.clone()).await;

    let mut admin = subscribe(&url, "admin").await;
    // Publish until the subscription is in place.
    let publisher = tokio::spawn(async move {
        let call = Call { id: "c1".into(), status: "open".into() };
        loop {
            pubsub.publish("onCallUpdate", &json!({"channel": "all"}), &call).await.unwrap();
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
    });
    let event = receive(&mut admin).await;
    publisher.abort();
    assert_eq!(
        event,
        json!({"id": "1", "type": "next", "payload": {"data": {"onCallUpdate": {"_id": "c1", "status": "open"}}}})
    );

    // `canSubscribe` false: the subscription completes right away, like Orionjs.
    let mut operator = subscribe(&url, "operator").await;
    assert_eq!(receive(&mut operator).await, json!({"id": "1", "type": "complete"}));
}

/// A channel named another way (Orionjs v3 hashed params with `object-hash`).
#[tokio::test]
async fn publishes_on_channels_named_another_way() {
    let pubsub = PubSub::memory();
    let mut events = pubsub.subscribe_to_channel::<Call>("onCallUpdate_v3hash", "onCallUpdate").await.unwrap();
    let call = Call { id: "c1".into(), status: "open".into() };
    pubsub.publish_to_channel("onCallUpdate_v3hash", "onCallUpdate", &call).await.unwrap();
    let event = tokio::time::timeout(Duration::from_secs(1), events.next()).await.unwrap().unwrap();
    assert_eq!(event.id, "c1");
}

#[cfg(feature = "redis")]
mod redis {
    use std::time::Duration;

    use futures_util::StreamExt;
    use serde_json::{Value, json};

    use crate::{PubSub, channel_name};

    const URL: &str = "redis://127.0.0.1:6379";

    /// The format of `RedisPubSub` (`graphql-redis-subscriptions`): `JSON.stringify(payload)`
    /// published on the channel name, both ways.
    #[tokio::test]
    async fn speaks_graphql_redis_subscriptions() {
        let name = format!("orionrsTest{}", orionrs_mongo::random_id());
        let params = json!({"channel": "all"});
        let channel = channel_name(&name, &params);
        let pubsub = PubSub::redis(URL).await.unwrap();
        let client = ::redis::Client::open(URL).unwrap();
        let mut connection = client.get_multiplexed_async_connection().await.unwrap();

        // From a Node replica to a Rust subscriber.
        let mut events = pubsub.subscribe_to::<Value>(&name, &params).await.unwrap();
        let from_node = json!({name.clone(): {"_id": "c1", "status": "open"}}).to_string();
        let _: i64 = ::redis::cmd("PUBLISH").arg(&channel).arg(&from_node).query_async(&mut connection).await.unwrap();
        let event = tokio::time::timeout(Duration::from_secs(5), events.next()).await.unwrap().unwrap();
        assert_eq!(event, json!({"_id": "c1", "status": "open"}));

        // From Rust to a Node subscriber.
        let (mut sink, mut messages) = client.get_async_pubsub().await.unwrap().split();
        sink.subscribe(&channel).await.unwrap();
        pubsub.publish(&name, &params, &json!({"_id": "c2"})).await.unwrap();
        let message = tokio::time::timeout(Duration::from_secs(5), messages.next()).await.unwrap().unwrap();
        let payload: Value = serde_json::from_slice(message.get_payload_bytes()).unwrap();
        assert_eq!(payload, json!({name.clone(): {"_id": "c2"}}));

        // The last local subscriber unsubscribes the channel in Redis.
        drop(events);
        sink.unsubscribe(&channel).await.unwrap();
        let mut subscribers = 1;
        for _ in 0..100 {
            let counts: Vec<(String, i64)> = ::redis::cmd("PUBSUB").arg("NUMSUB").arg(&channel).query_async(&mut connection).await.unwrap();
            subscribers = counts[0].1;
            if subscribers == 0 {
                break;
            }
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
        assert_eq!(subscribers, 0);
    }
}

/// When the app stops, its subscriptions are closed with `1001` and the app waits for them.
#[tokio::test]
async fn closes_connections_when_the_app_stops() {
    let shutdown = orionrs_core::Shutdown::new();
    let schema = crate::schema(Query, EmptyMutation, Subscriptions_).data(PubSub::memory()).finish();
    let router = axum::Router::new()
        .route("/subscriptions", Subscriptions::new(schema).route())
        .layer(axum::Extension(shutdown.clone()));
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = listener.local_addr().unwrap();
    tokio::spawn(async move { axum::serve(listener, router).await.unwrap() });
    let mut client = subscribe(&format!("ws://{address}/subscriptions"), "admin").await;

    shutdown.stop();
    let close = loop {
        let message = tokio::time::timeout(Duration::from_secs(5), client.next()).await.unwrap().unwrap().unwrap();
        if let Message::Close(frame) = message {
            break frame.unwrap();
        }
    };
    assert_eq!(u16::from(close.code), 1001);
    tokio::time::timeout(Duration::from_secs(5), shutdown.closed()).await.unwrap();
}
