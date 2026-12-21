# Shared Echoes contracts

Checkout asks Payments for payment `p1`. Payments asks Orders for order `o1`. Both calls use binary Protobuf over HTTP. Each service runs in its own process and owns an API crate.

| Crate | Public contract or responsibility |
| --- | --- |
| [shop-types](crates/shop-types/src/lib.rs) | Defines `Money` once, with amounts in minor units |
| [orders-api](services/orders/api/src/lib.rs) | Owns `Order`, `GetOrder`, `OrderCreated` and the generated `OrdersClient` |
| [orders-server](services/orders/server/src/lib.rs) | Converts a private record into a public order |
| [payments-api](services/payments/api/src/lib.rs) | Includes the original `Order` and `Money` in `PaymentDetails` |
| [payments-server](services/payments/server/src/lib.rs) | Calls `orders.get_order("o1")` over HTTP |
| [checkout](src/main.rs) | Calls Payments using the generated `PaymentsClient` |

## Run locally

Use the Rust toolchain from the repository root. This standalone Cargo workspace uses the local Orionrs crates. The sample data is in memory. Run the commands in this directory. Build once before starting the three processes.

```sh
cargo build --workspace
cargo test --workspace
```

Run each command in a separate terminal. Use the same nonempty password in all three. These credentials and sample records are for local development only.

```sh
ECHOES_PASSWORD=local-example PORT=3101 cargo run -p orders-server
```

```sh
ECHOES_PASSWORD=local-example PORT=3102 cargo run -p payments-server
```

```sh
ECHOES_PASSWORD=local-example cargo run -p checkout -- p1
```

The order total is 1290 and the payment is 500, both in USD cents. Try `missing` instead of `p1` to see the `paymentNotFound` user error. Stop each server with Ctrl+C.

## Keep a JSON caller or receiver

[Checkout](src/lib.rs) and [Payments](services/payments/server/src/lib.rs) use `Client::new(requester)`, which sends Protobuf by default in Orionrs 5.10. Both API crates mark their methods `, dual` so callers can choose JSON with `.with_json()`. Both servers use `dual_request` to accept either format.

When a destination only accepts JSON, including a Node service using `@orion-js/echoes`, disable Protobuf on the caller for that hop.

| Caller | Destination | Use JSON | Override the endpoint |
| --- | --- | --- | --- |
| Checkout | Payments | `PAYMENTS_PROTOBUF=0` | `PAYMENTS_URL` |
| Payments | Orders | `ORDERS_PROTOBUF=0` | `ORDERS_URL` |

Include `/echoes-services` in each URL. Restart the caller with the variable unset or set to `1` once every destination instance accepts Protobuf. Echoes does not automatically retry a failed Protobuf call as JSON.

The [contract tests](tests/contracts.rs) start both servers on ephemeral ports, inspect the actual HTTP content types and check the nested response. Only the test harness depends on both server crates.

## Publish a Protobuf event

Checkout and the contract tests run without a database. To try [publishing and receiving an order event through Pulse](examples/order_event.rs), use a separate development MongoDB database and run this command from the workspace directory.

```sh
MONGO_URL=mongodb://127.0.0.1:3003/echoes_demo cargo run --example order_event
```

The example calls `publish` and registers `event` without a format flag. Wait for the matching event ID in the output. The program exits automatically after receiving its event.

## Add an operation

Define a distinct input type for each method in the owning API crate. Derive `prost::Message` on the input and response types. For Protobuf, leave the `fn` entry in `echo_api!` unmarked and register the handler with `request`.

For an operation that also needs JSON, add `Serialize` and `Deserialize`, mark the method `, dual` and use `dual_request`. For JSON only, use `, json` and `json_request`. Keep the method string, event topic, Serde field names and Protobuf tags stable across releases.

Orders sets `#[echo(retries = 3, timeout_ms = 5000)]` on the read-only `get_order` call. A caller can disable retries with `OrdersClient::new(echoes.requester().retries(0))`. Both servers use `strict_requests` to check their own API at startup. Remove `.dual_request(get_order)` in the [Orders server](services/orders/server/src/lib.rs) to see the missing handler error.

The [client tests](../../crates/orionrs-echoes/tests/clients.rs) show how to group clients with `echo_clients!`, route calls through an `EchoDispatcher` and check for conflicting registrations across modules.

Other services depend on the API crate through [workspace dependencies](Cargo.toml). Keep the dependency graph acyclic. Put a type in `shop-types` only when it has the same meaning across services.
