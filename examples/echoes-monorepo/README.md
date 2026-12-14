# Shared Echoes contracts

Checkout asks Payments for payment `p1`. Payments asks Orders for order `o1`. Each service runs in its own process and owns an API crate. Both calls use the same Echoes endpoint on different servers.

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

## Switch one call at a time

Both servers accept JSON and Protobuf. Clients start with JSON. Set `PAYMENTS_PROTOBUF=1` on Checkout to use Protobuf when calling Payments. Set `ORDERS_PROTOBUF=1` on Payments to use it when calling Orders. Each caller can override its destination with `PAYMENTS_URL` or `ORDERS_URL`, including the `/echoes-services` path.

The [contract tests](tests/contracts.rs) start both servers on ephemeral ports, inspect the actual HTTP content types and check the nested response. Only the test harness depends on both server crates.

## Add an operation

Define a public input type in the owning API crate and add one `fn` entry to `echo_api!`. Use a new input type for each method. Register its handler in the server crate. Keep the method string, event topic, Serde field names and Protobuf tags stable across releases. A Rust rename can then leave deployed callers unaffected.

Orders sets `#[echo(retries = 3, timeout_ms = 5000)]` on the read-only `get_order` call. The caller can disable retries with `OrdersClient::new(echoes.requester().retries(0))`. Both servers use `strict_requests` to check their own API at startup. Try removing `.dual_request(get_order)` in Orders to see the missing handler error.

For a service split across areas, the [client integration tests](../../crates/orionrs-echoes/tests/clients.rs) show `echo_clients!` composition, a custom dispatcher and the errors produced by conflicting registrations.

Other services depend on the API crate through [workspace dependencies](Cargo.toml). Keep the dependency graph acyclic. Put a type in `shop-types` only when it has the same meaning across services.
