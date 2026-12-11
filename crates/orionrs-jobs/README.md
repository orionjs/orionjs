# orionrs-jobs

Schedule one-off and recurrent work in MongoDB. Workers share the job records and claim protocol used by `@orion-js/dogs`. Keep job names, serialized parameters and partition counts consistent across Rust and Node.

Register an `EventJob` or `RecurrentJob` on `Jobs`. Take a `Scheduler` from the pool to enqueue work from a route. Use a stable identifier to avoid scheduling the same pending work twice. A retry can repeat an external write, so the handler still needs to tolerate duplicates.

`Migrations` uses the `orionjs.migrations` ledger shared with `@orion-js/migrations`. Keep successful migration names stable during a rollout.

[Scheduling, retries and migrations](https://orionrs.dev/async/jobs) · [Run workers alongside Node](https://orionrs.dev/guides/migrating-from-v4)
