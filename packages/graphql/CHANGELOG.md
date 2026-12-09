# @orion-js/graphql

## 5.0.1

### Patch Changes

- Updated dependencies [05dbacc]
  - @orion-js/helpers@5.0.1
  - @orion-js/http@5.0.1
  - @orion-js/models@5.0.1
  - @orion-js/resolvers@5.0.1
  - @orion-js/services@5.0.1
  - @orion-js/typed-model@5.0.1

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
  - @orion-js/env@5.0.0
  - @orion-js/helpers@5.0.0
  - @orion-js/http@5.0.0
  - @orion-js/logger@5.0.0
  - @orion-js/models@5.0.0
  - @orion-js/resolvers@5.0.0
  - @orion-js/schema@5.0.0
  - @orion-js/services@5.0.0
  - @orion-js/typed-model@5.0.0

## 4.6.0

### Minor Changes

- Align this package with the coordinated OrionJS 4.6 release, which adds Rust libraries: each folder in ./rust becomes an injectable async service (new @orion-js/native package, `orion rust new|build`, and Rust support in `orion dev` and `orion build`).

## 4.5.1

### Patch Changes

- Updated dependencies [2b638c9]
  - @orion-js/env@4.5.1
  - @orion-js/http@4.5.1

## 4.5.0

### Minor Changes

- Align this package with the coordinated OrionJS 4.5 release.

## 4.4.0

### Minor Changes

- Update all packages to TypeScript 7 and align the release at version 4.4.0.

### Patch Changes

- Updated dependencies
  - @orion-js/env@4.4.0
  - @orion-js/helpers@4.4.0
  - @orion-js/http@4.4.0
  - @orion-js/logger@4.4.0
  - @orion-js/models@4.4.0
  - @orion-js/resolvers@4.4.0
  - @orion-js/schema@4.4.0
  - @orion-js/services@4.4.0
  - @orion-js/typed-model@4.4.0

## 4.3.2

### Patch Changes

- Updated dependencies
  - @orion-js/logger@4.3.1
  - @orion-js/env@4.3.1
  - @orion-js/helpers@4.3.1
  - @orion-js/http@4.3.2
  - @orion-js/models@4.3.1
  - @orion-js/resolvers@4.3.1
  - @orion-js/schema@4.3.1
  - @orion-js/services@4.3.1
  - @orion-js/typed-model@4.3.1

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

- Performance and stability improvements across GraphQL, HTTP routing, Dogs workers, and MongoDB data loading/connection handling.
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
  - @orion-js/models@4.2.1
  - @orion-js/resolvers@4.2.1
  - @orion-js/typed-model@4.2.1

## 4.2.0

### Minor Changes

- a551d92: version 4.2

### Patch Changes

- Updated dependencies [a551d92]
  - @orion-js/env@4.2.0
  - @orion-js/helpers@4.2.0
  - @orion-js/http@4.2.0
  - @orion-js/logger@4.2.0
  - @orion-js/models@4.2.0
  - @orion-js/resolvers@4.2.0
  - @orion-js/schema@4.2.0
  - @orion-js/services@4.2.0
  - @orion-js/typed-model@4.2.0

## 4.1.8

### Patch Changes

- Updated dependencies
  - @orion-js/env@4.1.5
  - @orion-js/http@4.1.8

## 4.1.7

### Patch Changes

- 6892956: fix resolver async context
- Updated dependencies [6892956]
  - @orion-js/resolvers@4.1.7
  - @orion-js/http@4.1.7
  - @orion-js/models@4.1.7
  - @orion-js/typed-model@4.1.7

## 4.1.6

### Patch Changes

- 9645567: set resolver name into async context
- Updated dependencies [9645567]
  - @orion-js/resolvers@4.1.6
  - @orion-js/http@4.1.6
  - @orion-js/models@4.1.6
  - @orion-js/typed-model@4.1.6

## 4.1.5

### Patch Changes

- Updated dependencies [86e263f]
  - @orion-js/resolvers@4.1.5
  - @orion-js/http@4.1.5
  - @orion-js/models@4.1.5
  - @orion-js/typed-model@4.1.5

## 4.1.4

### Patch Changes

