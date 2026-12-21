//! Typed clients used from a different crate, with contracts split across modules.

#![allow(clippy::unwrap_used, clippy::panic)]

use std::sync::{Arc, Mutex};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Duration;

use orionrs_core::Result;
use orionrs_echoes::{EchoDispatcher, EchoRequest, Echoes, Requester, echo_clients};
use prost::Message;
use serde::{Serialize, de::DeserializeOwned};

mod orders {
    #[derive(Clone, prost::Message, serde::Serialize, serde::Deserialize)]
    pub struct GetOrder {
        #[prost(string, tag = "1")]
        pub id: String,
    }

    orionrs_echoes::echo_api! {
        pub OrdersClient("main") {
            #[echo(retries = 3, timeout_ms = 5000)]
            fn get_order(GetOrder) -> String = "getOrder", dual;
        }
    }
}

mod users {
    #[derive(Clone, prost::Message)]
    pub struct CountUsers {}

    orionrs_echoes::echo_api! {
        pub UsersClient("main") {
            #[echo(timeout_ms = 1000)]
            fn count_users(CountUsers) -> u32 = "countUsers";
        }
    }
}

mod delivery {
    #[derive(Debug, serde::Serialize, serde::Deserialize)]
    pub struct GetOrder {}

    orionrs_echoes::echo_api! {
        pub DeliveryClient("delivery") {
            fn get_order(GetOrder) -> bool = "getOrder", json;
        }
    }
}

echo_clients! {
    pub MainClient {
        orders: orders::OrdersClient,
        users: users::UsersClient,
    }
}
echo_clients! { pub Clients { main: MainClient, delivery: delivery::DeliveryClient } }

type Call = (&'static str, &'static str, bool);

// Only this dispatcher knows the physical routes. The API crates use logical services.
#[derive(Clone)]
struct Routed {
    requester: Requester,
    calls: Arc<Mutex<Vec<Call>>>,
}

impl Routed {
    fn route<P: EchoRequest>(&self, binary: bool) -> &'static str {
        let service = P::SERVICE.unwrap();
        self.calls.lock().unwrap().push((service, P::METHOD, binary));
        match service {
            "main" => "primary",
            "delivery" => "courier",
            _ => panic!("unknown service"),
        }
    }
}

impl EchoDispatcher for Routed {
    async fn send_json<P>(&self, params: &P) -> Result<P::Response>
    where
        P: EchoRequest + Serialize,
        P::Response: DeserializeOwned,
    {
        self.requester.request_json(self.route::<P>(false), params).await
    }

    async fn send<P>(&self, params: &P) -> Result<P::Response>
    where
        P: EchoRequest + Message,
        P::Response: Message + Default,
    {
        self.requester.request(self.route::<P>(true), params).await
    }
}

async fn serve(echoes: Echoes) -> String {
    let (router, _) = echoes.password("test").start().await.unwrap();
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = listener.local_addr().unwrap();
    tokio::spawn(async move { axum::serve(listener, router).await.unwrap() });
    format!("http://{address}/echoes-services")
}

#[tokio::test]
async fn typed_dispatch_across_services_and_areas() {
    assert_eq!(orders::GetOrder::RETRIES, Some(3));
    assert_eq!(orders::GetOrder::TIMEOUT, Some(Duration::from_secs(5)));
    assert_eq!(users::CountUsers::RETRIES, None);
    assert_eq!(users::CountUsers::TIMEOUT, Some(Duration::from_secs(1)));
    assert_eq!(delivery::GetOrder::TIMEOUT, None);

    let main = Echoes::new().strict_requests::<MainClient>()
        .dual_request(|q: orders::GetOrder| async move { Ok(q.id) })
        .request(|_: users::CountUsers| async { Ok(42) });
    let delivery = Echoes::new().strict_requests::<delivery::DeliveryClient>()
        .json_request(|_: delivery::GetOrder| async { Ok(true) });
    let requester = Echoes::new().password("test")
        .service("primary", serve(main).await)
        .service("courier", serve(delivery).await)
        .requester();
    let calls = Arc::default();
    let echoes = Clients::with_dispatcher(Routed { requester, calls: Arc::clone(&calls) });
    tokio::spawn(async move {
        let order = || orders::GetOrder { id: "o1".into() };
        assert_eq!(echoes.main().orders().with_json().get_order(order()).await.unwrap(), "o1");
        assert_eq!(echoes.main().orders().get_order(order()).await.unwrap(), "o1");
        assert!(echoes.delivery().get_order(delivery::GetOrder {}).await.unwrap());
        let json = echoes.with_json();
        assert_eq!(json.main().orders().get_order(order()).await.unwrap(), "o1");
        assert_eq!(json.main().with_protobuf().orders().get_order(order()).await.unwrap(), "o1");
        assert_eq!(json.main().users().count_users(users::CountUsers {}).await.unwrap(), 42);
    }).await.unwrap();
    assert_eq!(*calls.lock().unwrap(), [
        ("main", "getOrder", false),
        ("main", "getOrder", true),
        ("delivery", "getOrder", false),
        ("main", "getOrder", false),
        ("main", "getOrder", true),
        ("main", "countUsers", true),
    ]);
}

#[tokio::test]
async fn protobuf_retries_use_the_operation_policy_unless_explicitly_disabled() {
    let attempts = Arc::new(AtomicUsize::new(0));
    let seen = Arc::clone(&attempts);
    let flaky = axum::middleware::from_fn(move |request: axum::extract::Request, next: axum::middleware::Next| {
        let attempt = seen.fetch_add(1, Ordering::SeqCst);
        async move {
            if attempt == 0 {
                return Err(axum::http::StatusCode::SERVICE_UNAVAILABLE);
            }
            Ok(next.run(request).await)
        }
    });
    let server = Echoes::new().layer(flaky).request(|q: orders::GetOrder| async move { Ok(q.id) });
    let requester = Echoes::new().password("test").service("main", serve(server).await).requester();
    let order = || orders::GetOrder { id: "o1".into() };
    let client = Clients::new(requester.clone());
    assert_eq!(client.main().orders().get_order(order()).await.unwrap(), "o1");
    assert_eq!(attempts.swap(0, Ordering::SeqCst), 2);

    let client = Clients::new(requester.retries(0));
    let error = client.main().orders().get_order(order()).await.unwrap_err();
    assert!(error.message().ends_with("status code 503"));
    assert_eq!(attempts.load(Ordering::SeqCst), 1);
}

#[tokio::test]
async fn strict_registration_checks_every_area_on_the_endpoint() {
    let server = Echoes::new().strict_requests::<MainClient>()
        .request(|q: orders::GetOrder| async move { Ok(q.id) });
    let error = server.start().await.unwrap_err().message();
    assert!(error.contains("'getOrder' requires JSON and Protobuf"), "{error}");
    assert!(error.contains("missing handler for 'countUsers'"), "{error}");

    // Separate endpoints may reuse a wire name. One endpoint cannot serve both contracts.
    let server = Echoes::new().strict_requests::<Clients>()
        .dual_request(|q: orders::GetOrder| async move { Ok(q.id) })
        .json_request(|_: delivery::GetOrder| async { Ok(true) });
    let error = server.start().await.unwrap_err().message();
    assert!(error.contains("duplicate declaration for 'getOrder'"), "{error}");
    assert!(error.contains("duplicate handler for 'getOrder'"), "{error}");
}
