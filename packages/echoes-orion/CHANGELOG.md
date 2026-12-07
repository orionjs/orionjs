# @orion-js/echoes-orion

## 4.6.2

### Patch Changes

- @orion-js/http@4.6.3

## 4.6.1

### Patch Changes

- @orion-js/http@4.6.2

## 4.6.0

### Minor Changes

- Align this package with the coordinated OrionJS 4.6 release, which adds Rust libraries: each folder in ./rust becomes an injectable async service (new @orion-js/native package, `orion rust new|build`, and Rust support in `orion dev` and `orion build`).

## 4.5.1

### Patch Changes

- @orion-js/http@4.5.1

## 4.5.0

### Minor Changes

- Make Echoes framework-independent while preserving Orion schema validation, dependency injection,
  HTTP routes, logger context, and error compatibility through the new `@orion-js/echoes-orion`
  adapter. Kafka and Pulse are now lazy optional transports.
