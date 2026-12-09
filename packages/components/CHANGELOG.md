# @orion-js/components

## 5.0.2

### Patch Changes

- Updated dependencies [05dbacc]
  - @orion-js/helpers@5.0.1
  - @orion-js/http@5.0.1
  - @orion-js/echoes@5.0.2
  - @orion-js/dogs@5.0.2
  - @orion-js/echoes-orion@5.0.1
  - @orion-js/graphql@5.0.1
  - @orion-js/models@5.0.1
  - @orion-js/mongodb@5.0.1
  - @orion-js/services@5.0.1
  - @orion-js/trpc@5.0.1

## 5.0.1

### Patch Changes

- Updated dependencies
  - @orion-js/dogs@5.0.1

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
  - @orion-js/dogs@5.0.0
  - @orion-js/echoes-orion@5.0.0
  - @orion-js/echoes@5.0.0
  - @orion-js/graphql@5.0.0
  - @orion-js/helpers@5.0.0
  - @orion-js/http@5.0.0
  - @orion-js/logger@5.0.0
  - @orion-js/models@5.0.0
  - @orion-js/mongodb@5.0.0
  - @orion-js/services@5.0.0
  - @orion-js/trpc@5.0.0

## 4.6.0

### Minor Changes

- Align this package with the coordinated OrionJS 4.6 release, which adds Rust libraries: each folder in ./rust becomes an injectable async service (new @orion-js/native package, `orion rust new|build`, and Rust support in `orion dev` and `orion build`).

## 4.5.11

### Patch Changes

- @orion-js/graphql@4.5.1
- @orion-js/http@4.5.1
- @orion-js/mongodb@4.5.3
- @orion-js/echoes-orion@4.5.1
- @orion-js/trpc@4.5.1
- @orion-js/dogs@4.6.11

## 4.5.10

### Patch Changes

- Updated dependencies [0c463ed]
  - @orion-js/dogs@4.6.10

## 4.5.9

### Patch Changes

- Updated dependencies
  - @orion-js/dogs@4.6.9

## 4.5.8

### Patch Changes

- Updated dependencies
  - @orion-js/dogs@4.6.8

## 4.5.7

### Patch Changes

- Updated dependencies
  - @orion-js/dogs@4.6.7

## 4.5.6

### Patch Changes

- Updated dependencies
  - @orion-js/dogs@4.6.6

## 4.5.5

### Patch Changes

- Updated dependencies [d9c0c49]
- Updated dependencies
  - @orion-js/dogs@4.6.5
  - @orion-js/mongodb@4.5.2

## 4.5.4

### Patch Changes

- Updated dependencies
  - @orion-js/dogs@4.6.4

## 4.5.3

### Patch Changes

- Updated dependencies
  - @orion-js/mongodb@4.5.1
  - @orion-js/dogs@4.6.3

## 4.5.2

### Patch Changes

- Select the fastest MongoDB job acquisition hint per Dogs scheduler instance and update packages
  that depend on Dogs.
- Updated dependencies
  - @orion-js/dogs@4.6.2

## 4.5.1

### Patch Changes

- Updated dependencies
  - @orion-js/dogs@4.5.1

## 4.5.0

### Minor Changes

- Make Echoes framework-independent while preserving Orion schema validation, dependency injection,
  HTTP routes, logger context, and error compatibility through the new `@orion-js/echoes-orion`
  adapter. Kafka and Pulse are now lazy optional transports.

### Patch Changes

- Updated dependencies
  - @orion-js/echoes-orion@4.5.0

## 4.4.1

### Patch Changes

- Updated dependencies [b10fdca]
  - @orion-js/echoes@4.4.1

## 4.4.0

### Minor Changes

- Update all packages to TypeScript 7 and align the release at version 4.4.0.

### Patch Changes

- Updated dependencies
  - @orion-js/dogs@4.4.0
  - @orion-js/echoes@4.4.0
  - @orion-js/graphql@4.4.0
  - @orion-js/helpers@4.4.0
  - @orion-js/http@4.4.0
  - @orion-js/logger@4.4.0
  - @orion-js/models@4.4.0
  - @orion-js/mongodb@4.4.0
  - @orion-js/services@4.4.0
  - @orion-js/trpc@4.4.0

