// The Orionjs app as a worker of the Rust host (started by the Rust tests with ORION_HOST=rust,
// ORION_HOST_SOCKET and MONGO_URL). Uses the built packages of this repo.
import {createEventJob, startWorkers} from '../../../../packages/dogs/dist/index.js'
import {startServer} from '../../../../packages/http/dist/index.js'
import {loadMigrations, MigrationService} from '../../../../packages/migrations/dist/index.js'

// Migrations call startWorkers themselves, with their own config (20 min lock, 1 worker).
@MigrationService({name: 'rustHostMigration', useMongoTransactions: false})
class RustHostMigration {
  async runMigration(context) {
    await context.extendLockTime(60_000)
  }
}
loadMigrations([RustHostMigration])

const nodeEcho = createEventJob({
  resolve: async (params: any, context) => ({
    isDate: params.at instanceof Date,
    at: params.at.toISOString(),
    count: params.count,
    tries: context.tries,
  }),
})

const nodeFail = createEventJob({
  maxTries: 2,
  resolve: async () => {
    throw new Error('js boom')
  },
  onError: async () => ({action: 'retry', runIn: 1}),
})

let maxTriesReached = 0
const nodeMaxTries = createEventJob({
  resolve: async () => ({maxTriesReached}),
})

startWorkers({
  jobs: {nodeEcho, nodeFail, nodeMaxTries},
  workersCount: 2,
  onMaxTriesReached: async () => {
    maxTriesReached++
    await nodeMaxTries.schedule({params: {}})
  },
})
startServer()