- Updated dependencies [9572f15]
  - @orion-js/logger@4.1.4
  - @orion-js/env@4.1.4
  - @orion-js/helpers@4.1.4
  - @orion-js/http@4.1.4
  - @orion-js/models@4.1.4
  - @orion-js/resolvers@4.1.4
  - @orion-js/schema@4.1.4
  - @orion-js/services@4.1.4
  - @orion-js/typed-model@4.1.4

## 4.1.3

### Patch Changes

- Updated dependencies [1e33ec4]
  - @orion-js/logger@4.1.3
  - @orion-js/env@4.1.3
  - @orion-js/helpers@4.1.3
  - @orion-js/http@4.1.3
  - @orion-js/models@4.1.3
  - @orion-js/resolvers@4.1.3
  - @orion-js/schema@4.1.3
  - @orion-js/services@4.1.3
  - @orion-js/typed-model@4.1.3

## 4.1.2

### Patch Changes

- Updated dependencies [c791369]
  - @orion-js/logger@4.1.2
  - @orion-js/env@4.1.2
  - @orion-js/helpers@4.1.2
  - @orion-js/http@4.1.2
  - @orion-js/models@4.1.2
  - @orion-js/resolvers@4.1.2
  - @orion-js/schema@4.1.2
  - @orion-js/services@4.1.2
  - @orion-js/typed-model@4.1.2

## 4.1.1

### Patch Changes

- Updated dependencies
  - @orion-js/logger@4.1.1
  - @orion-js/env@4.1.1
  - @orion-js/helpers@4.1.1
  - @orion-js/http@4.1.1
  - @orion-js/models@4.1.1
  - @orion-js/resolvers@4.1.1
  - @orion-js/schema@4.1.1
  - @orion-js/services@4.1.1
  - @orion-js/typed-model@4.1.1

## 4.0.31

### Patch Changes

- 0aade07: wraps executions in a async context
- Updated dependencies [0aade07]
  - @orion-js/resolvers@4.0.14
  - @orion-js/logger@4.0.6
  - @orion-js/http@4.0.19
  - @orion-js/models@4.0.16
  - @orion-js/typed-model@4.0.19
  - @orion-js/env@4.0.5
  - @orion-js/helpers@4.0.3
  - @orion-js/schema@4.0.14
  - @orion-js/services@4.0.4

## 4.0.30

### Patch Changes

- Updated dependencies
  - @orion-js/logger@4.0.5
  - @orion-js/env@4.0.4
  - @orion-js/helpers@4.0.2
  - @orion-js/http@4.0.18
  - @orion-js/models@4.0.15
  - @orion-js/resolvers@4.0.13
  - @orion-js/schema@4.0.13
  - @orion-js/services@4.0.3
  - @orion-js/typed-model@4.0.18

## 4.0.29

### Patch Changes

- Updated dependencies [f5fa611]
  - @orion-js/http@4.0.17

## 4.0.28

### Patch Changes

- allow passing http options to graphql start

## 4.0.27

### Patch Changes

- Updated dependencies
  - @orion-js/schema@4.0.12
  - @orion-js/http@4.0.16
  - @orion-js/models@4.0.14
  - @orion-js/resolvers@4.0.12
  - @orion-js/typed-model@4.0.17

## 4.0.26

### Patch Changes

- Updated dependencies [0b1180f]
  - @orion-js/schema@4.0.11
  - @orion-js/http@4.0.15
  - @orion-js/models@4.0.13
  - @orion-js/resolvers@4.0.11
  - @orion-js/typed-model@4.0.16

## 4.0.25

### Patch Changes

- Updated dependencies
  - @orion-js/schema@4.0.10
  - @orion-js/http@4.0.14
  - @orion-js/models@4.0.12
  - @orion-js/resolvers@4.0.10
  - @orion-js/typed-model@4.0.15

## 4.0.24

### Patch Changes

- allow to set graphql endpoint path

## 4.0.23

### Patch Changes

- Updated dependencies
  - @orion-js/env@4.0.3
  - @orion-js/http@4.0.13

## 4.0.22

### Patch Changes

- Updated dependencies
  - @orion-js/typed-model@4.0.14

## 4.0.21

### Patch Changes

- Updated dependencies
  - @orion-js/schema@4.0.9
  - @orion-js/http@4.0.12
  - @orion-js/models@4.0.11
  - @orion-js/resolvers@4.0.9
  - @orion-js/typed-model@4.0.13

## 4.0.20

### Patch Changes

