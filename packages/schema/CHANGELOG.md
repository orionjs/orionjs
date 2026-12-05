# @orion-js/schema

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
  - @orion-js/logger@5.0.0

## 4.6.0

### Minor Changes

- Align this package with the coordinated OrionJS 4.6 release, which adds Rust libraries: each folder in ./rust becomes an injectable async service (new @orion-js/native package, `orion rust new|build`, and Rust support in `orion dev` and `orion build`).

## 4.5.0

### Minor Changes

- Align this package with the coordinated OrionJS 4.5 release.

## 4.4.0

### Minor Changes

- Update all packages to TypeScript 7 and align the release at version 4.4.0.

### Patch Changes

- Updated dependencies
  - @orion-js/logger@4.4.0

## 4.3.1

### Patch Changes

- Updated dependencies
  - @orion-js/logger@4.3.1

## 4.2.1

### Patch Changes

- feat(trpc): add createTPaginatedQuery for paginated table support
  fix(schema): handle schemas with field named "type" in isSchemaLike

## 4.2.0

### Minor Changes

- a551d92: version 4.2

### Patch Changes

- Updated dependencies [a551d92]
  - @orion-js/logger@4.2.0

## 4.1.4

### Patch Changes

- Updated dependencies [9572f15]
  - @orion-js/logger@4.1.4

## 4.1.3

### Patch Changes

- Updated dependencies [1e33ec4]
  - @orion-js/logger@4.1.3

## 4.1.2

### Patch Changes

- Updated dependencies [c791369]
  - @orion-js/logger@4.1.2

## 4.1.1

### Patch Changes

- Updated dependencies
  - @orion-js/logger@4.1.1

## 4.0.14

### Patch Changes

- Updated dependencies [0aade07]
  - @orion-js/logger@4.0.6

## 4.0.13

### Patch Changes

- Updated dependencies
  - @orion-js/logger@4.0.5

## 4.0.12

### Patch Changes

- fix error validating frozen objects

## 4.0.11

### Patch Changes

- 0b1180f: fixes validation of typeid clientside

## 4.0.10

### Patch Changes

- expose labels in validation error

## 4.0.9

### Patch Changes

- fix deep clone schema

## 4.0.8

### Patch Changes

- fix clones

## 4.0.7

### Patch Changes

- allow clone schema class without pickFields

## 4.0.6

### Patch Changes

- adds toSerializedType functionlity to custom field types

## 4.0.5

### Patch Changes

- saca el uso de simplified

## 4.0.4

### Patch Changes

- pass resolvers in schema

## 4.0.3

### Patch Changes

- add option to change name in schema

## 4.0.2

### Patch Changes

- exports clone schema helper

## 4.0.1

### Patch Changes

- add clone schema class helper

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

## 4.0.0-next.7

### Major Changes

- update all to v8

## 4.0.0-next.6

### Major Changes

- migrate to rambdax

## 4.0.0-next.5

### Major Changes

- update exports in http

## 4.0.0-next.4

### Major Changes

- Orion v4 passing all tests

## 4.0.0-next.3

### Major Changes

- republish

## 4.0.0-next.2

### Major Changes

- Update to pnpm
- Update pnpm

## 4.0.0-next.1

### Major Changes

- Update orionjs core

## 4.0.0-next.0

### Major Changes

- Initial release of version 4. Modernize bundilng of libraries
