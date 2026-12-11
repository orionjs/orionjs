# @orion-js/pulse

Pulse stores events, group subscriptions and delivery attempts in MongoDB. It runs in an Orion application or a standalone TypeScript process. Install `bun add @orion-js/pulse mongodb@6` and set `MONGO_URL` to a disposable database, including the database name.

## See a message arrive

Save this example as `pulse-demo.ts` and run it in a fresh database without other consumers in the `search` group. The receiver starts first. The program waits for its own event and then shuts down.

```typescript
import {connect} from '@orion-js/pulse'

type Events = {'item.saved': {itemId: string}}
const connectionString = process.env.MONGO_URL
if (!connectionString) throw new Error('Set MONGO_URL')

const pulse = connect<Events>({connectionString, consumerGroup: 'search'})
try {
  await pulse.awaitConnection()
  const seen = new Set<string>()
  const subscription = await pulse.subscribe('item.saved', event => {
    seen.add(event.id)
    console.log(event.data.itemId, event.attempt)
  })
  const sent = await pulse.publish({topic: 'item.saved', data: {itemId: 'a1'}})
  const deadline = Date.now() + 15_000
  while (!seen.has(sent.id)) {
    if (Date.now() > deadline) throw new Error('Delivery timed out')
    await new Promise(resolve => setTimeout(resolve, 100))
  }
  await subscription.unsubscribe()
} finally {
  await pulse.close()
}
```

Run `bun pulse-demo.ts`. On the first delivery the handler prints `a1 1`. A timeout means this process never observed the published ID. Check whether another replica in the same group handled the event.

## Choose the group before shipping

Search and analytics need different copies of each update. Use `search` for all search replicas and `analytics` for all analytics replicas. A new group starts with its own cursor. Adding a process to an existing group shares its deliveries.

## Process a batch

A batch receiver needs a replica set or sharded cluster. MongoDB commits the delivery and cursor advancement in one transaction. Use this example in a different group so that search and reporting process their own copies.

```typescript
import {connect} from '@orion-js/pulse'

export async function reports(connectionString: string) {
  const pulse = connect<{'item.saved': {itemId: string}}>({
    connectionString, consumerGroup: 'reports',
  })
  await pulse.subscribeBatch('item.saved', async events => {
    console.log(events.map(event => event.data.itemId))
  }, {batchSize: 50, maxConcurrency: 2})
  return pulse
}
```

`batchSize` is an upper bound. A handler can receive fewer items. Failure retries the batch as one unit. Protect against reapplying individual changes after a partial write.

## Change a running subscription

| Change | How to apply it |
| --- | --- |
| Start a new group from retained events | Set `offsetReset: 'earliest'` before its first subscription |
| Change retry policy or batch settings | Increase `configVersion` across deployments |
| Limit a busy instance | Lower `maxConcurrency` locally or adjust `workerCount` |
| Avoid another attempt after a failure | Set `delivery: 'at-most-once'` and omit `maxRetries` or set it to zero |

Equal versions with different persisted settings fail. A process using a lower version adopts the newer stored settings. To reverse a policy, publish the desired settings with a higher version. A version bump preserves the existing cursor.

Use `pulse.getSubscriptions()` to inspect local settings. `unsubscribe()` removes a local receiver. It leaves the group's durable progress in MongoDB. Await `pulse.close()` to drain the process.

## Locate the failure

| Last completed step | What another replica can observe |
| --- | --- |
| Event stored | The discovery leader can read it while it remains in retention. |
| Delivery created | An available worker can claim the queued work. |
| Attempt claimed | The worker holds a lease. After expiry, maintenance applies the retry policy. |
| External update committed | The effect may already exist even if the delivery still looks active. |
| Acknowledgement committed | The delivery has a terminal outcome or a scheduled retry. |

Pulse orders discovery by a server-assigned timestamp with an event ID tie breaker. Single receivers create deliveries before advancing the cursor. Batch receivers commit both steps in one transaction. Concurrent handlers can finish out of order.

## Choose the failure policy

With `at-least-once`, a failed attempt can run again. The default allows three retries after the first attempt, with initial delays of one, two and four seconds. With `at-most-once`, a started attempt is never retried. A crash can then leave work incomplete.

