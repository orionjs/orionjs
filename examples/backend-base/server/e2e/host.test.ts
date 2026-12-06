/**
 * End-to-end tests of the Rust host (server/) running the Orionjs app (app/) as its worker.
 *
 * Run with `bun run e2e` from examples/backend-base. Needs the local MongoDB replica set of
 * .env.local.yml; it uses its own database and drops it before and after.
 */
import {afterAll, beforeAll, describe, expect, it} from 'bun:test'
import {createHmac} from 'node:crypto'
import {mkdtempSync, readdirSync, readFileSync, writeFileSync} from 'node:fs'
import {tmpdir} from 'node:os'
import {join} from 'node:path'
import {type Subprocess, spawn} from 'bun'
import {type Db, MongoClient} from 'mongodb'
import serialize from 'serialize-javascript'

const APP_DIR = join(import.meta.dir, '../..')
const PORT = 3091
const BASE_URL = `http://127.0.0.1:${PORT}`
const DATABASE = 'orionrs_test_backend_e2e'
const MONGO_URL = `mongodb://localhost:3003/${DATABASE}`
const JWT_SECRET = 'e2e-jwt-secret'
const ECHOES_PASSWORD = 'e2e-echoes-password'

let host: Subprocess
let client: MongoClient
let db: Db

/** The local env file, pointing to the test database and port. */
function writeEnvFile(): string {
  const env = readFileSync(join(APP_DIR, '.env.local.yml'), 'utf8')
    .replace(/^ {2}mongo_url: .*$/m, `  mongo_url: '${MONGO_URL}'`)
    .replace(/^ {2}http_port: .*$/m, `  http_port: ${PORT}`)
    .replace(/^ {2}jwt_secret: .*$/m, `  jwt_secret: ${JWT_SECRET}`)
    .replace(/^ {2}echoes_password: .*$/m, `  echoes_password: ${ECHOES_PASSWORD}`)
  const path = join(mkdtempSync(join(tmpdir(), 'orion-e2e-')), 'env.yml')
  writeFileSync(path, env)
  return path
}

function getSecretKey(): string {
  const startScript = readFileSync(join(APP_DIR, 'start.sh'), 'utf8')
  return startScript.match(/ORION_ENV_SECRET_KEY=(\S+)/)[1]
}

async function waitFor<T>(check: () => Promise<T | undefined | null | false>, timeoutMs = 30_000) {
  const deadline = Date.now() + timeoutMs
  while (Date.now() < deadline) {
    const result = await check().catch(() => undefined)
    if (result) return result
    await Bun.sleep(200)
  }
  throw new Error('Timed out waiting for the condition')
}

function signJwt(claims: object): string {
  const encode = (value: object) => Buffer.from(JSON.stringify(value)).toString('base64url')
  const unsigned = `${encode({alg: 'HS256', typ: 'JWT'})}.${encode(claims)}`
  const signature = createHmac('sha256', JWT_SECRET).update(unsigned).digest('base64url')
  return `${unsigned}.${signature}`
}

/** An echoes request exactly as `request()` from @orion-js/echoes sends it. */
async function echoRequest(method: string, params: unknown, password = ECHOES_PASSWORD) {
  const body = {method, service: 'e2e', serializedParams: serialize(params), date: new Date()}
  const signature = createHmac('sha1', password).update('').digest('hex')
  const response = await fetch(`${BASE_URL}/echoes-services`, {
    method: 'POST',
    headers: {'content-type': 'application/json'},
    body: JSON.stringify({body, signature}),
  })
  expect(response.status).toBe(200)
  const data = (await response.json()) as {result?: string; error?: string; isUserError?: boolean}
  // biome-ignore lint/security/noGlobalEval: the echoes wire format is serialize-javascript
  return {...data, result: data.result ? eval(`(${data.result})`) : undefined}
}

