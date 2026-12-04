import {BSON} from 'bson'
import {describe, expect, it} from 'vitest'
import {
  add,
  checksum,
  echoOptional,
  explode,
  failUser,
  firstOrder,
  MiscService,
  makeBytes,
  echoOrders as miscEchoOrders,
} from './fixture/bindings/misc'
import {
  echoOrders,
  type Order,
  OrdersService,
  priceOrders,
  summarize,
} from './fixture/bindings/orders'

function makeOrder(index: number): Order {
  return {
    _id: `ord-${index}`,
    createdAt: new Date(1_700_000_000_123 + index),
    total: 0,
    lines: [
      {sku: 'a', qty: 2, price: 10.5},
      {sku: 'b', qty: 1, price: 3},
    ],
    tags: ['x'],
  }
}

describe('calls', () => {
  it('returns a promise for packed params', async () => {
    const actual = add(1, 2)

    expect(actual).toBeInstanceOf(Promise)
    expect(await actual).toBe(3)
  })

  it('roundtrips models with dates, optionals and _id', async () => {
    const inputOrder = {...makeOrder(1), discount: null, updatedAt: undefined}

    const [actual] = await priceOrders([inputOrder], 0.19)

    expect(actual._id).toBe('ord-1')
    expect(actual.createdAt).toBeInstanceOf(Date)
    expect(actual.createdAt.getTime()).toBe(1_700_000_000_124)
    expect(actual.total).toBeCloseTo(24 * 1.19)
    expect('discount' in actual).toBe(false)
    expect('updatedAt' in actual).toBe(false)
  })

  it('maps None to null and keeps values', async () => {
    expect(await echoOptional(undefined)).toBeNull()
    expect(await echoOptional(null)).toBeNull()
    expect(await echoOptional(2.5)).toBe(2.5)
  })

  it('roundtrips 20k orders through multiple frames', async () => {
    const inputOrders = Array.from({length: 20_000}, (_, i) => makeOrder(i))

    const actual = await echoOrders(inputOrders)

    expect(actual).toEqual(inputOrders)
  })

  it('decodes raw BSON from Mongo', async () => {
    const inputDocs = [makeOrder(1), {...makeOrder(2), total: 5}].map(doc => BSON.serialize(doc))

    const actual = await summarize(inputDocs)

    expect(actual).toEqual({count: 2, total: 5, latestAt: new Date(1_700_000_000_125)})
  })

  it('passes bytes through', async () => {
    const inputBytes = Buffer.from('hello')
    const expectedChecksum = [...inputBytes].reduce(
      (sum, byte) => (Math.imul(sum, 31) + byte) >>> 0,
      0,
    )

    expect(await checksum(inputBytes)).toBe(expectedChecksum)
    expect(await makeBytes(10)).toEqual(Buffer.alloc(10, 7))
  })
})

describe('libraries', () => {
  it('generates one service per library', async () => {
    const actual = await new OrdersService().priceOrders([makeOrder(1)], 0)

    expect(actual[0].total).toBe(24)
    expect(await new MiscService().add(1, 1)).toBe(2)
  })

  it('uses models from another library', async () => {
    const inputOrders = [makeOrder(1), makeOrder(2)]

    expect(await firstOrder(inputOrders)).toEqual(inputOrders[0])
    expect(await firstOrder([])).toBeNull()
  })

  it('keeps same-named exports apart per library', async () => {
    expect(await miscEchoOrders(3)).toBe(3)
    expect(await echoOrders([makeOrder(1)])).toEqual([makeOrder(1)])
  })
})

describe('errors', () => {
  it('maps NativeError::validation to ValidationError', async () => {
    const actual = priceOrders([], -1)

    await expect(actual).rejects.toMatchObject({
      isValidationError: true,
      validationErrors: {rate: 'mustBePositive'},
    })
  })

  it('reports decode errors with the field path', async () => {
    const inputOrder = makeOrder(1) as any
    inputOrder.lines[1].qty = 'two'

    const actual = priceOrders([inputOrder], 0.19)

    await expect(actual).rejects.toMatchObject({isValidationError: true})
    await actual.catch(error => {
      expect(Object.keys(error.validationErrors)).toEqual(['orders.0.lines.1.qty'])
    })
  })

  it('maps NativeError::user to UserError', async () => {
    await expect(failUser('outOfStock')).rejects.toMatchObject({
      isUserError: true,
      code: 'outOfStock',
    })
  })

  it('turns panics into rejected promises without crashing', async () => {
    await expect(explode()).rejects.toThrow(/boom/)
    expect(await add(2, 2)).toBe(4)
  })
})
