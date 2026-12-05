import config from '../config'
import {PublishOptions} from '../types'

/**
 * Publishes an event through Pulse.
 */
export default async function publish<TParams = any>(options: PublishOptions<TParams>) {
  if (!config.events) {
    throw new Error('You must initialize echoes configuration to use publish')
  }

  return await config.events.publish(options)
}
