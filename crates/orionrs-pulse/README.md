# orionrs-pulse

Publish events to MongoDB and deliver them to durable consumer groups. Rust and `@orion-js/pulse` workers share the same collections, leases and delivery states.

Connect with a database and a stable group name. Subscribe before publishing your first test event because a new group starts at the latest event by default. Replicas in one group share the work. Use separate groups when search and analytics each need a copy.

A successful publish confirms storage. Consumers run independently and can retry after a crash. Use the event ID to make repeated deliveries safe. Call `close().await` to drain work during shutdown.

[Publish and consume in Rust](https://orionrs.dev/async/pulse) · [TypeScript API](https://orionrs.dev/v4/overview/other-modules/pulse/api-reference)
