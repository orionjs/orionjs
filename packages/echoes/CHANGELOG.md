# @orion-js/echoes

## 5.0.2

### Patch Changes

- 05dbacc: Remove the worker mode of the Orion v5 Rust host (`ORION_HOST=rust`): orionrs no longer runs an Orionjs app as its worker. Removes `isRustHost`, `registerHostService` and `getHostRegistry` from helpers, the host socket and `/__orion/host` endpoint from http (`getHostSocketPath`), and the `jobs` and `echoes` host services. Apps always listen on their port, poll their jobs and consume their Pulse events, like in v4.
- Updated dependencies [05dbacc]
  - @orion-js/helpers@5.0.1

## 5.0.1

### Patch Changes

- bd145d7: `request()` no longer calls an error the service answered a network error: it throws `Echoes request error calling <service>/<method>: <message>`. Calls that get no answer (connection errors, non-200 statuses) still throw `Echoes request network error calling ...`.

## 5.0.0

### Major Changes

- 1f88329: Orion v5: the Rust host.

  - A Rust binary (`orionrs`) can run the app: it owns the port, the job scheduler and the Pulse consumers, and runs the Orionjs app as a worker behind a unix socket (`ORION_HOST=rust`). Routes, jobs and echoes defined in Rust run in Rust; the rest are handled by the app. See the v5 guide.
  - `@orion-js/http`: listens on `ORION_HOST_SOCKET` instead of the port when set, and serves the host actions on it.
  - `@orion-js/dogs`: when the host runs the jobs, `startWorkers` registers the jobs for the host instead of polling, and runs the jobs the host sends.
  - `@orion-js/echoes` (breaking): Kafka was removed; Pulse (`events.pulse`) is the only event transport. `client`, `producer`, `consumer`, `events.consumeFrom`, `events.publishTo`, `onMessage` and publish's `acks` / `timeout` were removed. Request echoes are unchanged. When the host runs the echoes, the app publishes but doesn't consume, and runs the events the host delivers.
  - `@orion-js/helpers`: `isRustHost`, `registerHostService` and `getHostRegistry`.

### Patch Changes

- Updated dependencies [1f88329]
  - @orion-js/helpers@5.0.0
  - @orion-js/pulse@5.0.0

## 4.6.0

### Minor Changes

- Align this package with the coordinated OrionJS 4.6 release, which adds Rust libraries: each folder in ./rust becomes an injectable async service (new @orion-js/native package, `orion rust new|build`, and Rust support in `orion dev` and `orion build`).

## 4.5.7

### Patch Changes

- Add durable per-topic batch receivers to Pulse and Echoes. Pulse materializes ordered event arrays
  as one transactionally cursor-safe delivery, executes each array as one worker invocation, and
  retries, heartbeats, fences, and acknowledges the complete batch. Echoes adds `createEchoBatchEvent`
  and `@EchoBatchEvent` for Pulse-only bulk handlers, while updated normal handlers remain compatible
  with multi-event deliveries during hot rollouts. Remove the obsolete public history query API while
  retaining bounded attempt outcomes on each delivery.
- Updated dependencies
  - @orion-js/pulse@4.5.16

## 4.5.6

### Patch Changes

- e92cdc9: Remove the execution-version and ordering selectors. Pulse now uses one delivery-resident execution model for every listener, with atomic claims, retries, outcomes, and bounded attempt history stored on each delivery. Echoes removes the corresponding event and subscription options.
- Updated dependencies [e92cdc9]
  - @orion-js/pulse@4.5.14

## 4.5.5

### Patch Changes

- 7e1711b: Add opt-in embedded execution for unordered Pulse subscriptions. Version 2 keeps queue state,
  leases, retries, and completed attempts atomically on delivery documents, while bridge-capable
  workers continue draining version 1 and version 2 deliveries during rolling deployments. Echoes can
  select the execution version per listener.
- Updated dependencies [7e1711b]
  - @orion-js/pulse@4.5.11

## 4.5.4

### Patch Changes