Use `event.id` as a deduplication key for reprocessing the same event. If a producer might publish twice, use an application identifier such as `itemId` plus revision. For a database effect, store the processed key and change together. For an external API, use its idempotency mechanism when available.

## Understand lease loss

One replica holds the discovery lease for a group and topic. A separate execution lease covers each active delivery. Heartbeats renew the execution lease roughly every third of `lockTimeoutMs`. A completion update checks the delivery ID and lock token. A stale worker cannot acknowledge a newer worker's attempt. It may still have affected an external system.

When you see `PulseLockLostError`, check database latency and event-loop stalls against the lock window. Review the current attempt and outcome before replaying work. Delivery history retains a bounded window of ten completed attempts. Successful deliveries behind the cursor can disappear during cleanup.

## Check retention before replay

Inspect events, subscriptions and deliveries under the same [collection prefix](https://orionrs.dev/v4/overview/other-modules/pulse/api-reference). A cursor past a missing delivery may mean successful cleanup. A terminal error requires an application recovery decision. Correct the cause, verify any partial effects and replay only the affected work. Republishing to the original topic can reach every group.

## Connection and subscription defaults

| Option | Type | Default | Description |
| --- | --- | --- | --- |
| `connectionString` | `string` | Required | MongoDB connection string. |
| `consumerGroup` | `string` | Required | Stable identity shared by replicas performing the same work. |
| `databaseName` | `string` | Database in URI | MongoDB database. Startup fails if neither source provides it. |
| `collectionPrefix` | `string` | `orionjs.pulse` | Prefix for Pulse collections. |
| `eventRetentionMs` | `number \| null` | 7 days | Retention written on new events. Set `null` to keep them indefinitely. |
| `historyRetentionMs` | `number \| null` | 7 days | Retention applied to a delivery and all its completed attempts once the delivery is terminal. |
| `pollIntervalMs` | `number` | `3000` | Idle interval for event discovery and work acquisition. |
| `workerCount` | `number` | `4` | Maximum concurrent handler executions in this process. |
| `maxPoolSize` | `number` | `1` | Maximum MongoDB application connections per server for this Pulse client. |
| `maxIdleTimeMS` | `number` | `30000` | Close idle application connections after this duration. Zero disables expiry. |
| `lockTimeoutMs` | `number` | `30000` | Attempt lease duration. Heartbeats renew active leases. |
| `discoveryLockTimeoutMs` | `number` | `10000` | Discovery-leader lease duration. Controls replica failover independently from handler locks. |
| `onError` | `(error: Error) => void` | `console.error` | Internal coordinator and worker error reporter. |

Pulse polls MongoDB. Remove the obsolete `changeStreams` field even when its value is disabled. A handler can run concurrently with other handlers because it does not hold a pool socket while processing data. MongoDB topology monitoring uses additional connections.

## Subscription options

| Option | Type | Default | Description |
| --- | --- | --- | --- |
| `configVersion` | `number` | `0` | Non-negative integer for persisted settings. Higher versions win. |
| `offsetReset` | `'latest' \| 'earliest'` | `latest` | Starting point when the durable subscription is first created. |
| `delivery` | `'at-least-once' \| 'at-most-once'` | `at-least-once` | Retry semantics. |
| `maxRetries` | `number` | `3` | Retries after the initial attempt. Omit or set to zero with at-most-once delivery. |
| `retryDelayMs` | `number` | `1000` | Delay before the first retry. |
| `retryBackoffMultiplier` | `number` | `2` | Multiplier applied after each failed attempt. |
| `maxConcurrency` | `number` | `workerCount` | Local concurrent handlers for this topic. |

A handler receives the published fields plus `consumerGroup` and a one-based `attempt`. A batch receives an ordered array and consumes one worker slot. A partially filled batch can run immediately. See [consumer configuration](https://orionrs.dev/v4/overview/other-modules/pulse/consuming) for version changes and [recovery](https://orionrs.dev/v4/overview/other-modules/pulse/reliability) for retry behavior.

A URI without a database name requires `databaseName` in the connection options. The discovery leader removes successful deliveries after the cursor passes them. MongoDB TTL indexes expire retained events and terminal deliveries. Set the relevant retention option to `null` to disable its TTL.

For a mixed deployment, see [Pulse in Rust](https://orionrs.dev/async/pulse).
