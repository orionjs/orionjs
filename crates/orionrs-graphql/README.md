# orionrs-graphql

GraphQL for [orionrs](https://crates.io/crates/orionrs) on [async-graphql](https://crates.io/crates/async-graphql), answered like `@orion-js/graphql` (Apollo Server 4), so clients of a JS GraphQL API keep working when it moves to Rust:

- resolver errors with the message and `extensions` of Orionjs errors (`isOrionError`, `isValidationError`, `code`, `hash`, `info`), and internal errors reduced to their hash;
- Apollo's CSRF prevention, batching disabled, `GET` for queries only, and Apollo's status and error codes;
- a failed nullable field answered as `null` next to the others;
- the `Date` scalar and the `params` query that `AutoForm` reads.

```rust
async fn graphql(State(schema): State<AppSchema>, request: orionrs_graphql::GraphQLRequest) -> axum::response::Response {
    orionrs_graphql::execute(&schema, request).await
}
```

See the [Orion v5 guide](https://www.orionjs.com/guides/v5).
