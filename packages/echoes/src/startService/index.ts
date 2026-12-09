import config from '../config'
import PulseManager from '../events/PulseManager'
import requestsHandler from '../requestsHandler'
import {getEchoesLogger, getEchoesRuntime} from '../runtime'
import {EchoesOptions} from '../types'

let events: PulseManager = null

async function registerRequestsHandler(options: EchoesOptions) {
  const registerHandler =
    options.requests.registerHandler || getEchoesRuntime().registerRequestHandler
  if (!registerHandler) {
    throw new Error(
      'Echoes requests require requests.registerHandler in standalone servers. Orion applications can import @orion-js/echoes-orion once during startup.',
    )
  }
  await registerHandler(requestsHandler(options))
}

export default async function startService(options: EchoesOptions) {
  config.echoes = options.echoes

  if (options.requests) {
    config.requests = options.requests
    await registerRequestsHandler(options)
  }

  const pulse = options.events?.pulse
  if (pulse) {
    const manager = new PulseManager(pulse, options.echoes)
    await manager.start()
    events = manager
    config.events = manager
  }
}

export async function stopService() {
  if (!events) return
  const logger = getEchoesLogger()
  logger.info('Stopping Echoes...')
  await events.close()
  events = null
  config.events = undefined
  logger.info('Echoes stopped')
}
