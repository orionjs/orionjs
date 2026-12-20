# ConnectRPC catalog

Call a Rust service from TypeScript over binary Protobuf. Both sides use [the catalog contract](catalog/v1/catalog.proto). Copy this directory to start a standalone app. It uses the published Orionrs crate and needs Rust 1.89 or newer and Bun.

```sh
bun install --frozen-lockfile --ignore-scripts
bun run server
```

In a second terminal in this directory, run the client and tests.

```sh
bun run client
bun run check
bun test
```

The client prints `Notebook`. Try `bun run client '   '` to see `name required` and a nonzero exit code. To change the port, use `PORT=3100 bun run server` and set `CATALOG_URL=http://127.0.0.1:3100` in the client terminal.

## Edit the API

- Edit [catalog.proto](catalog/v1/catalog.proto) and restart `bun run server`. The script regenerates the TypeScript bindings and Cargo rebuilds the Rust bindings through [connectrpc-build](build.rs). Generated files stay in `client/gen` and Cargo's build directory.
- Implement methods on [Catalog](src/main.rs). Connect supplies an Axum router to `App::routes`. Keep one Connect router for all your services because it uses Axum's fallback.
- Call the generated methods in [the client](client/catalog.ts). Use `bun run generate` to refresh only the TypeScript bindings. `bun run check` also lints the schema and checks TypeScript.
- For a Rust-only build, install the [Buf CLI](https://buf.build/docs/cli/installation/) on your path and run `cargo build --locked`. The Bun scripts use the local CLI instead.

The service exposes `GET /health` and one public RPC. Inspect the same RPC with JSON using Connect's HTTP endpoint.

```sh
curl -i http://127.0.0.1:3000/catalog.v1.CatalogService/PreviewItem \
  -H 'Content-Type: application/json' -d '{"name":"  Notebook  "}'
```

See the [integration guide](https://orionrs.dev/guides/connectrpc) for authentication, browsers and compatibility checks.