## 4.3.6

### Patch Changes

- Updated dependencies [fa60f06]
  - @orion-js/dogs@4.3.6

## 4.3.5

### Patch Changes

- Updated dependencies
  - @orion-js/dogs@4.3.5

## 4.3.4

### Patch Changes

- Updated dependencies
  - @orion-js/dogs@4.3.4

## 4.3.3

### Patch Changes

- Updated dependencies
  - @orion-js/logger@4.3.1
  - @orion-js/dogs@4.3.3
  - @orion-js/echoes@4.3.2
  - @orion-js/graphql@4.3.2
  - @orion-js/helpers@4.3.1
  - @orion-js/http@4.3.2
  - @orion-js/models@4.3.1
  - @orion-js/mongodb@4.3.1
  - @orion-js/services@4.3.1
  - @orion-js/trpc@4.3.2

## 4.3.2

### Patch Changes

- Updated dependencies
  - @orion-js/dogs@4.3.1

## 4.3.1

### Patch Changes

- Updated dependencies
  - @orion-js/http@4.3.1
  - @orion-js/echoes@4.3.1
  - @orion-js/graphql@4.3.1
  - @orion-js/trpc@4.3.1

## 4.2.21

### Patch Changes

- @orion-js/echoes@4.2.4
- @orion-js/graphql@4.2.4
- @orion-js/http@4.2.4
- @orion-js/mongodb@4.2.10
- @orion-js/trpc@4.0.15
- @orion-js/dogs@4.2.10

## 4.2.20

### Patch Changes

- Updated dependencies
  - @orion-js/graphql@4.2.3
  - @orion-js/http@4.2.3
  - @orion-js/dogs@4.2.9
  - @orion-js/mongodb@4.2.9
  - @orion-js/echoes@4.2.3
  - @orion-js/trpc@4.0.14

## 4.2.19

### Patch Changes

- Updated dependencies
  - @orion-js/trpc@4.0.13

## 4.2.18

### Patch Changes

- Updated dependencies [a72c1ab]
  - @orion-js/trpc@4.0.12

## 4.2.17

### Patch Changes

- Updated dependencies [7af63a1]
  - @orion-js/trpc@4.0.11

## 4.2.16

### Patch Changes

- Updated dependencies
  - @orion-js/trpc@4.0.10
  - @orion-js/http@4.2.2
  - @orion-js/echoes@4.2.2
  - @orion-js/graphql@4.2.2
  - @orion-js/mongodb@4.2.8
  - @orion-js/dogs@4.2.8

## 4.2.15

### Patch Changes

- Updated dependencies
  - @orion-js/trpc@4.0.9

## 4.2.14

### Patch Changes

- Updated dependencies
  - @orion-js/trpc@4.0.8

## 4.2.13

### Patch Changes

- Updated dependencies [0289b9a]
  - @orion-js/trpc@4.0.7

## 4.2.12

### Patch Changes

- Updated dependencies
  - @orion-js/trpc@4.0.6

## 4.2.11

### Patch Changes

- Updated dependencies
  - @orion-js/trpc@4.0.5

## 4.2.10

### Patch Changes

- Updated dependencies
  - @orion-js/trpc@4.0.4

## 4.2.9

### Patch Changes

- Updated dependencies
  - @orion-js/trpc@4.0.3
  - @orion-js/dogs@4.2.7
  - @orion-js/echoes@4.2.1
  - @orion-js/graphql@4.2.1
  - @orion-js/http@4.2.1
  - @orion-js/models@4.2.1
  - @orion-js/mongodb@4.2.7

## 4.2.8

### Patch Changes

- startTRPC now accepts procedures instead of a pre-built router. Component and mergeComponents are generic to preserve tRPC procedure types through the component system.
- Updated dependencies
  - @orion-js/trpc@4.0.2

## 4.2.7

### Patch Changes

- Add @orion-js/trpc package for type-safe tRPC APIs with Orionjs integration
- Updated dependencies
  - @orion-js/trpc@4.0.1

