# orionrs-echoes

Call a service over HTTP or publish an event through Pulse. Rust and TypeScript services can share the same method names, payloads and responses with `@orion-js/echoes`.

For a request, define an `EchoRequest` with a response type and register its handler on `Echoes`. The caller uses `Requester`. Configure the same `ECHOES_PASSWORD` on both services and set a timeout appropriate for the operation.

For an event, agree on the topic and serialized field names. Give each independent consumer a stable Pulse group and make its handler safe to retry.

[Request and event examples](https://orionrs.dev/async/echoes) · [Pulse consumer groups](https://orionrs.dev/async/pulse)
