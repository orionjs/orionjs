# orionrs-echoes

Call a service over HTTP or publish an event through Pulse. Rust and TypeScript services can share the same method names, payloads and responses with `@orion-js/echoes`.

For a request, define an `EchoRequest` with a response type and register its handler on `Echoes`. The caller uses `Requester`. Configure the same `ECHOES_PASSWORD` on both services and set a timeout appropriate for the operation.

In a Rust workspace, use [`echo_api!`](https://docs.rs/orionrs-echoes/latest/orionrs_echoes/macro.echo_api.html) in a service's API crate to generate a typed client and share contracts. The [Orders and Payments example](https://github.com/orionjs/orionjs/tree/master/examples/echoes-monorepo) shows how to switch each caller from JSON to binary Protobuf after deploying dual handlers.

Set per-operation defaults with `#[echo(retries = 3, timeout_ms = 5000)]`. Use [`echo_clients!`](https://docs.rs/orionrs-echoes/latest/orionrs_echoes/macro.echo_clients.html) to group clients by service and area. A custom `EchoDispatcher` can route calls and record telemetry for the entire group. On each server, `Echoes::strict_requests::<MainClient>()` checks the group's handlers at startup.

For an event, agree on the topic and serialized field names. Give each independent consumer a stable Pulse group and make its handler safe to retry.

[Request and event examples](https://orionrs.dev/async/echoes) · [Pulse consumer groups](https://orionrs.dev/async/pulse)