## 4.2.6

### Patch Changes

- Updated dependencies [cad56e9]
- Updated dependencies
  - @orion-js/mongodb@4.2.6
  - @orion-js/dogs@4.2.6

## 4.2.5

### Patch Changes

- Updated dependencies
  - @orion-js/mongodb@4.2.5
  - @orion-js/dogs@4.2.5

## 4.2.4

### Patch Changes

- Updated dependencies
  - @orion-js/mongodb@4.2.4
  - @orion-js/dogs@4.2.4

## 4.2.3

### Patch Changes

- Updated dependencies
  - @orion-js/mongodb@4.2.3
  - @orion-js/dogs@4.2.3

## 4.2.2

### Patch Changes

- Updated dependencies
  - @orion-js/mongodb@4.2.2
  - @orion-js/dogs@4.2.2

## 4.2.1

### Patch Changes

- Updated dependencies [b7ebc5f]
  - @orion-js/mongodb@4.2.1
  - @orion-js/dogs@4.2.1

## 4.2.0

### Minor Changes

- a551d92: version 4.2

### Patch Changes

- Updated dependencies [4943fde]
- Updated dependencies [4943fde]
- Updated dependencies [a551d92]
  - @orion-js/mongodb@4.2.0
  - @orion-js/dogs@4.2.0
  - @orion-js/echoes@4.2.0
  - @orion-js/graphql@4.2.0
  - @orion-js/helpers@4.2.0
  - @orion-js/http@4.2.0
  - @orion-js/logger@4.2.0
  - @orion-js/models@4.2.0
  - @orion-js/services@4.2.0

## 4.1.12

### Patch Changes

- Updated dependencies
  - @orion-js/mongodb@4.1.10
  - @orion-js/dogs@4.1.12

## 4.1.11

### Patch Changes

- Updated dependencies
- Updated dependencies
  - @orion-js/mongodb@4.1.9
  - @orion-js/dogs@4.1.11

## 4.1.10

### Patch Changes

- @orion-js/echoes@4.1.9
- @orion-js/graphql@4.1.8
- @orion-js/http@4.1.8
- @orion-js/mongodb@4.1.8
- @orion-js/dogs@4.1.10

## 4.1.9

### Patch Changes

- Updated dependencies
- Updated dependencies [2ed96d2]
  - @orion-js/dogs@4.1.9
  - @orion-js/echoes@4.1.8

## 4.1.8

### Patch Changes

- Updated dependencies [6892956]
  - @orion-js/graphql@4.1.7
  - @orion-js/http@4.1.7
  - @orion-js/models@4.1.7
  - @orion-js/mongodb@4.1.7
  - @orion-js/echoes@4.1.7
  - @orion-js/dogs@4.1.8

## 4.1.7

### Patch Changes

- Updated dependencies [9645567]
  - @orion-js/graphql@4.1.6
  - @orion-js/http@4.1.6
  - @orion-js/models@4.1.6
  - @orion-js/mongodb@4.1.6
  - @orion-js/echoes@4.1.6
  - @orion-js/dogs@4.1.7

## 4.1.6

### Patch Changes

- @orion-js/graphql@4.1.5
- @orion-js/http@4.1.5
- @orion-js/models@4.1.5
- @orion-js/mongodb@4.1.5
- @orion-js/echoes@4.1.5
- @orion-js/dogs@4.1.6

## 4.1.5

### Patch Changes

- Updated dependencies [848241e]
  - @orion-js/dogs@4.1.5

## 4.1.4

### Patch Changes

- Updated dependencies [9572f15]
  - @orion-js/logger@4.1.4
  - @orion-js/dogs@4.1.4
  - @orion-js/echoes@4.1.4
  - @orion-js/graphql@4.1.4
  - @orion-js/helpers@4.1.4
  - @orion-js/http@4.1.4
  - @orion-js/models@4.1.4
  - @orion-js/mongodb@4.1.4
  - @orion-js/services@4.1.4

## 4.1.3

### Patch Changes

