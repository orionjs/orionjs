// A standalone Orionjs echoes requests receiver for requester_js.rs: prints its port, then
// answers like any JS service, including its errors.
import {createServer} from 'node:http'
import {
  createEchoRequest,
  EchoesValidationError,
  startService,
} from '../../../../packages/echoes/src/index'
import {PermissionsError, UserError} from '../../../../packages/helpers/src/index'

const server = createServer()

await startService({
  echoes: {
    jsGreet: createEchoRequest({
      async resolve(params: any) {
        return {
          message: `Hello ${params.name} from JS`,
          at: params.at,
          isDate: params.at instanceof Date,
        }
      },
    }),
    jsNothing: createEchoRequest({
      async resolve() {
        return undefined
      },
    }),
    jsFail: createEchoRequest({
      async resolve(params: any) {
        if (params.kind === 'user') throw new UserError('notFound', 'User was not found', {id: 1})
        if (params.kind === 'validation') {
          throw new EchoesValidationError({userId: 'required'}, {userId: 'User', other: 'Other'})
        }
        if (params.kind === 'permissions') throw new PermissionsError('users.read')
        throw new Error('JS crashed')
      },
    }),
  },
  requests: {
    key: 'test-secret',
    registerHandler(definition) {
      server.on('request', async (request, response) => {
        const chunks: Buffer[] = []
        for await (const chunk of request) chunks.push(Buffer.from(chunk))
        const body = JSON.parse(Buffer.concat(chunks).toString('utf8'))
        const answer = request.url === definition.path ? await definition.handle(body) : {}
        response.writeHead(200, {'content-type': 'application/json'})
        response.end(JSON.stringify(answer))
      })
    },
  },
})

server.listen(0, '127.0.0.1', () => {
  const address = server.address()
  if (address && typeof address === 'object') console.log(address.port)
})
