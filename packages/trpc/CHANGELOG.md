# @orion-js/trpc

## 5.0.1

### Patch Changes

- Updated dependencies [05dbacc]
  - @orion-js/helpers@5.0.1
  - @orion-js/http@5.0.1
  - @orion-js/services@5.0.1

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
  - @orion-js/http@5.0.0
  - @orion-js/schema@5.0.0
  - @orion-js/services@5.0.0

## 4.6.0

### Minor Changes

- Align this package with the coordinated OrionJS 4.6 release, which adds Rust libraries: each folder in ./rust becomes an injectable async service (new @orion-js/native package, `orion rust new|build`, and Rust support in `orion dev` and `orion build`).

## 4.5.1

### Patch Changes

- @orion-js/http@4.5.1

## 4.5.0

### Minor Changes

- Align this package with the coordinated OrionJS 4.5 release.

## 4.4.0

### Minor Changes

- Update all packages to TypeScript 7 and align the release at version 4.4.0.

### Patch Changes

- Updated dependencies
  - @orion-js/helpers@4.4.0
  - @orion-js/http@4.4.0
  - @orion-js/schema@4.4.0
  - @orion-js/services@4.4.0

## 4.3.2

### Patch Changes

- @orion-js/helpers@4.3.1
- @orion-js/http@4.3.2
- @orion-js/schema@4.3.1
- @orion-js/services@4.3.1

## 4.3.1

### Patch Changes

- Updated dependencies
  - @orion-js/http@4.3.1

## 4.0.15

### Patch Changes

- @orion-js/http@4.2.4

## 4.0.14

### Patch Changes

- Updated dependencies
  - @orion-js/http@4.2.3

## 4.0.13

### Patch Changes

- Add `registerTRPCRoute` helper to mount a tRPC router on Orion HTTP with typed context support.

  - Exports `registerTRPCRoute` and `RegisterTRPCRouteOptions`
  - Reduces boilerplate by replacing manual `createExpressMiddleware` + `createRoute` wiring
  - Keeps full router type safety for `appRouter`

## 4.0.12

### Patch Changes

- a72c1ab: Simplify package: remove startTRPC, buildRouter, createTRPC. Users now call initTRPC/t.router() directly for native transformer type propagation. Package focuses on procedure helpers (createTQuery, createTMutation, createTPaginatedQuery), decorators, and merge utilities. Exports defaultErrorFormatter for easy reuse with custom tRPC instances.

## 4.0.11

### Patch Changes

- 7af63a1: Fix transformer type propagation so frontend clients can use `transformer: superjson` on tRPC links without type casts when `trpcOptions.transformer` is configured on the server.

## 4.0.10

### Patch Changes

- - Add configurable tRPC server options in `startTRPC`, including `trpcOptions` support for transformers like SuperJSON.
  - Improve example backend integration and docs for SuperJSON setup.
  - Fix package prepare/build behavior for local workspace installs.
- Updated dependencies
  - @orion-js/http@4.2.2

## 4.0.9

### Patch Changes

- Refactor createTPaginatedQuery to return a sub-router with 3 separate procedures (getItems, getCount, getDescription) instead of a single action-based procedure

## 4.0.8

### Patch Changes

- refactor(trpc): simplify createTPaginatedQuery API with getItems

  - Replace `getCursor` with `getItems` that receives `{skip, limit, sort}` ready for MongoDB
  - Remove `PaginatedCursor` interface - no longer needed
  - Export new `PaginationParams` type
  - Better type inference from `getItems` return type

## 4.0.7

### Patch Changes

- 0289b9a: fix(trpc): add InferRouterOutputs type for correct paginated query type inference

  - Export `InferRouterOutputs<TRouter>` type that correctly infers output types for paginated queries
  - tRPC's built-in `inferRouterOutputs` returns `unknown` for complex generic types like `PaginatedResponse<TItem>`
  - The new type properly extracts output types by accessing the router's internal procedure record
  - Also exports `InferRouterInputs` for convenience alongside the new type

## 4.0.6

### Patch Changes

- Simplify PaginatedResponse to a single type with optional fields instead of a union type. This makes client-side usage simpler.

## 4.0.5

### Patch Changes

- Fix void type issue when params is undefined in createTPaginatedQuery. Now params accepts {} instead of void when no params schema is defined.

## 4.0.4

### Patch Changes

- Separate pagination fields from user params in createTPaginatedQuery. The page, limit, sortBy, and sortType fields are now top-level input fields alongside action, while params contains only user-defined parameters.

## 4.0.3

### Patch Changes

- feat(trpc): add createTPaginatedQuery for paginated table support
  fix(schema): handle schemas with field named "type" in isSchemaLike
- Updated dependencies
  - @orion-js/schema@4.2.1
  - @orion-js/http@4.2.1

## 4.0.2

### Patch Changes

- startTRPC now accepts procedures instead of a pre-built router. Component and mergeComponents are generic to preserve tRPC procedure types through the component system.

## 4.0.1

### Patch Changes

- Add @orion-js/trpc package for type-safe tRPC APIs with Orionjs integration
