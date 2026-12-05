import {isRustHost} from '@orion-js/helpers'
import config from '../config'
import PulseManager from '../events/PulseManager'
import {registerEchoesHostService} from '../host'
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

/**
 * Starts Echoes. When the app runs as a worker of the Orion v5 Rust host, the host consumes
 * the events and calls back into the app for the echoes it doesn't handle, so Pulse is only
 * used to publish here.
 */
export default async function startService(options: EchoesOptions) {
  config.echoes = options.echoes

  if (options.requests) {
    config.requests = options.requests
    await registerRequestsHandler(options)
  }

  const pulse = options.events?.pulse
  if (pulse) {
    const manager = new PulseManager(pulse, options.echoes)
    await manager.start({consume: !isRustHost('echoes')})
    events = manager
    config.events = manager
  }

  if (isRustHost('echoes')) registerEchoesHostService(options)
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
