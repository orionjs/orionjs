import type {Pulse, PulseReceivedEvent, PulseSubscribeOptions} from '@orion-js/pulse'
import type {
  EchoesMap,
  EchoesPulseEventsConfig,
  EchoesReceivedEvent,
  PublishOptions,
} from '../types'
import {handleEvent, handleEvents} from './dispatch'

export interface EventEchoDefinition {
  topic: string
  receiverMode: 'single' | 'batch'
  batchSize: number
  configVersion?: number
  maxConcurrency?: number
  attemptsBeforeDeadLetter?: number
}

/** The event echoes, as Pulse subscriptions. */
export function getEventEchoDefinitions(echoes: EchoesMap): EventEchoDefinition[] {
  return Object.entries(echoes)
    .filter(([, echo]) => echo.type === 'event')
    .map(([topic, echo]) => ({
      topic,
      receiverMode: echo.receiverMode ?? 'single',
      batchSize: echo.batchSize ?? 1,
      configVersion: echo.configVersion,
      maxConcurrency: echo.maxConcurrency,
      attemptsBeforeDeadLetter: echo.attemptsBeforeDeadLetter,
    }))
}

/** The subscription defaults, overridden by the event's own settings. */
export function getSubscribeOptions(
  defaults: EchoesPulseEventsConfig['subscription'] = {},
  definition: EventEchoDefinition,
): PulseSubscribeOptions {
  return {
    ...defaults,
    ...(definition.configVersion === undefined ? {} : {configVersion: definition.configVersion}),
    ...(definition.attemptsBeforeDeadLetter === undefined
      ? {}
      : {maxRetries: definition.attemptsBeforeDeadLetter}),
    ...(definition.maxConcurrency === undefined ? {} : {maxConcurrency: definition.maxConcurrency}),
  }
}

function toReceivedEvent(event: PulseReceivedEvent): EchoesReceivedEvent {
  return {
    id: event.id,
    topic: event.topic,
    data: event.data as EchoesReceivedEvent['data'],
    publisher: event.publisher,
    headers: event.headers,
    createdAt: event.createdAt,
    attempt: event.attempt,
  }
}

export default class PulseManager {
  private pulse?: Pulse

  constructor(
    private readonly options: EchoesPulseEventsConfig,
    private readonly echoes: EchoesMap,
  ) {}

  /**
   * Connects to Pulse. With `consume: false` (Orion v5 worker mode, where the Rust host
   * consumes the events) it only publishes.
   */
  async start({consume}: {consume: boolean}) {
    // Loaded lazily so services that only use requests never load the MongoDB driver.
    const {connect} = await import('@orion-js/pulse')
    const {subscription, ...connectOptions} = this.options
    this.pulse = connect(connectOptions)
    try {
      await this.pulse.awaitConnection()
      if (consume) await this.subscribe(subscription)
    } catch (error) {
      await this.close().catch(() => undefined)
      throw error
    }
  }

  async publish<TParams = any>(options: PublishOptions<TParams>) {
    if (!this.pulse) throw new Error('Echoes Pulse client is not connected')
    return await this.pulse.publish({topic: options.topic, data: {params: options.params}})
  }

  async close() {
    await this.pulse?.close()
    this.pulse = undefined
  }

  private async subscribe(defaults: EchoesPulseEventsConfig['subscription']) {
    const pulse = this.pulse
    await Promise.all(
      getEventEchoDefinitions(this.echoes).map(async definition => {
        const options = getSubscribeOptions(defaults, definition)
        if (definition.receiverMode === 'batch') {
          return await pulse.subscribeBatch(
            definition.topic,
            events => handleEvents(this.echoes, events.map(toReceivedEvent)),
            {...options, batchSize: definition.batchSize},
          )
        }
        return await pulse.subscribe(
          definition.topic,
          event => handleEvent(this.echoes, toReceivedEvent(event)),
          options,
        )
      }),
    )
  }
}
