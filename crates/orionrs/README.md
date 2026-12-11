# orionrs

Run an Axum router on Tokio with Orion's request extractors, error responses, JWT verification and graceful shutdown. Add MongoDB, workers or messaging when your service needs them.

```bash
cargo new catalog
cd catalog
cargo add orionrs@5.7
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

Follow the [quickstart](https://orionrs.dev/overview/quickstart) to add a JSON endpoint. See the [application lifecycle](https://orionrs.dev/overview/architecture) for startup and shutdown, or the [migration guide](https://orionrs.dev/guides/migrating-from-v4) to move an existing Orionjs service.