- Updated dependencies [1e33ec4]
  - @orion-js/logger@4.1.3
  - @orion-js/dogs@4.1.3
  - @orion-js/echoes@4.1.3
  - @orion-js/graphql@4.1.3
  - @orion-js/helpers@4.1.3
  - @orion-js/http@4.1.3
  - @orion-js/models@4.1.3
  - @orion-js/mongodb@4.1.3
  - @orion-js/services@4.1.3

## 4.1.2

### Patch Changes

- Updated dependencies [c791369]
  - @orion-js/logger@4.1.2
  - @orion-js/dogs@4.1.2
  - @orion-js/echoes@4.1.2
  - @orion-js/graphql@4.1.2
  - @orion-js/helpers@4.1.2
  - @orion-js/http@4.1.2
  - @orion-js/models@4.1.2
  - @orion-js/mongodb@4.1.2
  - @orion-js/services@4.1.2

## 4.1.1

### Patch Changes

- Updated dependencies
  - @orion-js/logger@4.1.1
  - @orion-js/dogs@4.1.1
  - @orion-js/echoes@4.1.1
  - @orion-js/graphql@4.1.1
  - @orion-js/helpers@4.1.1
  - @orion-js/http@4.1.1
  - @orion-js/models@4.1.1
  - @orion-js/mongodb@4.1.1
  - @orion-js/services@4.1.1

## 4.0.43

### Patch Changes

- Updated dependencies [0aade07]
  - @orion-js/graphql@4.0.31
  - @orion-js/echoes@4.0.20
  - @orion-js/logger@4.0.6
  - @orion-js/dogs@4.0.34
  - @orion-js/http@4.0.19
  - @orion-js/models@4.0.16
  - @orion-js/mongodb@4.0.32
  - @orion-js/helpers@4.0.3
  - @orion-js/services@4.0.4

## 4.0.42

### Patch Changes

- Updated dependencies [6553a11]
  - @orion-js/echoes@4.0.19
  - @orion-js/mongodb@4.0.31
  - @orion-js/dogs@4.0.33

## 4.0.41

### Patch Changes

- Updated dependencies
  - @orion-js/logger@4.0.5
  - @orion-js/dogs@4.0.32
  - @orion-js/echoes@4.0.18
  - @orion-js/graphql@4.0.30
  - @orion-js/helpers@4.0.2
  - @orion-js/http@4.0.18
  - @orion-js/models@4.0.15
  - @orion-js/mongodb@4.0.30
  - @orion-js/services@4.0.3

## 4.0.40

### Patch Changes

- Updated dependencies [f5fa611]
  - @orion-js/http@4.0.17
  - @orion-js/dogs@4.0.31
  - @orion-js/mongodb@4.0.29
  - @orion-js/echoes@4.0.17
  - @orion-js/graphql@4.0.29

## 4.0.39

### Patch Changes

- Updated dependencies
  - @orion-js/graphql@4.0.28

## 4.0.38

### Patch Changes

- @orion-js/dogs@4.0.30
- @orion-js/echoes@4.0.16
- @orion-js/graphql@4.0.27
- @orion-js/http@4.0.16
- @orion-js/models@4.0.14
- @orion-js/mongodb@4.0.28

## 4.0.37

### Patch Changes

- @orion-js/dogs@4.0.29
- @orion-js/echoes@4.0.15
- @orion-js/graphql@4.0.26
- @orion-js/http@4.0.15
- @orion-js/models@4.0.13
- @orion-js/mongodb@4.0.27

## 4.0.36

### Patch Changes

- Updated dependencies [1c96b20]
- Updated dependencies [812a62c]
- Updated dependencies [b3e4b8f]
  - @orion-js/dogs@4.0.28
  - @orion-js/mongodb@4.0.26

## 4.0.35

### Patch Changes

- @orion-js/dogs@4.0.27
- @orion-js/echoes@4.0.14
- @orion-js/graphql@4.0.25
- @orion-js/http@4.0.14
- @orion-js/models@4.0.12
- @orion-js/mongodb@4.0.25

## 4.0.34

### Patch Changes

- Updated dependencies
  - @orion-js/mongodb@4.0.24
  - @orion-js/dogs@4.0.26

