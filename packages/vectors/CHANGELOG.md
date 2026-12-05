# @orion-js/vectors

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

## 4.2.0

### Minor Changes

- a551d92: version 4.2

### Patch Changes

- Updated dependencies [a551d92]
  - @orion-js/logger@4.2.0

## 4.1.5

### Patch Changes

- 848241e: unlockAllJobs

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

## 4.0.3

### Patch Changes

- Updated dependencies [0aade07]
  - @orion-js/logger@4.0.6

## 4.0.2

### Patch Changes

- Updated dependencies
  - @orion-js/logger@4.0.5

## 4.0.1

### Patch Changes

- new vectors pacakge

## 4.0.0

### Features

- **VectorStorageProvider interface**: Complete interface definition for vector storage operations
- **LocalVectorProvider**: File-system based vector storage for development and testing
- **S3VectorProvider**: AWS S3 Vector storage provider (implementation scaffold ready for AWS SDK)
- **Type definitions**: Comprehensive TypeScript types for all vector operations
- **Vector operations**: Full CRUD operations with similarity search and metadata filtering
- **Distance metrics**: Support for cosine and euclidean distance calculations
- **Comprehensive testing**: Full test suite with integration tests and interface compliance tests
- **Usage examples**: Complete examples showing both providers and various use cases
- **Demo script**: Interactive demo showcasing package functionality

### Provider Features

#### LocalVectorProvider

- File-system based storage using JSON files
- Perfect for development, testing, and small-scale deployments
- Real vector similarity calculations (cosine & euclidean)
- Metadata filtering support
- Full CRUD operations
- Configurable base path for storage location

#### VectorStorageProvider Interface

- `defineVectorStore()` - Setup stores and indexes with validation
- `insertVectors()` / `queryVectors()` - Vector operations with metadata
- `deleteVectors()` - Batch deletion by keys
- `storeExists()` / `indexExists()` - Resource existence checks
- `getIndexInfo()` - Index configuration retrieval
- Store and index management operations

### Technical Details

- **Dimensions**: Support for 1-4096 dimensional vectors
- **Distance Metrics**: Cosine similarity and Euclidean distance
- **Metadata**: Filterable and non-filterable metadata support
- **Validation**: Comprehensive input validation and error handling
- **Type Safety**: Full TypeScript coverage with strict typing
