# @orion-js/dogs

## 5.0.2

### Patch Changes

- 05dbacc: Remove the worker mode of the Orion v5 Rust host (`ORION_HOST=rust`): orionrs no longer runs an Orionjs app as its worker. Removes `isRustHost`, `registerHostService` and `getHostRegistry` from helpers, the host socket and `/__orion/host` endpoint from http (`getHostSocketPath`), and the `jobs` and `echoes` host services. Apps always listen on their port, poll their jobs and consume their Pulse events, like in v4.
- Updated dependencies [05dbacc]
  - @orion-js/helpers@5.0.1
  - @orion-js/mongodb@5.0.1
  - @orion-js/services@5.0.1
  - @orion-js/typed-model@5.0.1

## 5.0.1

### Patch Changes

- Claim job records without a partition in partition 0 (`partition: {$in: [0, null]}`). Records written by Dogs before 4.6.5, for example by an instance or service still on 4.5, used to wait for the partition reconciler (up to about five minutes) before a partition-aware scheduler could run them.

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
  - @orion-js/logger@5.0.0
  - @orion-js/mongodb@5.0.0
  - @orion-js/schema@5.0.0
  - @orion-js/services@5.0.0
  - @orion-js/typed-model@5.0.0

## 4.6.12

### Patch Changes

- Align this package with the coordinated OrionJS 4.6 release, which adds Rust libraries: each folder in ./rust becomes an injectable async service (new @orion-js/native package, `orion rust new|build`, and Rust support in `orion dev` and `orion build`).

## 4.6.11

### Patch Changes

- @orion-js/mongodb@4.5.3

## 4.6.10

### Patch Changes

- 0c463ed: Fix a memory leak in the job scheduler. Every claim attempt and every poll wait raced against a stop promise that only resolves on `stop()`, and each race left a reaction attached to it for the life of the worker. That is ~1.2 KB per claim attempt with 75 jobs, because it held on to the job-name array. Idle workers do one claim per partition every `pollInterval`, so the heap grew all the time with or without load (~65 MB/h with 30 partitions), and major GC pauses got longer. Stop-interruptible waits now use an `AbortSignal` whose listener is removed when each wait ends. The capacity wait no longer attaches reactions to running executions either. `stop()` still interrupts the poll, capacity and jobs-filter waits immediately.

## 4.6.9

### Patch Changes

- Add `canTakeJobs` job option and `getJobsFilter` worker option to control which jobs a server claims

## 4.6.8

### Patch Changes

- Add generic execution guard leases around job resolvers.

## 4.6.7

### Patch Changes

- Serialize and coalesce concurrent execution lock renewals so MongoDB writes and stale watchdogs cannot race or leave orphan timers.

## 4.6.6

### Patch Changes

- Schedule event-job batches with unordered MongoDB bulk writes while preserving validation, atomic unique-identifier deduplication, result counts, and acquisition partitions.

## 4.6.5

### Patch Changes

- d9c0c49: Use MongoDB 8 sorted `updateOne` for lower-contention job acquisition, with automatic fallback on
  older servers, and update the MongoDB driver to support the optimized command.
- Add configurable job acquisition partitions with randomized scheduler sweeps and automatic repair
  of legacy or out-of-range job records.
- Updated dependencies [d9c0c49]
  - @orion-js/mongodb@4.5.2

## 4.6.4

### Patch Changes

- Use the job-name acquisition index while per-server parallel execution limits filter jobs.

## 4.6.3

### Patch Changes

- Updated dependencies
  - @orion-js/mongodb@4.5.1

## 4.6.2

### Patch Changes

- Select the fastest MongoDB job acquisition hint per Dogs scheduler instance and update packages
  that depend on Dogs.

## 4.6.1

### Patch Changes

- Prevent terminally stale executions from extending their locks and document the centralized scheduler behavior.

## 4.6.0

### Minor Changes

- Refactor job processing around a single centralized scheduler with ephemeral executions, per-job concurrency limits, stale execution tracking, and fenced lock ownership.

## 4.5.1