## 4.0.33

### Patch Changes

- Updated dependencies
  - @orion-js/graphql@4.0.24

## 4.0.32

### Patch Changes

- Updated dependencies [00f3a6f]
  - @orion-js/mongodb@4.0.23
  - @orion-js/dogs@4.0.25

## 4.0.31

### Patch Changes

- Updated dependencies [e69c35d]
  - @orion-js/mongodb@4.0.22
  - @orion-js/dogs@4.0.24

## 4.0.30

### Patch Changes

- Updated dependencies [27a0e4d]
  - @orion-js/mongodb@4.0.21
  - @orion-js/dogs@4.0.23

## 4.0.29

### Patch Changes

- Updated dependencies
  - @orion-js/mongodb@4.0.20
  - @orion-js/dogs@4.0.22

## 4.0.28

### Patch Changes

- @orion-js/echoes@4.0.13
- @orion-js/graphql@4.0.23
- @orion-js/http@4.0.13
- @orion-js/mongodb@4.0.19
- @orion-js/dogs@4.0.21

## 4.0.27

### Patch Changes

- @orion-js/dogs@4.0.20
- @orion-js/graphql@4.0.22
- @orion-js/mongodb@4.0.18

## 4.0.26

### Patch Changes

- @orion-js/dogs@4.0.19
- @orion-js/echoes@4.0.12
- @orion-js/graphql@4.0.21
- @orion-js/http@4.0.12
- @orion-js/models@4.0.11
- @orion-js/mongodb@4.0.17

## 4.0.25

### Patch Changes

- Updated dependencies
  - @orion-js/mongodb@4.0.16
  - @orion-js/dogs@4.0.18

## 4.0.24

### Patch Changes

- @orion-js/dogs@4.0.17
- @orion-js/echoes@4.0.11
- @orion-js/graphql@4.0.20
- @orion-js/http@4.0.11
- @orion-js/models@4.0.10
- @orion-js/mongodb@4.0.15

## 4.0.23

### Patch Changes

- @orion-js/dogs@4.0.16
- @orion-js/echoes@4.0.10
- @orion-js/graphql@4.0.19
- @orion-js/http@4.0.10
- @orion-js/models@4.0.9
- @orion-js/mongodb@4.0.14

## 4.0.22

### Patch Changes

- Updated dependencies
  - @orion-js/graphql@4.0.18
  - @orion-js/mongodb@4.0.13
  - @orion-js/dogs@4.0.15
  - @orion-js/echoes@4.0.9
  - @orion-js/http@4.0.9
  - @orion-js/models@4.0.8

## 4.0.21

### Patch Changes

- Updated dependencies
- Updated dependencies
  - @orion-js/http@4.0.8
  - @orion-js/mongodb@4.0.12
  - @orion-js/echoes@4.0.8
  - @orion-js/graphql@4.0.17
  - @orion-js/dogs@4.0.14
  - @orion-js/models@4.0.7

## 4.0.20

### Patch Changes

- Updated dependencies
  - @orion-js/models@4.0.6
  - @orion-js/graphql@4.0.16
  - @orion-js/mongodb@4.0.11
  - @orion-js/dogs@4.0.13

## 4.0.19

### Patch Changes

- pass resolvers in schema
- Updated dependencies
  - @orion-js/dogs@4.0.12
  - @orion-js/echoes@4.0.7
  - @orion-js/graphql@4.0.15
  - @orion-js/helpers@4.0.1
  - @orion-js/http@4.0.7
  - @orion-js/models@4.0.5
  - @orion-js/mongodb@4.0.10
  - @orion-js/services@4.0.2

## 4.0.18

### Patch Changes

- Updated dependencies
  - @orion-js/graphql@4.0.14

## 4.0.17

### Patch Changes

- Updated dependencies
  - @orion-js/services@4.0.1
  - @orion-js/dogs@4.0.11
  - @orion-js/echoes@4.0.6
  - @orion-js/graphql@4.0.13
  - @orion-js/http@4.0.6
  - @orion-js/mongodb@4.0.9

