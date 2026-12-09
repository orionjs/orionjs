// Schedules events the way an Orionjs app does (`job.schedule()`), for Rust to run them. Run
// with MONGO_URL. Without workers: only the name and partitions `startWorkers` would set.
import {createEventJob} from '../../../../packages/dogs/dist/index.js'

const fromJs = createEventJob({resolve: async () => {}})
fromJs.jobName = 'fromJs'
fromJs.nPartitions = 2

const at = new Date('2025-01-01T00:00:00.000Z')
await fromJs.schedule({params: {at, count: 1, ratio: 1.5, tags: ['a']}, uniqueIdentifier: 'js-1'})
const result = await fromJs.scheduleJobs([
  {params: {at, count: 2, ratio: 2.5, tags: []}},
  {params: {at, count: 3, ratio: 3.5, tags: ['b', 'c']}, priority: 10},
])
console.log(`RESULT ${JSON.stringify(result)}`)
process.exit(0)