### Patch Changes

- Expire `maxTriesReached` event jobs through a configurable MongoDB TTL, defaulting to one week.

## 4.5.0

### Minor Changes

- Align this package with the coordinated OrionJS 4.5 release.

## 4.4.0

### Minor Changes

- Update all packages to TypeScript 7 and align the release at version 4.4.0.

### Patch Changes

- Updated dependencies
  - @orion-js/helpers@4.4.0
  - @orion-js/logger@4.4.0
  - @orion-js/mongodb@4.4.0
  - @orion-js/schema@4.4.0
  - @orion-js/services@4.4.0
  - @orion-js/typed-model@4.4.0

## 4.3.6

### Patch Changes

- fa60f06: Limit maxTries handling to event jobs and stop configuring it for recurrent migration jobs.

## 4.3.5

### Patch Changes

- Add cron string support for recurrent jobs with required timezone configuration.

## 4.3.4

### Patch Changes

- Count job tries when a worker starts executing a job, including stale recoveries, and centralize max tries checks at the start of execution.

## 4.3.3

### Patch Changes

- Expose `jobId` in job async context so Dogs jobs can inspect the concrete job record, and update Dogs to populate that field during job execution.
- Updated dependencies
  - @orion-js/logger@4.3.1
  - @orion-js/helpers@4.3.1
  - @orion-js/mongodb@4.3.1
  - @orion-js/schema@4.3.1
  - @orion-js/services@4.3.1
  - @orion-js/typed-model@4.3.1

## 4.3.2

### Patch Changes

- Add `maxParallelExecutionsPerServer` to limit parallel executions of a specific job within a single server process.

## 4.3.1

### Patch Changes

- Respect maxTries when recovering stale jobs so they stop retrying indefinitely and transition to maxTriesReached.

## 4.2.10

### Patch Changes

- @orion-js/mongodb@4.2.10

## 4.2.9

### Patch Changes

- Performance and stability improvements across GraphQL, HTTP routing, Dogs workers, and MongoDB data loading/connection handling.
- Updated dependencies
  - @orion-js/mongodb@4.2.9

## 4.2.8

### Patch Changes

- @orion-js/mongodb@4.2.8

## 4.2.7

### Patch Changes

- Updated dependencies
  - @orion-js/schema@4.2.1
  - @orion-js/mongodb@4.2.7
  - @orion-js/typed-model@4.2.1

## 4.2.6

### Patch Changes

- Improve worker startup logging: instead of logging each worker start individually, now shows a consolidated message like "Starting 5 workers".
- Updated dependencies [cad56e9]
  - @orion-js/mongodb@4.2.6

## 4.2.5

### Patch Changes

- Updated dependencies
  - @orion-js/mongodb@4.2.5

## 4.2.4

### Patch Changes

- Updated dependencies
  - @orion-js/mongodb@4.2.4

## 4.2.3

### Patch Changes

- Updated dependencies
  - @orion-js/mongodb@4.2.3

## 4.2.2

### Patch Changes

- Updated dependencies
  - @orion-js/mongodb@4.2.2

## 4.2.1

### Patch Changes

- Updated dependencies [b7ebc5f]
  - @orion-js/mongodb@4.2.1

## 4.2.0

### Minor Changes

- 4943fde: Implement max tries functionality for job execution, including configuration updates and handling for when maximum attempts are reached. Update related tests to reflect new parameters and behaviors.
- a551d92: version 4.2

### Patch Changes

- Updated dependencies [4943fde]
- Updated dependencies [a551d92]
  - @orion-js/mongodb@4.2.0
  - @orion-js/helpers@4.2.0
  - @orion-js/logger@4.2.0
  - @orion-js/schema@4.2.0
  - @orion-js/services@4.2.0
  - @orion-js/typed-model@4.2.0

## 4.1.12

### Patch Changes

- Updated dependencies
  - @orion-js/mongodb@4.1.10

## 4.1.11

### Patch Changes

- Refactor job locking mechanism to introduce defaultLockTime; update related services and tests for consistency
- Updated dependencies
  - @orion-js/mongodb@4.1.9