## 4.0.16

### Patch Changes

- @orion-js/dogs@4.0.10
- @orion-js/graphql@4.0.12
- @orion-js/mongodb@4.0.8

## 4.0.15

### Patch Changes

- Updated dependencies
  - @orion-js/dogs@4.0.9

## 4.0.14

### Patch Changes

- Updated dependencies
  - @orion-js/dogs@4.0.8

## 4.0.13

### Patch Changes

- Updated dependencies
  - @orion-js/graphql@4.0.11

## 4.0.12

### Patch Changes

- Updated dependencies [d812284]
- Updated dependencies
  - @orion-js/models@4.0.4
  - @orion-js/graphql@4.0.10
  - @orion-js/mongodb@4.0.7
  - @orion-js/dogs@4.0.7

## 4.0.11

### Patch Changes

- @orion-js/dogs@4.0.6
- @orion-js/mongodb@4.0.6

## 4.0.10

### Patch Changes

- @orion-js/dogs@4.0.5
- @orion-js/echoes@4.0.5
- @orion-js/graphql@4.0.9
- @orion-js/http@4.0.5
- @orion-js/models@4.0.3
- @orion-js/mongodb@4.0.5

## 4.0.9

### Patch Changes

- @orion-js/dogs@4.0.4
- @orion-js/echoes@4.0.4
- @orion-js/graphql@4.0.8
- @orion-js/http@4.0.4
- @orion-js/models@4.0.2
- @orion-js/mongodb@4.0.4

## 4.0.8

### Patch Changes

- @orion-js/dogs@4.0.3
- @orion-js/echoes@4.0.3
- @orion-js/graphql@4.0.7
- @orion-js/http@4.0.3
- @orion-js/models@4.0.1
- @orion-js/mongodb@4.0.3

## 4.0.7

### Patch Changes

- Updated dependencies
  - @orion-js/graphql@4.0.6

## 4.0.6

### Patch Changes

- Updated dependencies
  - @orion-js/graphql@4.0.5

## 4.0.5

### Patch Changes

- Updated dependencies
  - @orion-js/graphql@4.0.4

## 4.0.4

### Patch Changes

- Updated dependencies
  - @orion-js/http@4.0.2
  - @orion-js/echoes@4.0.2
  - @orion-js/graphql@4.0.3

## 4.0.3

### Patch Changes

- @orion-js/dogs@4.0.2
- @orion-js/mongodb@4.0.2

## 4.0.2

### Patch Changes

- Updated dependencies [34e455b]
  - @orion-js/graphql@4.0.2

## 4.0.1

### Patch Changes

- @orion-js/echoes@4.0.1
- @orion-js/graphql@4.0.1
- @orion-js/http@4.0.1
- @orion-js/mongodb@4.0.1
- @orion-js/dogs@4.0.1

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
- Updated dependencies [6df4331]
- Updated dependencies
- Updated dependencies [6df4331]
- Updated dependencies [6df4331]
- Updated dependencies [6df4331]
- Updated dependencies [6df4331]
  - @orion-js/graphql@4.0.0
  - @orion-js/services@4.0.0
  - @orion-js/helpers@4.0.0
  - @orion-js/mongodb@4.0.0
  - @orion-js/echoes@4.0.0
  - @orion-js/models@4.0.0
  - @orion-js/dogs@4.0.0
  - @orion-js/http@4.0.0

## 4.0.0-next.9

### Major Changes

- update all to v8

### Patch Changes

- Updated dependencies
  - @orion-js/services@4.0.0-next.8
  - @orion-js/graphql@4.0.0-next.9
  - @orion-js/helpers@4.0.0-next.8
  - @orion-js/mongodb@4.0.0-next.8
  - @orion-js/echoes@4.0.0-next.8
  - @orion-js/models@4.0.0-next.8
  - @orion-js/dogs@4.0.0-next.8
  - @orion-js/http@4.0.0-next.8

## 4.0.0-next.8

### Patch Changes

