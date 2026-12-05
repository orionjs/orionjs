import {timingSafeEqual} from 'node:crypto'
import {getHostRegistry} from '@orion-js/helpers'
import bodyParser from 'body-parser'
import type express from 'express'

const MANIFEST_WAIT_MS = 25_000
// Only the host can call these, and Pulse batches can be large. It stays well below V8's
// ~512 MB string limit, where body-parser would throw outside any handler; the process still
// needs heap for a few copies of the body.
const HOST_BODY_LIMIT = '256mb'

interface KnownManifest {
  instanceId?: string
  version?: number
}

/**
 * The endpoint the Rust host uses to call the app: `manifest` long-polls the registered host
 * services, and `<service>.<action>` runs an action. It is only mounted on the host socket and
 * only answers requests with the host's token (`ORION_HOST_TOKEN`), which the host never
 * forwards from public requests.
 */
export function registerHostEndpoint(app: express.Express) {
  const checkHost: express.RequestHandler = (req, _res, next) =>
    next(isFromHost(req.get('x-orion-host-token')) ? undefined : 'route')
  app.post(
    '/__orion/host/:action',
    checkHost,
    bodyParser.json({limit: HOST_BODY_LIMIT}),
    (req, res) => {
      const run = getHostAction(req.params.action)
      // 503 tells the host nothing ran: the app is starting and hasn't registered it yet.
      if (!run) {
        res.status(503).json({error: 'HostActionUnavailable'})
        return
      }
      run(req.body).then(
        result => res.json(result ?? null),
        (error: Error) => res.status(500).json({error: 'HostActionError', message: error.message}),
      )
    },
  )
}

function isFromHost(token: string | undefined) {
  const expected = process.env.ORION_HOST_TOKEN
  if (!expected || !token) return false
  const actual = Buffer.from(token)
  const wanted = Buffer.from(expected)
  return actual.length === wanted.length && timingSafeEqual(actual, wanted)
}

function getHostAction(action: string): ((body: any) => Promise<unknown>) | undefined {
  if (action === 'manifest') return body => waitForManifest(body)
  const [serviceName, actionName] = action.split('.')
  return getHostRegistry().services.get(serviceName)?.actions[actionName]
}

/** Answers right away if the host's copy is outdated, otherwise when something registers. */
async function waitForManifest(known: KnownManifest) {
  const registry = getHostRegistry()
  if (known?.instanceId === registry.instanceId && known.version === registry.version) {
    await new Promise<void>(resolve => {
      const done = () => {
        clearTimeout(timer)
        registry.listeners.delete(done)
        resolve()
      }
      const timer = setTimeout(done, MANIFEST_WAIT_MS)
      registry.listeners.add(done)
    })
  }

  const services: Record<string, unknown> = {}
  for (const [name, service] of registry.services) services[name] = service.manifest()
  return {instanceId: registry.instanceId, version: registry.version, services}
}