## 4.1.10

### Patch Changes

- @orion-js/mongodb@4.1.8

## 4.1.9

### Patch Changes

- fixes types in job schedule params
- 2ed96d2: better logger instructions

## 4.1.8

### Patch Changes

- @orion-js/mongodb@4.1.7
- @orion-js/typed-model@4.1.7

## 4.1.7

### Patch Changes

- @orion-js/mongodb@4.1.6
- @orion-js/typed-model@4.1.6

## 4.1.6

### Patch Changes

- @orion-js/mongodb@4.1.5
- @orion-js/typed-model@4.1.5

## 4.1.5

### Patch Changes

- 848241e: unlockAllJobs

## 4.1.4

### Patch Changes

- Updated dependencies [9572f15]
  - @orion-js/logger@4.1.4
  - @orion-js/helpers@4.1.4
  - @orion-js/mongodb@4.1.4
  - @orion-js/schema@4.1.4
  - @orion-js/services@4.1.4
  - @orion-js/typed-model@4.1.4

## 4.1.3

### Patch Changes

- Updated dependencies [1e33ec4]
  - @orion-js/logger@4.1.3
  - @orion-js/helpers@4.1.3
  - @orion-js/mongodb@4.1.3
  - @orion-js/schema@4.1.3
  - @orion-js/services@4.1.3
  - @orion-js/typed-model@4.1.3

## 4.1.2

### Patch Changes

- Updated dependencies [c791369]
  - @orion-js/logger@4.1.2
  - @orion-js/helpers@4.1.2
  - @orion-js/mongodb@4.1.2
  - @orion-js/schema@4.1.2
  - @orion-js/services@4.1.2
  - @orion-js/typed-model@4.1.2

## 4.1.1

### Patch Changes

- Updated dependencies
  - @orion-js/logger@4.1.1
  - @orion-js/helpers@4.1.1
  - @orion-js/mongodb@4.1.1
  - @orion-js/schema@4.1.1
  - @orion-js/services@4.1.1
  - @orion-js/typed-model@4.1.1

## 4.0.34

### Patch Changes

- 0aade07: wraps executions in a async context
- Updated dependencies [0aade07]
  - @orion-js/logger@4.0.6
  - @orion-js/mongodb@4.0.32
  - @orion-js/typed-model@4.0.19
  - @orion-js/helpers@4.0.3
  - @orion-js/schema@4.0.14
  - @orion-js/services@4.0.4

## 4.0.33

### Patch Changes

- Updated dependencies [6553a11]
  - @orion-js/mongodb@4.0.31

## 4.0.32

### Patch Changes

- Updated dependencies
  - @orion-js/logger@4.0.5
  - @orion-js/helpers@4.0.2
  - @orion-js/mongodb@4.0.30
  - @orion-js/schema@4.0.13
  - @orion-js/services@4.0.3
  - @orion-js/typed-model@4.0.18

## 4.0.31

### Patch Changes

- Updated dependencies [31ce96e]
  - @orion-js/logger@4.0.4
  - @orion-js/mongodb@4.0.29

## 4.0.30

### Patch Changes

- Updated dependencies
  - @orion-js/schema@4.0.12
  - @orion-js/mongodb@4.0.28
  - @orion-js/typed-model@4.0.17

## 4.0.29

### Patch Changes

- Updated dependencies [0b1180f]
  - @orion-js/schema@4.0.11
  - @orion-js/mongodb@4.0.27
  - @orion-js/typed-model@4.0.16

## 4.0.28

### Patch Changes

- 1c96b20: set jobs tries to 0 after successfull recurrent execution
- b3e4b8f: allow multiple scheduling of event jobs
- Updated dependencies [812a62c]
  - @orion-js/mongodb@4.0.26

## 4.0.27

### Patch Changes

- Updated dependencies
  - @orion-js/schema@4.0.10
  - @orion-js/mongodb@4.0.25
  - @orion-js/typed-model@4.0.15

## 4.0.26

