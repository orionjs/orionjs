# orionrs

The Rust host of [Orionjs](https://www.orionjs.com) v5. It receives the traffic, claims the jobs and consumes the events. The Orionjs app runs behind it as a worker. Routes, jobs and echoes you write in Rust run in Rust, and everything else still runs in Node, so you can move controllers over one at a time.

```rust
use orionrs::prelude::*;

#[tokio::main]
async fn main() -> Result<(), orionrs::StartError> {
    App::new()
        .routes(Router::new().route("/hello", get(|| async { "hello from rust" })))
        .node(Node::command("node .orion/build/index.js"))
        .run()
        .await
}
```

See the [Orion v5 guide](https://www.orionjs.com/guides/v5).