- Updated dependencies
  - @orion-js/schema@4.0.8
  - @orion-js/http@4.0.11
  - @orion-js/models@4.0.10
  - @orion-js/resolvers@4.0.8
  - @orion-js/typed-model@4.0.12

## 4.0.19

### Patch Changes

- Updated dependencies
  - @orion-js/schema@4.0.7
  - @orion-js/http@4.0.10
  - @orion-js/models@4.0.9
  - @orion-js/resolvers@4.0.7
  - @orion-js/typed-model@4.0.11

## 4.0.18

### Patch Changes

- adds toSerializedType functionlity to custom field types
- Updated dependencies
  - @orion-js/schema@4.0.6
  - @orion-js/http@4.0.9
  - @orion-js/models@4.0.8
  - @orion-js/resolvers@4.0.6
  - @orion-js/typed-model@4.0.10

## 4.0.17

### Patch Changes

- Updated dependencies
  - @orion-js/http@4.0.8
  - @orion-js/schema@4.0.5
  - @orion-js/models@4.0.7
  - @orion-js/resolvers@4.0.5
  - @orion-js/typed-model@4.0.9

## 4.0.16

### Patch Changes

- Updated dependencies
  - @orion-js/models@4.0.6
  - @orion-js/typed-model@4.0.8

## 4.0.15

### Patch Changes

- pass resolvers in schema
- Updated dependencies
  - @orion-js/env@4.0.2
  - @orion-js/helpers@4.0.1
  - @orion-js/http@4.0.7
  - @orion-js/models@4.0.5
  - @orion-js/resolvers@4.0.4
  - @orion-js/schema@4.0.4
  - @orion-js/services@4.0.2
  - @orion-js/typed-model@4.0.7

## 4.0.14

### Patch Changes

- correctly sest model resolvers args

## 4.0.13

### Patch Changes

- Updated dependencies
  - @orion-js/services@4.0.1
  - @orion-js/http@4.0.6
  - @orion-js/typed-model@4.0.6

## 4.0.12

### Patch Changes

- Updated dependencies
  - @orion-js/typed-model@4.0.5

## 4.0.11

### Patch Changes

- fix graphql schema to input

## 4.0.10

### Patch Changes

- better handling of models in building the schema
- Updated dependencies [d812284]
  - @orion-js/models@4.0.4
  - @orion-js/typed-model@4.0.4

## 4.0.9

### Patch Changes

- Updated dependencies
  - @orion-js/schema@4.0.3
  - @orion-js/http@4.0.5
  - @orion-js/models@4.0.3
  - @orion-js/resolvers@4.0.3
  - @orion-js/typed-model@4.0.3

## 4.0.8

### Patch Changes

- Updated dependencies
  - @orion-js/schema@4.0.2
  - @orion-js/http@4.0.4
  - @orion-js/models@4.0.2
  - @orion-js/resolvers@4.0.2
  - @orion-js/typed-model@4.0.2

## 4.0.7

### Patch Changes

- Updated dependencies
  - @orion-js/schema@4.0.1
  - @orion-js/http@4.0.3
  - @orion-js/models@4.0.1
  - @orion-js/resolvers@4.0.1
  - @orion-js/typed-model@4.0.1

## 4.0.6

### Patch Changes

- export create subscription

## 4.0.5

### Patch Changes

- refactor middleware decorators to remove specific type dependencies

## 4.0.4

### Patch Changes

- update import for SchemaFieldType to SchemaInAnyOrionForm in middlewares.ts

## 4.0.3

### Patch Changes

- Updated dependencies
  - @orion-js/http@4.0.2

## 4.0.2

### Patch Changes

- 34e455b: remove iso date dependency

## 4.0.1

### Patch Changes

- Updated dependencies
  - @orion-js/env@4.0.1
  - @orion-js/http@4.0.1

## 4.0.0

### Major Changes

- 6df4331: new graphql scalar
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
  - @orion-js/typed-model@4.0.0
  - @orion-js/resolvers@4.0.0
  - @orion-js/services@4.0.0
  - @orion-js/helpers@4.0.0
  - @orion-js/models@4.0.0
  - @orion-js/schema@4.0.0
  - @orion-js/http@4.0.0
  - @orion-js/env@4.0.0

## 4.0.0-next.9

### Major Changes

- update all to v8

### Patch Changes

