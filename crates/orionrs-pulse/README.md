# orionrs-pulse

A Rust port of `@orion-js/pulse`: distributed, recoverable pub/sub backed by MongoDB. It uses the same collections, documents, leases and delivery states as the JS package, so JS and Rust publishers and consumers can run side by side, even in the same consumer group.

See the [Orion v5 guide](https://www.orionjs.com/guides/v5).
