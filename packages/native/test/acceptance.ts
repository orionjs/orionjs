/**
 * Acceptance benchmark for the v1 guarantee: event-loop delay while large
 * payloads cross the bridge. Run on both runtimes:
 *
 *   node --expose-gc --import tsx test/acceptance.ts
 *   bun test/acceptance.ts
 *
 * Gate: p99 < 10 ms and max < 20 ms for every scenario. On Node, pauses
 * reported by the GC observer are shown separately ("incl. GC").
 */
import {BSON} from 'bson'
import writeFixtureBindings from './globalSetup'

process.env.ORION_NATIVE_ADDON_PATH = new URL('./fixture/fixture.node', import.meta.url).pathname
writeFixtureBindings()
const {echoTiny} = await import('./fixture/bindings/misc')
const native = {...(await import('./fixture/bindings/orders')), echoTiny}

const RUNS = 5
const GATE = {p99: 10, max: 20}

function makeOrder(index: number, lineCount: number) {
  const lines = Array.from({length: lineCount}, (_, i) => ({
    sku: `sku-${i}`,
    qty: 1 + (i % 3),
    price: 9.99,
  }))
  return {
    _id: `ord-${index}`,
    createdAt: new Date(1_700_000_000_000 + index),
    updatedAt: index % 2 ? new Date(1_700_000_100_000 + index) : undefined,
    discount: index % 3 ? undefined : 2,
    total: index * 1.5,
    lines,
    tags: ['web', 'priority'],
  }
}

function forceGc() {
  const bun = (globalThis as any).Bun
  if (bun) return bun.gc(true)
  ;(globalThis as any).gc?.()
}

interface GcSpan {
  start: number
  end: number
}

/** Node reports GC pauses; Bun does not, so there everything counts. */
async function observeGc(): Promise<{spans: GcSpan[]; stop: () => void}> {
  const spans: GcSpan[] = []
  if ((globalThis as any).Bun) return {spans, stop: () => {}}
  const {PerformanceObserver} = await import('node:perf_hooks')
  const observer = new PerformanceObserver(list => {
    for (const entry of list.getEntries()) {
      spans.push({start: entry.startTime, end: entry.startTime + entry.duration})
    }
  })
  observer.observe({entryTypes: ['gc']})
  return {spans, stop: () => observer.disconnect()}
}

function gcOverlap(spans: GcSpan[], start: number, end: number): number {
  let total = 0
  for (const span of spans)
    total += Math.max(0, Math.min(end, span.end) - Math.max(start, span.start))
  return total
}

const MIN_DURATION_MS = 300

/**
 * Measures how late a 1 ms timer fires while `work` runs back to back for at
 * least MIN_DURATION_MS, so p99 has enough samples even for short calls.
 */
async function measureDelay(work: () => Promise<unknown>) {
  const gc = await observeGc()
  const turns: {start: number; end: number}[] = []
  let running = true
  let last = performance.now()
  const tick = () => {
    const now = performance.now()
    turns.push({start: last, end: now})
    last = now
    if (running) setTimeout(tick, 1)
  }
  setTimeout(tick, 1)
  const start = performance.now()
  let calls = 0
  while (calls === 0 || performance.now() - start < MIN_DURATION_MS) {
    await work()
    calls++
  }
  const perCall = (performance.now() - start) / calls
  running = false
  await new Promise(resolve => setTimeout(resolve, 5))
  gc.stop()
  const raw = turns.map(turn => Math.max(0, turn.end - turn.start - 1))
  const withoutGc = turns.map(turn =>
    Math.max(0, turn.end - turn.start - 1 - gcOverlap(gc.spans, turn.start, turn.end)),
  )
  const percentile = (list: number[], p: number) =>
    [...list].sort((a, b) => a - b)[Math.floor(list.length * p)] ?? 0
  return {
    p99: percentile(withoutGc, 0.99),
    max: Math.max(...withoutGc),
    rawMax: Math.max(...raw),
    total: perCall,
  }
}

async function scenario(name: string, work: () => Promise<unknown>) {
  await work()
  const results = []
  for (let run = 0; run < RUNS; run++) {
    forceGc()
    results.push(await measureDelay(work))
  }
  const median = (key: 'total') =>
    results.map(r => r[key]).sort((a, b) => a - b)[Math.floor(RUNS / 2)]
  const worst = (key: 'p99' | 'max' | 'rawMax') => Math.max(...results.map(r => r[key]))
  const passed = worst('p99') < GATE.p99 && worst('max') < GATE.max
  console.log(
    `${passed ? 'PASS' : 'FAIL'}  ${name.padEnd(44)} p99 ${worst('p99').toFixed(1).padStart(5)} ms` +
      `  max ${worst('max').toFixed(1).padStart(5)} ms  (incl. GC ${worst('rawMax').toFixed(1)})` +
      `  per call ${median('total').toFixed(0).padStart(4)} ms`,
  )
  return passed
}

const runtime = (globalThis as any).Bun
  ? `bun ${(globalThis as any).Bun.version}`
  : `node ${process.version}`
console.log(
  `orion-native acceptance on ${runtime}, ${RUNS} runs each, gate p99 < ${GATE.p99} ms, max < ${GATE.max} ms\n`,
)

const standard = Array.from({length: 100_000}, (_, i) => makeOrder(i, 3))
const tiny = Array.from({length: 60_000}, (_, a) => ({a}))
const mixed = Array.from({length: 20_000}, (_, i) => makeOrder(i, i % 2 ? 100 : 2))
const lightThenHeavy = [
  ...Array.from({length: 20_000}, (_, i) => makeOrder(i, 1)),
  ...Array.from({length: 5_000}, (_, i) => makeOrder(i, 150)),
]
const rawDocs = standard.map(order => BSON.serialize(order))

const outcomes = [
  await scenario('100k orders: Vec<Order> param + return', () => native.echoOrders(standard)),
  await scenario('100k orders: RawBsonList', () => native.summarize(rawDocs)),
  await scenario('60k tiny structs: Vec return', () => native.echoTiny(tiny)),
  await scenario('20k mixed-size orders (2 / 100 lines)', () => native.echoOrders(mixed)),
  await scenario('25k light-then-heavy orders (1 / 150 lines)', () =>
    native.echoOrders(lightThenHeavy),
  ),
]

console.log('\nFunctional: nested {orders} in a plain param is accepted (one warning expected):')
const counted = await native.countBatch({orders: standard.slice(0, 50_000)})
console.log(`  countBatch -> ${counted}`)

const failed = outcomes.filter(passed => !passed).length
console.log(failed ? `\n${failed} scenario(s) failed the gate` : '\nAll scenarios passed the gate')
process.exit(failed ? 1 : 0)
