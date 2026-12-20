# orionrs-echoes

For new Rust services, use binary Protobuf for HTTP requests and Pulse events. Derive `prost::Message` on the shared types and keep field numbers stable.

- **Requests.** Define an `EchoRequest`, register `Echoes::protobuf_request` and call `Requester::send_protobuf`. Set the same `ECHOES_PASSWORD` on both services and choose a timeout for the operation.
- **Events.** Define an `EchoEvent`, register `Echoes::protobuf_event` and call `Publisher::publish_protobuf`. Give each independent consumer a stable Pulse group and make its handler safe to retry.

For generated clients, mark methods `dual` in [`echo_api!`](https://docs.rs/orionrs-echoes/latest/orionrs_echoes/macro.echo_api.html) and call `.with_protobuf()` on the client. The [Orders and Payments example](https://github.com/orionjs/orionjs/tree/master/examples/echoes-monorepo) selects Protobuf for both calls and accepts JSON on both servers.

Existing `send` calls and generated clients without `.with_protobuf()` use JSON. `publish` uses BSON. Keep those formats for `@orion-js/echoes`. To migrate Rust services, [deploy dual handlers](https://orionrs.dev/async/echoes#support-existing-callers-and-workers) before switching senders.

[Request and event examples](https://orionrs.dev/async/echoes) · [Pulse consumer groups](https://orionrs.dev/async/pulse)
