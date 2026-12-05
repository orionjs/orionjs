// A v4 worker (not in Rust host mode) running events that Rust scheduled, as in a rolling
// deploy. Prints what it ran. Run with MONGO_URL.
import {createEventJob, startWorkers} from '../../../../packages/dogs/dist/index.js'

const expected = Number(process.argv[2])
const seen: unknown[] = []
let done: () => void
const finished = new Promise<void>(resolve => {
  done = resolve
})

const fromRust = createEventJob({
  resolve: async (params: any) => {
    seen.push({isDate: params.at instanceof Date, count: params.count})
    if (seen.length === expected) done()
    return {ok: true}
  },
})
const instance = startWorkers({jobs: {fromRust}, pollInterval: 20})
await Promise.race([finished, new Promise(resolve => setTimeout(resolve, 10_000))])
await instance.stop()
await new Promise(resolve => setTimeout(resolve, 200))
console.log(`RESULT ${JSON.stringify(seen)}`)
process.exit(0)