- Updated dependencies
  - @orion-js/helpers@4.0.0-next.7
  - @orion-js/dogs@4.0.0-next.7
  - @orion-js/echoes@4.0.0-next.7
  - @orion-js/graphql@4.0.0-next.8
  - @orion-js/http@4.0.0-next.7
  - @orion-js/models@4.0.0-next.7
  - @orion-js/mongodb@4.0.0-next.7
  - @orion-js/services@4.0.0-next.7

## 4.0.0-next.7

### Patch Changes

- Updated dependencies
  - @orion-js/graphql@4.0.0-next.7

## 4.0.0-next.6

### Major Changes

- migrate to rambdax

### Patch Changes

- Updated dependencies
  - @orion-js/services@4.0.0-next.6
  - @orion-js/graphql@4.0.0-next.6
  - @orion-js/helpers@4.0.0-next.6
  - @orion-js/mongodb@4.0.0-next.6
  - @orion-js/echoes@4.0.0-next.6
  - @orion-js/models@4.0.0-next.6
  - @orion-js/dogs@4.0.0-next.6
  - @orion-js/http@4.0.0-next.6

## 4.0.0-next.5

### Major Changes

- update exports in http

### Patch Changes

- Updated dependencies
  - @orion-js/services@4.0.0-next.5
  - @orion-js/graphql@4.0.0-next.5
  - @orion-js/helpers@4.0.0-next.5
  - @orion-js/mongodb@4.0.0-next.5
  - @orion-js/echoes@4.0.0-next.5
  - @orion-js/models@4.0.0-next.5
  - @orion-js/dogs@4.0.0-next.5
  - @orion-js/http@4.0.0-next.5

## 4.0.0-next.4

### Major Changes

- Orion v4 passing all tests

### Patch Changes

- Updated dependencies
  - @orion-js/services@4.0.0-next.4
  - @orion-js/graphql@4.0.0-next.4
  - @orion-js/helpers@4.0.0-next.4
  - @orion-js/mongodb@4.0.0-next.4
  - @orion-js/echoes@4.0.0-next.4
  - @orion-js/models@4.0.0-next.4
  - @orion-js/dogs@4.0.0-next.4
  - @orion-js/http@4.0.0-next.4

## 4.0.0-next.3

### Major Changes

- republish

### Patch Changes

- Updated dependencies
  - @orion-js/services@4.0.0-next.3
  - @orion-js/graphql@4.0.0-next.3
  - @orion-js/helpers@4.0.0-next.3
  - @orion-js/echoes@4.0.0-next.3
  - @orion-js/models@4.0.0-next.3
  - @orion-js/dogs@4.0.0-next.3
  - @orion-js/http@4.0.0-next.3

## 4.0.0-next.2

### Major Changes

- Update to pnpm
- Update pnpm

### Patch Changes

- Updated dependencies
- Updated dependencies
  - @orion-js/services@4.0.0-next.2
  - @orion-js/graphql@4.0.0-next.2
  - @orion-js/helpers@4.0.0-next.2
  - @orion-js/echoes@4.0.0-next.2
  - @orion-js/models@4.0.0-next.2
  - @orion-js/dogs@4.0.0-next.2
  - @orion-js/http@4.0.0-next.2

## 4.0.0-next.1

### Major Changes

- Update orionjs core

### Patch Changes

- Updated dependencies
  - @orion-js/services@4.0.0-next.1
  - @orion-js/graphql@4.0.0-next.1
  - @orion-js/helpers@4.0.0-next.1
  - @orion-js/echoes@4.0.0-next.1
  - @orion-js/models@4.0.0-next.1
  - @orion-js/dogs@4.0.0-next.1
  - @orion-js/http@4.0.0-next.1

## 4.0.0-next.0

### Major Changes

- Initial release of version 4. Modernize bundilng of libraries

### Patch Changes

- Updated dependencies
  - @orion-js/services@4.0.0-next.0
  - @orion-js/graphql@4.0.0-next.0
  - @orion-js/helpers@4.0.0-next.0
  - @orion-js/echoes@4.0.0-next.0
  - @orion-js/models@4.0.0-next.0
  - @orion-js/dogs@4.0.0-next.0
  - @orion-js/http@4.0.0-next.0
