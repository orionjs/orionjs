---
"@orion-js/components": major
"@orion-js/core": major
"@orion-js/crypto": major
"@orion-js/dogs": major
"@orion-js/echoes-orion": major
"@orion-js/echoes": major
"@orion-js/env": major
"@orion-js/file-manager": major
"@orion-js/graphql": major
"@orion-js/helpers": major
"@orion-js/http": major
"@orion-js/logger": major
"@orion-js/migrations": major
"@orion-js/models": major
"@orion-js/mongodb": major
"@orion-js/native": major
"@orion-js/paginated-mongodb": major
"@orion-js/pulse": major
"@orion-js/resolvers": major
"@orion-js/schema": major
"@orion-js/services": major
"@orion-js/telemetry": major
"@orion-js/trpc": major
"@orion-js/typed-model": major
"@orion-js/vectors": major
---

Orion v5: the Rust host.

- A Rust binary (`orionrs`) can run the app: it owns the port, the job scheduler and the Pulse consumers, and runs the Orionjs app as a worker behind a unix socket (`ORION_HOST=rust`). Routes, jobs and echoes defined in Rust run in Rust; the rest are handled by the app. See the v5 guide.
- `@orion-js/http`: listens on `ORION_HOST_SOCKET` instead of the port when set, and serves the host actions on it.
- `@orion-js/dogs`: when the host runs the jobs, `startWorkers` registers the jobs for the host instead of polling, and runs the jobs the host sends.
- `@orion-js/echoes` (breaking): Kafka was removed; Pulse (`events.pulse`) is the only event transport. `client`, `producer`, `consumer`, `events.consumeFrom`, `events.publishTo`, `onMessage` and publish's `acks` / `timeout` were removed. Request echoes are unchanged. When the host runs the echoes, the app publishes but doesn't consume, and runs the events the host delivers.
- `@orion-js/helpers`: `isRustHost`, `registerHostService` and `getHostRegistry`.
