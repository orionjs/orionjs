import {beforeAll, describe, expect, it} from 'vitest'

// Each test file runs in its own process, so these limits only apply here.
// They must be set before the addon loads (Rust reads them once).
process.env.ORION_NATIVE_FRAME_BYTES = String(64 * 1024)
process.env.ORION_NATIVE_MAX_BYTES = String(1024 * 1024)
process.env.ORION_NATIVE_MAX_INFLIGHT_BYTES = String(2 * 1024 * 1024)
process.env.ORION_NATIVE_MAX_IN_FLIGHT = '2'
process.env.ORION_NATIVE_MAX_BUFFERS = '10'

let bindings: typeof import('./fixture/bindings/misc')
let orders: typeof import('./fixture/bindings/orders')

beforeAll(async () => {
  bindings = await import('./fixture/bindings/misc')
  orders = await import('./fixture/bindings/orders')
})

describe('limits', () => {
  it('fails fast when too many calls are in flight across libraries, then recovers', async () => {
    const running = [bindings.sleepMs(100), bindings.sleepMs(100)]

    await expect(orders.priceOrders([], 0)).rejects.toMatchObject({code: 'native/overloaded'})
    await expect(bindings.add(1, 1)).rejects.toMatchObject({code: 'native/overloaded'})
    await Promise.all(running)
    expect(await bindings.add(1, 1)).toBe(2)
  })

  it('rejects inputs above ORION_NATIVE_MAX_BYTES, then recovers', async () => {
    const inputItems = Array.from({length: 200_000}, (_, a) => ({a}))

    await expect(bindings.echoTiny(inputItems)).rejects.toMatchObject({
      code: 'native/payloadTooLarge',
    })
    expect(await bindings.echoTiny([{a: 1}])).toEqual([{a: 1}])
  })

  it('rejects outputs above ORION_NATIVE_MAX_BYTES, then recovers', async () => {
    await expect(bindings.makeBytes(2 * 1024 * 1024)).rejects.toMatchObject({
      code: 'native/payloadTooLarge',
    })
    expect((await bindings.makeBytes(10)).length).toBe(10)
  })

  it('rejects calls with too many raw buffers', async () => {
    const inputDocs = Array.from({length: 11}, () => Buffer.alloc(5))

    await expect(orders.summarize(inputDocs)).rejects.toMatchObject({
      code: 'native/payloadTooLarge',
    })
  })
})