- Updated dependencies
  - @orion-js/typed-model@4.0.0-next.8
  - @orion-js/resolvers@4.0.0-next.8
  - @orion-js/services@4.0.0-next.8
  - @orion-js/helpers@4.0.0-next.8
  - @orion-js/models@4.0.0-next.8
  - @orion-js/schema@4.0.0-next.7
  - @orion-js/http@4.0.0-next.8
  - @orion-js/env@4.0.0-next.7

## 4.0.0-next.8

### Patch Changes

- Updated dependencies
  - @orion-js/helpers@4.0.0-next.7
  - @orion-js/http@4.0.0-next.7
  - @orion-js/models@4.0.0-next.7
  - @orion-js/resolvers@4.0.0-next.7
  - @orion-js/services@4.0.0-next.7
  - @orion-js/typed-model@4.0.0-next.7

## 4.0.0-next.7

### Major Changes

- new graphql scalar

## 4.0.0-next.6

### Major Changes

- migrate to rambdax

### Patch Changes

- Updated dependencies
  - @orion-js/typed-model@4.0.0-next.6
  - @orion-js/resolvers@4.0.0-next.6
  - @orion-js/services@4.0.0-next.6
  - @orion-js/helpers@4.0.0-next.6
  - @orion-js/models@4.0.0-next.6
  - @orion-js/schema@4.0.0-next.6
  - @orion-js/http@4.0.0-next.6
  - @orion-js/env@4.0.0-next.6

## 4.0.0-next.5

### Major Changes

- update exports in http

### Patch Changes

- Updated dependencies
  - @orion-js/typed-model@4.0.0-next.5
  - @orion-js/resolvers@4.0.0-next.5
  - @orion-js/services@4.0.0-next.5
  - @orion-js/helpers@4.0.0-next.5
  - @orion-js/models@4.0.0-next.5
  - @orion-js/schema@4.0.0-next.5
  - @orion-js/http@4.0.0-next.5
  - @orion-js/env@4.0.0-next.5

## 4.0.0-next.4

### Major Changes

- Orion v4 passing all tests

### Patch Changes

- Updated dependencies
  - @orion-js/typed-model@4.0.0-next.4
  - @orion-js/resolvers@4.0.0-next.4
  - @orion-js/services@4.0.0-next.4
  - @orion-js/helpers@4.0.0-next.4
  - @orion-js/models@4.0.0-next.4
  - @orion-js/schema@4.0.0-next.4
  - @orion-js/http@4.0.0-next.4
  - @orion-js/env@4.0.0-next.4

## 4.0.0-next.3

### Major Changes

- republish

### Patch Changes

- Updated dependencies
  - @orion-js/typed-model@4.0.0-next.3
  - @orion-js/resolvers@4.0.0-next.3
  - @orion-js/services@4.0.0-next.3
  - @orion-js/helpers@4.0.0-next.3
  - @orion-js/models@4.0.0-next.3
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
  - @orion-js/typed-model@4.0.0-next.2
  - @orion-js/resolvers@4.0.0-next.2
  - @orion-js/services@4.0.0-next.2
  - @orion-js/helpers@4.0.0-next.2
  - @orion-js/models@4.0.0-next.2
  - @orion-js/schema@4.0.0-next.2
  - @orion-js/http@4.0.0-next.2
  - @orion-js/env@4.0.0-next.2

## 4.0.0-next.1

### Major Changes

- Update orionjs core

### Patch Changes

- Updated dependencies
  - @orion-js/typed-model@4.0.0-next.1
  - @orion-js/resolvers@4.0.0-next.1
  - @orion-js/services@4.0.0-next.1
  - @orion-js/helpers@4.0.0-next.1
  - @orion-js/models@4.0.0-next.1
  - @orion-js/schema@4.0.0-next.1
  - @orion-js/http@4.0.0-next.1
  - @orion-js/env@4.0.0-next.1

## 4.0.0-next.0

### Major Changes

- Initial release of version 4. Modernize bundilng of libraries

### Patch Changes

- Updated dependencies
  - @orion-js/typed-model@4.0.0-next.0
  - @orion-js/resolvers@4.0.0-next.0
  - @orion-js/services@4.0.0-next.0
  - @orion-js/helpers@4.0.0-next.0
  - @orion-js/models@4.0.0-next.0
  - @orion-js/schema@4.0.0-next.0
  - @orion-js/http@4.0.0-next.0
  - @orion-js/env@4.0.0-next.0