- dcfb3be: Allow Pulse ordering to be configured per Echoes event listener with `ordered`, overriding the global subscription default for that topic. Pulse subscriptions now default to unordered delivery and support integer `configVersion` values so higher-version persisted settings win safely across deployments. Runtime recovery is also scheduled independently from backlog processing and uses partial-indexed repair markers instead of repeatedly scanning healthy deliveries. The discovery leader periodically removes successful deliveries after their persisted sequenced or legacy cursor has passed them and retention has been applied.
- Updated dependencies [dcfb3be]
  - @orion-js/pulse@4.5.9

## 4.5.3

### Patch Changes

- Bound Pulse to one MongoDB application connection per server by default, expire idle pool connections, and expose the idle timeout through Echoes.
- Updated dependencies
  - @orion-js/pulse@4.5.4

## 4.5.2

### Patch Changes

- 2b9f41a: Allow Echoes Pulse transports to configure the discovery-leader lease timeout independently from
  handler locks.
- Updated dependencies [2b9f41a]
  - @orion-js/pulse@4.5.1

## 4.5.1

### Patch Changes

- Prevent Kafka publish and HTTP request serialization from mutating caller-owned payloads while continuing to omit functions from the wire format.

## 4.5.0

### Minor Changes

- Make Echoes framework-independent while preserving Orion schema validation, dependency injection,
  HTTP routes, logger context, and error compatibility through the new `@orion-js/echoes-orion`
  adapter. Kafka and Pulse are now lazy optional transports.

## 4.4.1

### Patch Changes

- b10fdca: Add incremental Kafka-to-Pulse event migration with dual transport listeners and single transport publishing.
- Updated dependencies [b10fdca]
  - @orion-js/pulse@4.4.2

## 4.4.0

### Minor Changes

- Update all packages to TypeScript 7 and align the release at version 4.4.0.

### Patch Changes

- Updated dependencies
  - @orion-js/env@4.4.0
  - @orion-js/helpers@4.4.0
  - @orion-js/http@4.4.0
  - @orion-js/logger@4.4.0
  - @orion-js/schema@4.4.0
  - @orion-js/services@4.4.0

## 4.3.2

### Patch Changes

- Updated dependencies
  - @orion-js/logger@4.3.1
  - @orion-js/env@4.3.1
  - @orion-js/helpers@4.3.1
  - @orion-js/http@4.3.2
  - @orion-js/schema@4.3.1
  - @orion-js/services@4.3.1

## 4.3.1

### Patch Changes

- Updated dependencies
  - @orion-js/http@4.3.1

## 4.2.4

### Patch Changes

- Updated dependencies
  - @orion-js/env@4.2.2
  - @orion-js/http@4.2.4

## 4.2.3

### Patch Changes

- Updated dependencies
  - @orion-js/http@4.2.3

## 4.2.2

### Patch Changes

- Updated dependencies
  - @orion-js/http@4.2.2
  - @orion-js/env@4.2.1

## 4.2.1

### Patch Changes

- Updated dependencies
  - @orion-js/schema@4.2.1
  - @orion-js/http@4.2.1

## 4.2.0

### Minor Changes

- a551d92: version 4.2

### Patch Changes

- Updated dependencies [a551d92]
  - @orion-js/env@4.2.0
  - @orion-js/helpers@4.2.0
  - @orion-js/http@4.2.0
  - @orion-js/logger@4.2.0
  - @orion-js/schema@4.2.0
  - @orion-js/services@4.2.0

## 4.1.9

### Patch Changes

- Updated dependencies
  - @orion-js/env@4.1.5
  - @orion-js/http@4.1.8

## 4.1.8

### Patch Changes

- 2ed96d2: better logger instructions

## 4.1.7

### Patch Changes

- @orion-js/http@4.1.7

## 4.1.6

### Patch Changes

- @orion-js/http@4.1.6

## 4.1.5

### Patch Changes

- @orion-js/http@4.1.5

## 4.1.4

### Patch Changes

- Updated dependencies [9572f15]
  - @orion-js/logger@4.1.4
  - @orion-js/env@4.1.4
  - @orion-js/helpers@4.1.4
  - @orion-js/http@4.1.4
  - @orion-js/schema@4.1.4
  - @orion-js/services@4.1.4

## 4.1.3

### Patch Changes

- Updated dependencies [1e33ec4]
  - @orion-js/logger@4.1.3
  - @orion-js/env@4.1.3
  - @orion-js/helpers@4.1.3
  - @orion-js/http@4.1.3
  - @orion-js/schema@4.1.3
  - @orion-js/services@4.1.3