### Patch Changes

- Updated dependencies
  - @orion-js/mongodb@4.0.24

## 4.0.25

### Patch Changes

- Updated dependencies [00f3a6f]
  - @orion-js/mongodb@4.0.23

## 4.0.24

### Patch Changes

- Updated dependencies [e69c35d]
  - @orion-js/mongodb@4.0.22

## 4.0.23

### Patch Changes

- Updated dependencies [27a0e4d]
  - @orion-js/mongodb@4.0.21

## 4.0.22

### Patch Changes

- Updated dependencies
  - @orion-js/mongodb@4.0.20

## 4.0.21

### Patch Changes

- @orion-js/mongodb@4.0.19

## 4.0.20

### Patch Changes

- Updated dependencies
  - @orion-js/typed-model@4.0.14
  - @orion-js/mongodb@4.0.18

## 4.0.19

### Patch Changes

- Updated dependencies
  - @orion-js/schema@4.0.9
  - @orion-js/mongodb@4.0.17
  - @orion-js/typed-model@4.0.13

## 4.0.18

### Patch Changes

- Updated dependencies
  - @orion-js/mongodb@4.0.16

## 4.0.17

### Patch Changes

- Updated dependencies
  - @orion-js/schema@4.0.8
  - @orion-js/mongodb@4.0.15
  - @orion-js/typed-model@4.0.12

## 4.0.16

### Patch Changes

- Updated dependencies
  - @orion-js/schema@4.0.7
  - @orion-js/mongodb@4.0.14
  - @orion-js/typed-model@4.0.11

## 4.0.15

### Patch Changes

- Updated dependencies
  - @orion-js/mongodb@4.0.13
  - @orion-js/schema@4.0.6
  - @orion-js/typed-model@4.0.10

## 4.0.14

### Patch Changes

- Updated dependencies
- Updated dependencies
  - @orion-js/schema@4.0.5
  - @orion-js/mongodb@4.0.12
  - @orion-js/typed-model@4.0.9

## 4.0.13

### Patch Changes

- @orion-js/mongodb@4.0.11
- @orion-js/typed-model@4.0.8

## 4.0.12

### Patch Changes

- pass resolvers in schema
- Updated dependencies
  - @orion-js/helpers@4.0.1
  - @orion-js/logger@4.0.3
  - @orion-js/mongodb@4.0.10
  - @orion-js/schema@4.0.4
  - @orion-js/services@4.0.2
  - @orion-js/typed-model@4.0.7

## 4.0.11

### Patch Changes

- Updated dependencies
  - @orion-js/services@4.0.1
  - @orion-js/mongodb@4.0.9
  - @orion-js/typed-model@4.0.6

## 4.0.10

### Patch Changes

- Updated dependencies
  - @orion-js/typed-model@4.0.5
  - @orion-js/mongodb@4.0.8

## 4.0.9

### Patch Changes

- change from ms to parse string

## 4.0.8

### Patch Changes

- fix type stringvalue

## 4.0.7

### Patch Changes

- @orion-js/mongodb@4.0.7
- @orion-js/typed-model@4.0.4

## 4.0.6

### Patch Changes

- Updated dependencies
  - @orion-js/logger@4.0.2
  - @orion-js/mongodb@4.0.6

## 4.0.5

### Patch Changes

- Updated dependencies
  - @orion-js/schema@4.0.3
  - @orion-js/mongodb@4.0.5
  - @orion-js/typed-model@4.0.3

## 4.0.4

### Patch Changes

- Updated dependencies
  - @orion-js/schema@4.0.2
  - @orion-js/mongodb@4.0.4
  - @orion-js/typed-model@4.0.2

## 4.0.3

### Patch Changes

- Updated dependencies
  - @orion-js/schema@4.0.1
  - @orion-js/mongodb@4.0.3
  - @orion-js/typed-model@4.0.1

## 4.0.2

### Patch Changes

- Updated dependencies
  - @orion-js/logger@4.0.1
  - @orion-js/mongodb@4.0.2

## 4.0.1

