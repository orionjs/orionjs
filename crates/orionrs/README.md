# orionrs

Orion runs your Axum routers on Tokio and handles graceful shutdown. Add MongoDB, workers or messaging when your service needs them.

## Build an app API

For new apps, start with [Protobuf and ConnectRPC](https://orionrs.dev/overview/quickstart). The [catalog example](https://github.com/orionjs/orionjs/tree/master/examples/connect-catalog) shares one `.proto` file between a Rust service and a TypeScript client. With Rust and Bun installed, run these commands from the repository root.

```bash
cd examples/connect-catalog
bun install --frozen-lockfile --ignore-scripts
bun run server
```

In a second terminal in the same directory, run `bun run client` to call `CatalogService.PreviewItem`. To mount the service alongside your own routes, see [Add ConnectRPC to an app](https://orionrs.dev/guides/connectrpc).

## Connect Rust services

On `master`, [Echoes](https://orionrs.dev/async/echoes) uses binary Protobuf by default for internal requests and Pulse events. Published versions 5.8 and 5.9 default to JSON requests and BSON events. The [Orders and Payments example](https://github.com/orionjs/orionjs/tree/master/examples/echoes-monorepo) uses the local crates and shows typed clients, JSON compatibility and an event round trip.

## Serve a health check

For a standalone HTTP service, create a Rust project.

```bash
cargo new catalog
cd catalog
cargo add orionrs@5.8
cargo add tokio@1 --features macros,rt-multi-thread
```

Replace `src/main.rs` with a health check.

```rust
use orionrs::prelude::*;

#[tokio::main]
async fn main() -> Result<(), orionrs::StartError> {
    let routes = Router::new().route("/health", get(|| async { "ok" }));
    App::new().routes(routes).run().await
}
```

Run `cargo run`. In another terminal, `curl http://localhost:3000/health` should print `ok`.

For webhooks and existing JSON clients, follow the [HTTP catalog guide](https://orionrs.dev/http/json-catalog). See the [application lifecycle](https://orionrs.dev/overview/architecture) for startup and shutdown, or the [migration guide](https://orionrs.dev/guides/migrating-from-v4) to move an existing Orionjs service.
