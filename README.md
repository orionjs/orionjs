# Orion

Orion helps you build app APIs, run background jobs and deliver events through MongoDB. The Rust crates and TypeScript packages share data formats so you can move one service at a time.

## Build your first service

For a new Orionrs v5 app, start with **Protobuf and ConnectRPC**. Define `CatalogService.PreviewItem` once in a `.proto` file and call the Rust service from a typed TypeScript client. The [standalone catalog example](examples/connect-catalog/) includes the Buf configuration and Bun scripts. It runs without a database.

| Stack | Start here | Next steps |
| --- | --- | --- |
| Orionrs v5 · Rust, Axum and Tokio | [Run the ConnectRPC service and client](https://orionrs.dev/overview/quickstart) | [Add ConnectRPC to an app](https://orionrs.dev/guides/connectrpc) · [MongoDB](https://orionrs.dev/data/mongodb) · [Jobs](https://orionrs.dev/async/jobs) |
| Orionjs v4 · TypeScript, Node and Bun | [Run the TypeScript API](https://orionrs.dev/v4/overview/quickstart) | [Schemas](https://orionrs.dev/v4/overview/essentials/schema/intro) · [GraphQL](https://orionrs.dev/v4/overview/controllers/resolvers) · [tRPC](https://orionrs.dev/v4/overview/controllers/trpc/intro) |

Use [HTTP routes](https://orionrs.dev/http/json-catalog) for webhooks and existing JSON clients. You can also serve [GraphQL](https://orionrs.dev/graphql/overview) in the same app.

The [Orionrs 5.10.0 source on GitHub](https://github.com/orionjs/orionjs/commit/39cdf6212a4fa9855752c7bc9939173101119a7a) uses binary Protobuf by default for Echoes calls and events. The published 5.9.0 crates use JSON requests and BSON events by default. See the [Echoes guide](https://orionrs.dev/async/echoes) to try 5.10 or keep the previous formats for Node services.

Already running Orionjs? The [migration guide](https://orionrs.dev/guides/migrating-from-v4) walks through comparing responses, reading existing records and rolling out workers alongside Node.

## Work on Orion

The quickstarts use published dependencies. To change the framework itself, clone this repository and run the commands below from its root.

### Rust crates

Use a current stable Rust toolchain. The [workspace](crates/) includes the `orionrs` application server and the separate `orionrs-graphql` crate.

```bash
cargo build --workspace --locked
cargo test --workspace --doc --locked
```

The [Echoes monorepo example](examples/echoes-monorepo/) calls Payments and Orders using Protobuf with generated `echo_api!` clients. Run the optional [order event](examples/echoes-monorepo/examples/order_event.rs) to follow a Protobuf message through Pulse.

For the full suite, use a disposable local MongoDB replica set at `localhost:3003`. Integration tests create and remove data. Keep development and production data separate.

```bash
cargo test --workspace --locked
cargo clippy --workspace --all-targets --locked -- -D warnings
```

### TypeScript packages

[Bun](https://bun.sh/) manages the [package workspaces](packages/). Build the packages before running the tests so local imports resolve to the compiled files.

```bash
bun install --ignore-scripts
bun run build
bun run test
```

Check each package's manifest for its version. To reproduce the v4 guides, use the `@4` dependencies specified on those pages.

### Documentation

The [documentation guide](docs/README.md) explains how to edit the two versions, preview a page and check links.
