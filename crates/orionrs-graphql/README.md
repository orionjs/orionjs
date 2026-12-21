# orionrs-graphql

Serve an `async-graphql` schema through Axum with the HTTP and error conventions of `@orion-js/graphql`. Add this crate separately to an Orionrs application.

```bash
cargo add orionrs-graphql@5.10
cargo add async-graphql@7.2 --no-default-features
```

Build the schema with `orionrs_graphql::schema` to install the Apollo extension. Extract a `GraphQLRequest` in the route, attach any authenticated viewer with `request.data(viewer)` and call `orionrs_graphql::execute(&schema, request).await`.

## Moving an existing client

- Send one operation per request. GET accepts queries only. Use a JSON content type for POST and follow the Apollo CSRF rules.
- Check the response's `errors` array even on HTTP 200. A field failure propagates to the nearest nullable field. Orion errors carry structured extensions and internal failures expose a correlation hash.
- Omitted variables and explicit `null` have distinct meanings. Use `Patch` to keep untouched fields out of an update and `trim` to normalize input.
- Use the `Date` and `BigInt` scalars, pagination types and AutoForm `params` query to match an existing schema. Integral floats serialize without a fractional part.
- For live updates, mount the WebSocket route and share a `PubSub` instance. Enable the `redis` feature to exchange messages with `graphql-redis-subscriptions` across processes.

[Run a query](https://orionrs.dev/graphql/overview) · [Inputs and pagination](https://orionrs.dev/graphql/inputs-and-pagination) · [Subscriptions](https://orionrs.dev/graphql/subscriptions)
