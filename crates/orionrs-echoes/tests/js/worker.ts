// An Orionjs app with echoes, run as the worker of the Rust host (ORION_HOST=rust) in
// node_worker.rs. `js.ping` answers with a `js.pong` event, `js.fail` always throws.
import {
  createEchoEvent,
  createEchoRequest,
  publish,
  startService,
} from '../../../../packages/echoes/dist/index.js'
import {express, getApp, startServer} from '../../../../packages/http/dist/index.js'

await startService({
  echoes: {
    'js.ping': createEchoEvent({
      async resolve(params: any, context: any) {
        await publish({
          topic: 'js.pong',
          params: {...params, attempt: context.attempt, isDate: params.at instanceof Date},
        })
      },
    }),
    'js.fail': createEchoEvent({
      attemptsBeforeDeadLetter: 0,
      async resolve() {
        throw new Error('JS handler failed')
      },
    }),
    jsGreet: createEchoRequest({
      async resolve(params: any) {
        return {message: `Hello ${params.name} from JS`, at: params.at}
      },
    }),
  },
  requests: {
    key: 'test-secret',
    registerHandler(definition) {
      getApp().post(
        definition.path,
        express.json({limit: definition.bodyLimit}),
        async (req: any, res: any) => {
          res.json(await definition.handle(req.body))
        },
      )
    },
  },
  events: {
    pulse: {
      connectionString: process.env.TEST_MONGO_URL as string,
      consumerGroup: 'worker',
      pollIntervalMs: 20,
    },
  },
})
startServer()