### Patch Changes

- @orion-js/mongodb@4.0.1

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
  - @orion-js/typed-model@4.0.0
  - @orion-js/services@4.0.0
  - @orion-js/helpers@4.0.0
  - @orion-js/mongodb@4.0.0
  - @orion-js/logger@4.0.0
  - @orion-js/schema@4.0.0

## 4.0.0-next.8

### Major Changes

- update all to v8

### Patch Changes

- Updated dependencies
  - @orion-js/typed-model@4.0.0-next.8
  - @orion-js/services@4.0.0-next.8
  - @orion-js/helpers@4.0.0-next.8
  - @orion-js/mongodb@4.0.0-next.8
  - @orion-js/logger@4.0.0-next.7
  - @orion-js/schema@4.0.0-next.7

## 4.0.0-next.7

### Patch Changes

- Updated dependencies
  - @orion-js/helpers@4.0.0-next.7
  - @orion-js/mongodb@4.0.0-next.7
  - @orion-js/services@4.0.0-next.7
  - @orion-js/typed-model@4.0.0-next.7

## 4.0.0-next.6

### Major Changes

- migrate to rambdax

### Patch Changes

- Updated dependencies
  - @orion-js/typed-model@4.0.0-next.6
  - @orion-js/services@4.0.0-next.6
  - @orion-js/helpers@4.0.0-next.6
  - @orion-js/mongodb@4.0.0-next.6
  - @orion-js/logger@4.0.0-next.6
  - @orion-js/schema@4.0.0-next.6

## 4.0.0-next.5

### Major Changes

- update exports in http

### Patch Changes

- Updated dependencies
  - @orion-js/typed-model@4.0.0-next.5
  - @orion-js/services@4.0.0-next.5
  - @orion-js/helpers@4.0.0-next.5
  - @orion-js/mongodb@4.0.0-next.5
  - @orion-js/logger@4.0.0-next.5
  - @orion-js/schema@4.0.0-next.5

## 4.0.0-next.4

### Major Changes

- Orion v4 passing all tests

### Patch Changes

- Updated dependencies
  - @orion-js/typed-model@4.0.0-next.4
  - @orion-js/services@4.0.0-next.4
  - @orion-js/helpers@4.0.0-next.4
  - @orion-js/mongodb@4.0.0-next.4
  - @orion-js/logger@4.0.0-next.4
  - @orion-js/schema@4.0.0-next.4

## 4.0.0-next.3

### Major Changes

- republish

### Patch Changes

- Updated dependencies
  - @orion-js/typed-model@4.0.0-next.3
  - @orion-js/services@4.0.0-next.3
  - @orion-js/helpers@4.0.0-next.3
  - @orion-js/mongodb@4.0.0-next.3
  - @orion-js/logger@4.0.0-next.3

## 4.0.0-next.2

### Major Changes

- Update to pnpm
- Update pnpm

### Patch Changes

- Updated dependencies
- Updated dependencies
  - @orion-js/typed-model@4.0.0-next.2
  - @orion-js/services@4.0.0-next.2
  - @orion-js/helpers@4.0.0-next.2
  - @orion-js/mongodb@4.0.0-next.2
  - @orion-js/logger@4.0.0-next.2

## 4.0.0-next.1

### Major Changes

- Update orionjs core

### Patch Changes

- Updated dependencies
  - @orion-js/typed-model@4.0.0-next.1
  - @orion-js/services@4.0.0-next.1
  - @orion-js/helpers@4.0.0-next.1
  - @orion-js/mongodb@4.0.0-next.1
  - @orion-js/logger@4.0.0-next.1

## 4.0.0-next.0

### Major Changes

- Initial release of version 4. Modernize bundilng of libraries

### Patch Changes

- Updated dependencies
  - @orion-js/typed-model@4.0.0-next.0
  - @orion-js/services@4.0.0-next.0
  - @orion-js/helpers@4.0.0-next.0
  - @orion-js/mongodb@4.0.0-next.0
  - @orion-js/logger@4.0.0-next.0
