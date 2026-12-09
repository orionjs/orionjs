# orionrs-jobs

Scheduled and event jobs for orionrs, a port of `@orion-js/dogs`. It claims jobs from the same MongoDB collections with the same protocol, so Node workers and Rust services can share them, and jobs scheduled from JS run in Rust. `Migrations` runs migrations like `@orion-js/migrations`, with the same job and `orionjs.migrations` ledger.

See the [Orion v5 guide](https://www.orionjs.com/guides/v5).
