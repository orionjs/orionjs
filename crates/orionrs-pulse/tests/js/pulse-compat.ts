// Drives the JS Pulse package (packages/pulse/dist) for the Rust compatibility tests.
//   publish <url> <database> <group> <topic> <count>
//   consume <url> <database> <group> <topic> <count> [batch]   prints the received events
//   consume-for <url> <database> <group> <topic> <ms>          prints the received event ids
import {connect} from '../../../../packages/pulse/dist/index.js'

const [mode, connectionString, databaseName, consumerGroup, topic, amount, receiver] =
  process.argv.slice(2)

const pulse = connect({
  connectionString,
  databaseName,
  consumerGroup,
  pollIntervalMs: 20,
  lockTimeoutMs: 1000,
  discoveryLockTimeoutMs: 500,
})
await pulse.awaitConnection()

if (mode === 'publish') {
  const ids: string[] = []
  for (let index = 0; index < Number(amount); index++) {
    const event = await pulse.publish({
      topic,
      data: {params: {index, at: new Date(Date.UTC(2026, 0, 2, 3, 4, 5, index)), tags: ['a', 'b']}},
      headers: {source: 'js'},
    })
    ids.push(event.id)
  }
  console.log(JSON.stringify(ids))
}

if (mode === 'consume') {
  const received: unknown[] = []
  const record = (event: any) =>
    received.push({
      id: event.id,
      attempt: event.attempt,
      publisher: event.publisher,
      headers: event.headers,
      index: event.data.params.index,
      at: event.data.params.at instanceof Date ? event.data.params.at.toISOString() : null,
    })
  const options = {offsetReset: 'earliest' as const}
  if (receiver === 'batch') {
    await pulse.subscribeBatch(topic, events => void events.map(record), {
      ...options,
      batchSize: 100,
    })
  } else {
    await pulse.subscribe(topic, record, options)
  }
  const deadline = Date.now() + 15_000
  while (received.length < Number(amount) && Date.now() < deadline) {
    await new Promise(resolve => setTimeout(resolve, 20))
  }
  console.log(JSON.stringify(received))
}

if (mode === 'consume-for') {
  const ids: string[] = []
  await pulse.subscribe(topic, async event => {
    await new Promise(resolve => setTimeout(resolve, 5))
    ids.push(event.id)
  })
  console.error('subscribed')
  await new Promise(resolve => setTimeout(resolve, Number(amount)))
  await pulse.close()
  console.log(JSON.stringify(ids))
}

await pulse.close()
process.exit(0)
