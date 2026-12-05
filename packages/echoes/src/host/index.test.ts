import {afterEach, expect, it} from 'bun:test'
import {getHostRegistry} from '@orion-js/helpers'
import {BSON, MongoClient} from 'mongodb'
import {MongoMemoryServer} from 'mongodb-memory-server'
import {createEchoBatchEvent, createEchoEvent, createEchoRequest} from '../echo'
import publish from '../publish'
import startService, {stopService} from '../startService'

const previousHost = process.env.ORION_HOST

afterEach(async () => {
  await stopService()
  if (previousHost === undefined) delete process.env.ORION_HOST
  else process.env.ORION_HOST = previousHost
})

function createEchoes(received: unknown[]) {
  return {
    'order.created': createEchoEvent({
      configVersion: 2,
      attemptsBeforeDeadLetter: 5,
      async resolve(params: any, context) {
        if (params.fail) throw new Error(`Failed ${params.orderId}`)
        received.push({params, context})
      },
    }),
    'invoice.created': createEchoBatchEvent({
      batchSize: 50,
      maxConcurrency: 2,
      async resolveBatch(events) {
        received.push(events.map(event => event.params))
      },
    }),
    getOrder: createEchoRequest({
      async resolve() {
        return {}
      },
    }),
  }
}

function getHostService() {
  return getHostRegistry().services.get('echoes')
}

it('registers the echoes host service and only publishes in worker mode', async () => {
  process.env.ORION_HOST = 'rust'
  const mongo = await MongoMemoryServer.create()
  const received: unknown[] = []
  try {
    await startService({
      echoes: createEchoes(received),
      requests: {key: 'secret', handlerPath: '/echoes', registerHandler() {}},
      events: {
        pulse: {
          connectionString: mongo.getUri('echoes'),
          consumerGroup: 'billing',
          collectionPrefix: 'custom.pulse',
          subscription: {retryDelayMs: 50},
        },
      },
    })

    expect(getHostService().manifest()).toEqual({
      handlerPath: '/echoes',
      requests: ['getOrder'],
      events: [
        {
          topic: 'order.created',
          receiverMode: 'single',
          batchSize: 1,
          configVersion: 2,
          maxConcurrency: undefined,
          attemptsBeforeDeadLetter: 5,
        },
        {
          topic: 'invoice.created',
          receiverMode: 'batch',
          batchSize: 50,
          configVersion: undefined,
          maxConcurrency: 2,
          attemptsBeforeDeadLetter: undefined,
        },
      ],
      pulse: {
        consumerGroup: 'billing',
        collectionPrefix: 'custom.pulse',
        subscription: {retryDelayMs: 50},
      },
    })
    expect(JSON.stringify(getHostService().manifest())).not.toContain('mongodb://')

    const published = await publish({topic: 'order.created', params: {orderId: '1'}})
    expect(published.id).toBeString()

    const client = await MongoClient.connect(mongo.getUri('echoes'))
    const subscriptions = await client
      .db('echoes')
      .collection('custom.pulse.subscriptions')
      .countDocuments()
    await client.close()
    expect(subscriptions).toBe(0)
  } finally {
    await stopService()
    await mongo.stop()
  }
}, 20_000)

function toHostEvent(topic: string, params: unknown, id = 'event-1') {
  const event = {
    id,
    topic,
    data: {params},
    publisher: 'orders',
    createdAt: new Date('2026-01-02T03:04:05.006Z'),
    consumerGroup: 'billing',
    attempt: 2,
  }
  return Buffer.from(BSON.serialize(event)).toString('base64')
}

it('delivers events sent by the Rust host and returns handler errors', async () => {
  process.env.ORION_HOST = 'rust'
  const received: any[] = []
  await startService({echoes: createEchoes(received)})
  const deliver = getHostService().actions.deliver

  const date = new Date('2026-05-06T07:08:09.010Z')
  expect(
    await deliver({topic: 'order.created', events: [toHostEvent('order.created', {date})]}),
  ).toEqual({ok: true})
  expect(received[0].params).toEqual({date})
  expect(received[0].context).toMatchObject({
    eventId: 'event-1',
    topic: 'order.created',
    publisher: 'orders',
    attempt: 2,
    createdAt: new Date('2026-01-02T03:04:05.006Z'),
  })

  const failed = (await deliver({
    topic: 'order.created',
    events: [toHostEvent('order.created', {fail: true, orderId: '7'})],
  })) as any
  expect(failed.ok).toBe(false)
  expect(failed.error).toMatchObject({name: 'Error', message: 'Failed 7'})
  expect(failed.error.stack).toContain('Failed 7')

  await deliver({
    topic: 'invoice.created',
    events: [toHostEvent('invoice.created', {n: 1}, 'a'), toHostEvent('invoice.created', {n: 2})],
  })
  expect(received[1]).toEqual([{n: 1}, {n: 2}])

  const big = BSON.Long.fromString('9007199254740993')
  await deliver({
    topic: 'order.created',
    events: [toHostEvent('order.created', {big, small: BSON.Long.fromNumber(5), $literal: 1})],
  })
  expect(received[2].params.big.toString()).toBe('9007199254740993')
  expect(received[2].params.small).toBe(5)
  expect(received[2].params.$literal).toBe(1)

  const unknown = (await deliver({topic: 'nope', events: [toHostEvent('nope', {})]})) as any
  expect(unknown).toEqual({
    ok: false,
    notStarted: true,
    error: {name: 'Error', message: 'Echoes: no event echo handles the topic "nope"'},
  })
  const request = (await deliver({topic: 'getOrder', events: [toHostEvent('getOrder', {})]})) as any
  expect(request.notStarted).toBe(true)
})
