import {expect, it} from 'bun:test'
import config from '../config'
import deserialize from '../echo/deserialize'
import request from './index'

it('request does not mutate params before sending them over HTTP', async () => {
  const order = {
    _id: 'order-id',
    update() {},
    website() {},
    items() {},
  }
  const params = {order}
  const methods = {
    update: order.update,
    website: order.website,
    items: order.items,
  }
  let serializedParams: string
  const previousRequests = config.requests
  config.requests = {
    key: 'secret',
    async makeRequest(options) {
      serializedParams = (options.data.body as any).serializedParams
      return {
        statusCode: 200,
        data: {result: '({ok:true})'},
      }
    },
  }

  try {
    const result = await request({
      method: 'orders.get',
      service: 'https://orders.example.com',
      params,
    })
    expect(result).toEqual({ok: true})
  } finally {
    config.requests = previousRequests
  }

  expect(order.update).toBe(methods.update)
  expect(order.website).toBe(methods.website)
  expect(order.items).toBe(methods.items)
  expect(params.order).toBe(order)

  const sentParams = deserialize(serializedParams)
  expect(sentParams.order._id).toBe('order-id')
  expect(sentParams.order.update).toBeUndefined()
  expect(sentParams.order.website).toBeUndefined()
  expect(sentParams.order.items).toBeUndefined()
})

async function requestWith(makeRequest: () => Promise<any>) {
  const previousRequests = config.requests
  config.requests = {key: 'secret', makeRequest}
  try {
    return await request({method: 'findUser', service: 'https://users.example.com', params: {}})
  } finally {
    config.requests = previousRequests
  }
}

it('request tells errors the service answered apart from network errors', async () => {
  const answered = requestWith(async () => ({statusCode: 200, data: {error: 'database is down'}}))
  await expect(answered).rejects.toThrow(
    'Echoes request error calling https://users.example.com/findUser: database is down',
  )

  const unreachable = requestWith(async () => {
    throw new Error('connect ECONNREFUSED')
  })
  await expect(unreachable).rejects.toThrow(
    'Echoes request network error calling https://users.example.com/findUser: connect ECONNREFUSED',
  )

  const wrongStatus = requestWith(async () => ({statusCode: 500, data: {}}))
  await expect(wrongStatus).rejects.toThrow(
    'Echoes request network error calling https://users.example.com/findUser: Wrong status code 500',
  )
})