## 4.1.2

### Patch Changes

- Updated dependencies [c791369]
  - @orion-js/logger@4.1.2
  - @orion-js/env@4.1.2
  - @orion-js/helpers@4.1.2
  - @orion-js/http@4.1.2
  - @orion-js/schema@4.1.2
  - @orion-js/services@4.1.2

## 4.1.1

### Patch Changes

- Updated dependencies
  - @orion-js/logger@4.1.1
  - @orion-js/env@4.1.1
  - @orion-js/helpers@4.1.1
  - @orion-js/http@4.1.1
  - @orion-js/schema@4.1.1
  - @orion-js/services@4.1.1

## 4.0.20

### Patch Changes

- 0aade07: wraps executions in a async context
- Updated dependencies [0aade07]
  - @orion-js/logger@4.0.6
  - @orion-js/http@4.0.19
  - @orion-js/env@4.0.5
  - @orion-js/helpers@4.0.3
  - @orion-js/schema@4.0.14
  - @orion-js/services@4.0.4

## 4.0.19

### Patch Changes

- 6553a11: cambia console log por logger

## 4.0.18

### Patch Changes

- Updated dependencies
  - @orion-js/logger@4.0.5
  - @orion-js/env@4.0.4
  - @orion-js/helpers@4.0.2
  - @orion-js/http@4.0.18
  - @orion-js/schema@4.0.13
  - @orion-js/services@4.0.3

## 4.0.17

### Patch Changes

- Updated dependencies [f5fa611]
  - @orion-js/http@4.0.17

## 4.0.16

### Patch Changes

- Updated dependencies
  - @orion-js/schema@4.0.12
  - @orion-js/http@4.0.16

## 4.0.15

### Patch Changes

- Updated dependencies [0b1180f]
  - @orion-js/schema@4.0.11
  - @orion-js/http@4.0.15

## 4.0.14

### Patch Changes

- Updated dependencies
  - @orion-js/schema@4.0.10
  - @orion-js/http@4.0.14

## 4.0.13

### Patch Changes

- Updated dependencies
  - @orion-js/env@4.0.3
  - @orion-js/http@4.0.13

## 4.0.12

### Patch Changes

- Updated dependencies
  - @orion-js/schema@4.0.9
  - @orion-js/http@4.0.12

## 4.0.11

### Patch Changes

- Updated dependencies
  - @orion-js/schema@4.0.8
  - @orion-js/http@4.0.11

## 4.0.10

### Patch Changes

- Updated dependencies
  - @orion-js/schema@4.0.7
  - @orion-js/http@4.0.10

## 4.0.9

### Patch Changes

- Updated dependencies
  - @orion-js/schema@4.0.6
  - @orion-js/http@4.0.9

## 4.0.8

### Patch Changes

- Updated dependencies
  - @orion-js/http@4.0.8
  - @orion-js/schema@4.0.5

## 4.0.7

### Patch Changes

- pass resolvers in schema
- Updated dependencies
  - @orion-js/env@4.0.2
  - @orion-js/helpers@4.0.1
  - @orion-js/http@4.0.7
  - @orion-js/schema@4.0.4
  - @orion-js/services@4.0.2

## 4.0.6

### Patch Changes

- Updated dependencies
  - @orion-js/services@4.0.1
  - @orion-js/http@4.0.6

## 4.0.5

### Patch Changes

- Updated dependencies
  - @orion-js/schema@4.0.3
  - @orion-js/http@4.0.5

## 4.0.4

### Patch Changes

- Updated dependencies
  - @orion-js/schema@4.0.2
  - @orion-js/http@4.0.4

## 4.0.3

### Patch Changes

- Updated dependencies
  - @orion-js/schema@4.0.1
  - @orion-js/http@4.0.3

## 4.0.2

### Patch Changes

- Updated dependencies
  - @orion-js/http@4.0.2

## 4.0.1

### Patch Changes

- Updated dependencies
  - @orion-js/env@4.0.1
  - @orion-js/http@4.0.1

## 4.0.0

### Major Changes