beforeAll(async () => {
  client = await MongoClient.connect(`${MONGO_URL}?directConnection=true`)
  db = client.db(DATABASE)
  await db.dropDatabase()

  host = spawn(['./server/target/debug/server'], {
    cwd: APP_DIR,
    env: {
      ...process.env,
      ORION_ENV_FILE_PATH: writeEnvFile(),
      ORION_ENV_SECRET_KEY: getSecretKey(),
      RUST_LOG: 'warn',
    },
    stdout: 'inherit',
    stderr: 'inherit',
  })
  await waitFor(async () => (await fetch(`${BASE_URL}/health-check`)).ok, 60_000)
  // Event echoes deliver from the moment their subscription exists.
  await waitFor(() =>
    db.collection('orionjs.pulse.subscriptions').findOne({topic: 'example.created'}),
  )
}, 90_000)

afterAll(async () => {
  if (host && host.exitCode === null) {
    // SIGTERM so the host also stops the app, which runs in its own process group.
    host.kill('SIGTERM')
    await Promise.race([host.exited, Bun.sleep(20_000)])
    if (host.exitCode === null) host.kill('SIGKILL')
  }
  await db?.dropDatabase()
  await client?.close()
})

describe('HTTP', () => {
  it('runs Rust routes in Rust', async () => {
    const created = await fetch(`${BASE_URL}/examples`, {
      method: 'POST',
      headers: {'content-type': 'application/json'},
      body: JSON.stringify({name: 'From Rust'}),
    })
    const example = (await created.json()) as {_id: string; createdAt: string}
    expect(example._id).toMatch(/^ex-[0-9a-f-]{36}$/)

    const response = await fetch(`${BASE_URL}/example/${example._id}`)
    expect(response.status).toBe(200)
    expect(await response.json()).toMatchObject({_id: example._id, name: 'From Rust'})
  })

  it('answers Rust errors like @orion-js/http', async () => {
    const response = await fetch(`${BASE_URL}/example/ex-missing`)
    expect(response.status).toBe(400)
    expect(await response.json()).toEqual({error: 'notFound', message: 'Example not found'})
  })

  it('forwards everything else to the Orionjs app', async () => {
    const health = await fetch(`${BASE_URL}/health-check`)
    expect(await health.json()).toEqual({status: 'ok', message: 'yes'})

    const graphql = await fetch(`${BASE_URL}/graphql`, {
      method: 'POST',
      headers: {'content-type': 'application/json'},
      body: JSON.stringify({query: '{ __typename }'}),
    })
    expect(await graphql.json()).toEqual({data: {__typename: 'Query'}})
  })

  it('never forwards the host actions of the app', async () => {
    for (const prefix of ['__orion', '__ORION', '__Orion']) {
      for (const action of ['manifest', 'jobs.execute', 'echoes.deliver']) {
        const response = await fetch(`${BASE_URL}/${prefix}/host/${action}`, {
          method: 'POST',
          headers: {'content-type': 'application/json'},
          body: '{}',
        })
        expect(response.status).toBe(404)
      }
    }
  })

  it('forwards the methods a Rust path does not handle', async () => {
    // GET /example/:id is in Rust; other methods on that path still reach the app.
    const response = await fetch(`${BASE_URL}/example/ex-1`, {method: 'DELETE'})
    expect(response.status).toBe(404)
    expect(await response.text()).toContain('Cannot DELETE /example/ex-1')
  })

  it('authenticates JWTs', async () => {
    const missing = await fetch(`${BASE_URL}/rust/me`)
    expect(missing.status).toBe(401)

    const claims = {sub: 'user-1', exp: Math.floor(Date.now() / 1000) + 60}
    const response = await fetch(`${BASE_URL}/rust/me`, {
      headers: {authorization: `Bearer ${signJwt(claims)}`},
    })
    expect(await response.json()).toEqual(claims)

    const forged = await fetch(`${BASE_URL}/rust/me`, {
      headers: {authorization: `Bearer ${signJwt(claims).slice(0, -2)}xx`},
    })
    expect(forged.status).toBe(401)
  })
})

