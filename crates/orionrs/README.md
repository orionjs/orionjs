# orionrs

[Orionjs](https://www.orionjs.com) v5 in Rust: an axum server with the jobs, echoes, JWT, errors and logs of Orionjs. It answers clients like an Orionjs app and shares data and services with them: the same MongoDB records, Pulse events and echoes protocol.

```rust
use orionrs::prelude::*;

#[tokio::main]
async fn main() -> Result<(), orionrs::StartError> {
    App::new()
        .routes(Router::new().route("/hello", get(|| async { "hello from rust" })))
        .run()
        .await
}
```

See the [Orion v5 guide](https://www.orionjs.com/guides/v5).
