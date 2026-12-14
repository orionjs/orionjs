# Orion

Orion helps you build HTTP and GraphQL services, run background jobs and deliver events through MongoDB. The Rust crates and TypeScript packages share data formats so you can move one service at a time.

## Build your first service

Both quickstarts implement `POST /items/preview`. Send a name with spaces around it to see how the service cleans input. Send a blank name to see the field error a form can display. Neither example needs a database.

| Stack | Start here | Next steps |
| --- | --- | --- |
| Orionrs v5 · Rust, Axum and Tokio | [Run the Rust service](https://orionrs.dev/overview/quickstart) | [GraphQL](https://orionrs.dev/graphql/overview) · [MongoDB](https://orionrs.dev/data/mongodb) · [Jobs](https://orionrs.dev/async/jobs) |
| Orionjs v4 · TypeScript, Node and Bun | [Run the TypeScript API](https://orionrs.dev/v4/overview/quickstart) | [Schemas](https://orionrs.dev/v4/overview/essentials/schema/intro) · [GraphQL](https://orionrs.dev/v4/overview/controllers/resolvers) · [tRPC](https://orionrs.dev/v4/overview/controllers/trpc/intro) |

Already running Orionjs? The [migration guide](https://orionrs.dev/guides/migrating-from-v4) walks through comparing responses, reading existing records and rolling out workers alongside Node.

## Work on Orion

The quickstarts use published dependencies. To change the framework itself, clone this repository and run the commands below from its root.

### Rust crates

Use a current stable Rust toolchain. The [workspace](crates/) includes the `orionrs` application server and the separate `orionrs-graphql` crate.

```bash
cargo build --workspace --locked
cargo test --workspace --doc --locked
```

The [Echoes monorepo example](examples/echoes-monorepo/) runs two independent Rust services. It shows how to share public types and generate typed clients with `echo_api!`.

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