describe('Echo requests', () => {
  it('runs Rust request echoes in Rust', async () => {
    await db.collection('examples').insertMany([
      {_id: 'ex-count-1' as any, name: 'counted', createdAt: new Date()},
      {_id: 'ex-count-2' as any, name: 'counted', createdAt: new Date()},
    ])
    const response = await echoRequest('countExamples', {name: 'counted'})
    expect(response.result).toEqual({count: 2})
  })

  it('forwards JS request echoes to the Orionjs app', async () => {
    const id = 'ex-0193b2c4-1e7a-7cc1-9a5e-3f1d2c4b5a69'
    const createdAt = new Date('2026-01-02T03:04:05.006Z')
    await db.collection('examples').insertOne({_id: id as any, name: 'From JS', createdAt})

    const response = await echoRequest('getDataById', {exampleId: id})
    expect(response.result).toMatchObject({_id: id, name: 'From JS', createdAt})
    expect(response.result.createdAt).toBeInstanceOf(Date)
  })

  it('rejects wrong signatures', async () => {
    const response = await echoRequest('countExamples', {}, 'wrong-password')
    expect(response.error).toBe('Echoes invalid signature')
  })
})

describe('Jobs and events', () => {
  it('runs the recurrent Rust job on start', async () => {
    const run = await waitFor(() =>
      db.collection('orionjs.jobs_dogs_history').findOne({jobName: 'createExamples'}),
    )
    expect(run.status).toBe('success')
  })

  it('runs the jobs of every startWorkers call in Node', async () => {
    // @orion-js/migrations starts its own workers next to the app's.
    const run = await waitFor(() =>
      db.collection('orionjs.jobs_dogs_history').findOne({jobName: 'orionjsRunMigrations'}),
    )
    expect(run.status).toBe('success')
  })

  it('runs a flow across Rust and JS', async () => {
    // Rust route → example.created (JS echo, delivered by the host) → processExample (JS job,
    // claimed by the host) → example.processed (Rust echo) → processedAt.
    const created = await fetch(`${BASE_URL}/examples`, {
      method: 'POST',
      headers: {'content-type': 'application/json'},
      body: JSON.stringify({name: 'Chain'}),
    })
    const {_id} = (await created.json()) as {_id: string}

    const processed = await waitFor(async () => {
      const response = await fetch(`${BASE_URL}/example/${_id}`)
      const example = (await response.json()) as {processedAt?: string}
      return example.processedAt && example
    })
    expect(new Date(processed.processedAt).getTime()).not.toBeNaN()

    const job = await db
      .collection('orionjs.jobs_dogs_history')
      .findOne({jobName: 'processExample', 'params.exampleId': _id})
    expect(job.status).toBe('success')
    // Events are removed from the queue once they run.
    expect(
      await db.collection('orionjs.jobs_dogs_records').countDocuments({jobName: 'processExample'}),
    ).toBe(0)
  }, 40_000)
})

describe('GraphQL subscriptions', () => {
  it('tunnels the subscriptions WebSocket to the Orionjs app', async () => {
    const socket = new WebSocket(`ws://127.0.0.1:${PORT}/subscriptions`, 'graphql-transport-ws')
    const messages: {type: string; id?: string; payload?: any}[] = []
    socket.onmessage = event => messages.push(JSON.parse(String(event.data)))
    await new Promise((resolve, reject) => {
      socket.onopen = resolve
      socket.onerror = reject
    })

    socket.send(JSON.stringify({type: 'connection_init'}))
    await waitFor(async () => messages.some(message => message.type === 'connection_ack'))
    const query = 'subscription { exampleCreated }'
    socket.send(JSON.stringify({id: '1', type: 'subscribe', payload: {query}}))

    // graphql-ws doesn't confirm a subscription, so publish until it receives one.
    const next = await waitFor(async () => {
      await fetch(`${BASE_URL}/graphql`, {
        method: 'POST',
        headers: {'content-type': 'application/json'},
        body: JSON.stringify({query: 'mutation { createExample }'}),
      })
      await Bun.sleep(200)
      return messages.find(message => message.type === 'next')
    })
    expect(next).toEqual({
      id: '1',
      type: 'next',
      payload: {data: {exampleCreated: 'Created example'}},
    })
    socket.close()
  })
})

describe('Shutdown', () => {
  it('stops the app and cleans up on SIGTERM', async () => {
    const socketDirectories = () =>
      readdirSync(tmpdir()).filter(name => name.startsWith(`orion-${host.pid}-`))
    expect(socketDirectories()).toHaveLength(1)

    host.kill('SIGTERM')
    expect(await host.exited).toBe(0)
    expect(socketDirectories()).toHaveLength(0)
  }, 30_000)
})
