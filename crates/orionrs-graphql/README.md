# orionrs-graphql

GraphQL for [orionrs](https://crates.io/crates/orionrs) on [async-graphql](https://crates.io/crates/async-graphql), answered like `@orion-js/graphql` (Apollo Server 4), so clients of a JS GraphQL API keep working when it moves to Rust:

- resolver errors with the message and `extensions` of Orionjs errors (`isOrionError`, `isValidationError`, `code`, `hash`, `info`), and internal errors reduced to their hash;
- Apollo's CSRF prevention, batching disabled, `GET` for queries only, and Apollo's status and error codes;
- a failed field answered as `null`, or the closest nullable field above it, like graphql-js;
- an argument set to a variable the request doesn't send left out (undefined), not `null`;
- floats that are integers written without a fraction (`1`), like `JSON.stringify`;
- the `Date` and `BigInt` (`integer`) scalars, the `Paginated{Model}` results of paginated queries, and the `params` query that `AutoForm` reads.
- `trim` for `process_with`, which trims strings like `@orion-js/schema`, and `Patch`, which writes only the fields a request sent (a field sent as `null` stays `null`).
- subscriptions over WebSocket (`graphql-ws`) on `/subscriptions`, with a `PubSub` that uses Orionjs' channel names, in memory or (with the `redis` feature) compatible with `graphql-redis-subscriptions`.

```rust
async fn graphql(State(schema): State<AppSchema>, request: orionrs_graphql::GraphQLRequest) -> axum::response::Response {
    orionrs_graphql::execute(&schema, request).await
}
```

See the [Orion v5 guide](https://www.orionjs.com/guides/v5).