- 6df4331: update exports in http
- 6df4331: Orion v4 passing all tests
- 6df4331: Update to pnpm
- 6df4331: Initial release of version 4. Modernize bundilng of libraries
- 6df4331: republish
- 6df4331: Update pnpm
- V4
- 6df4331: Update orionjs core
- 6df4331: update all to v8
- 6df4331: migrate to rambdax

### Patch Changes

- Updated dependencies [6df4331]
- Updated dependencies [6df4331]
- Updated dependencies [6df4331]
- Updated dependencies [6df4331]
- Updated dependencies [6df4331]
- Updated dependencies [6df4331]
- Updated dependencies
- Updated dependencies [6df4331]
- Updated dependencies [6df4331]
- Updated dependencies [6df4331]
- Updated dependencies [6df4331]
  - @orion-js/services@4.0.0
  - @orion-js/helpers@4.0.0
  - @orion-js/schema@4.0.0
  - @orion-js/http@4.0.0
  - @orion-js/env@4.0.0

## 4.0.0-next.8

### Major Changes

- update all to v8

### Patch Changes

- Updated dependencies
  - @orion-js/services@4.0.0-next.8
  - @orion-js/helpers@4.0.0-next.8
  - @orion-js/schema@4.0.0-next.7
  - @orion-js/http@4.0.0-next.8
  - @orion-js/env@4.0.0-next.7

## 4.0.0-next.7

### Patch Changes

- Updated dependencies
  - @orion-js/helpers@4.0.0-next.7
  - @orion-js/http@4.0.0-next.7
  - @orion-js/services@4.0.0-next.7

## 4.0.0-next.6

### Major Changes

- migrate to rambdax

### Patch Changes

- Updated dependencies
  - @orion-js/services@4.0.0-next.6
  - @orion-js/helpers@4.0.0-next.6
  - @orion-js/schema@4.0.0-next.6
  - @orion-js/http@4.0.0-next.6
  - @orion-js/env@4.0.0-next.6

## 4.0.0-next.5

### Major Changes

- update exports in http

### Patch Changes

- Updated dependencies
  - @orion-js/services@4.0.0-next.5
  - @orion-js/helpers@4.0.0-next.5
  - @orion-js/schema@4.0.0-next.5
  - @orion-js/http@4.0.0-next.5
  - @orion-js/env@4.0.0-next.5

## 4.0.0-next.4

### Major Changes

- Orion v4 passing all tests

### Patch Changes

- Updated dependencies
  - @orion-js/services@4.0.0-next.4
  - @orion-js/helpers@4.0.0-next.4
  - @orion-js/schema@4.0.0-next.4
  - @orion-js/http@4.0.0-next.4
  - @orion-js/env@4.0.0-next.4

## 4.0.0-next.3

### Major Changes

- republish

### Patch Changes

- Updated dependencies
  - @orion-js/services@4.0.0-next.3
  - @orion-js/helpers@4.0.0-next.3
  - @orion-js/schema@4.0.0-next.3
  - @orion-js/http@4.0.0-next.3
  - @orion-js/env@4.0.0-next.3

## 4.0.0-next.2

### Major Changes

- Update to pnpm
- Update pnpm

### Patch Changes

- Updated dependencies
- Updated dependencies
  - @orion-js/services@4.0.0-next.2
  - @orion-js/helpers@4.0.0-next.2
  - @orion-js/schema@4.0.0-next.2
  - @orion-js/http@4.0.0-next.2
  - @orion-js/env@4.0.0-next.2

## 4.0.0-next.1

### Major Changes

- Update orionjs core

### Patch Changes

- Updated dependencies
  - @orion-js/services@4.0.0-next.1
  - @orion-js/helpers@4.0.0-next.1
  - @orion-js/schema@4.0.0-next.1
  - @orion-js/http@4.0.0-next.1
  - @orion-js/env@4.0.0-next.1

## 4.0.0-next.0

### Major Changes

- Initial release of version 4. Modernize bundilng of libraries

### Patch Changes

- Updated dependencies
  - @orion-js/services@4.0.0-next.0
  - @orion-js/helpers@4.0.0-next.0
  - @orion-js/schema@4.0.0-next.0
  - @orion-js/http@4.0.0-next.0
  - @orion-js/env@4.0.0-next.0
