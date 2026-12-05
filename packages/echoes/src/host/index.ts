import {registerHostService} from '@orion-js/helpers'
import {handleEvent, handleEvents} from '../events/dispatch'
import {getEventEchoDefinitions} from '../events/PulseManager'
import type {EchoesMap, EchoesOptions, EchoesReceivedEvent} from '../types'

/**
 * What the Rust host needs to consume this app's events and route its requests. It never
 * includes the Pulse connection string: the host has its own connection.
 */
export function getEchoesHostManifest(options: EchoesOptions) {
  const pulse = options.events?.pulse
  return {
    handlerPath: options.requests?.handlerPath || '/echoes-services',
    requests: Object.entries(options.echoes)
      .filter(([, echo]) => echo.type === 'request')
      .map(([name]) => name),
    events: getEventEchoDefinitions(options.echoes),
    pulse: pulse
      ? {
          consumerGroup: pulse.consumerGroup,
          collectionPrefix: pulse.collectionPrefix,
          subscription: pulse.subscription ?? {},
        }
      : null,
  }
}

export interface EchoesDeliverBody {
  topic: string
  /** Pulse received events, each one a base64 BSON document. */
  events: string[]
}

export type EchoesDeliverResult =
  | {ok: true}
  | {ok: false; error: {name: string; message: string; stack?: string}}
  /** No echo ran (the topic isn't an event echo here): the host releases the delivery. */
  | {ok: false; notStarted: true; error: {name: string; message: string}}

/**
 * Runs the echo for events the Rust host consumed. Errors are returned, not thrown, so the
 * host records them on the delivery and retries or dead-letters exactly like Pulse in JS.
 */
export async function deliverEvents(
  echoes: EchoesMap,
  body: EchoesDeliverBody,
): Promise<EchoesDeliverResult> {
  if (echoes[body.topic]?.type !== 'event') {
    const message = `Echoes: no event echo handles the topic "${body.topic}"`
    return {ok: false, notStarted: true, error: {name: 'Error', message}}
  }
  try {
    const {BSON} = await import('mongodb')
    // Read like the MongoDB driver reads documents, so payloads match a JS Pulse consumer's.
    const events = body.events.map(event =>
      BSON.deserialize(Buffer.from(event, 'base64')),
    ) as EchoesReceivedEvent[]
    if (echoes[body.topic]?.receiverMode === 'batch') {
      await handleEvents(echoes, events)
    } else {
      for (const event of events) await handleEvent(echoes, event)
    }
    return {ok: true}
  } catch (error) {
    const caught = error instanceof Error ? error : new Error(String(error))
    return {
      ok: false,
      error: {name: caught.name, message: caught.message, stack: caught.stack},
    }
  }
}

export function registerEchoesHostService(options: EchoesOptions) {
  registerHostService('echoes', {
    manifest: () => getEchoesHostManifest(options),
    actions: {
      deliver: async (body: EchoesDeliverBody) => await deliverEvents(options.echoes, body),
    },
  })
}
