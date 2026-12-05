import type {EchoesReceivedEvent} from '../types'

/** The context passed to `resolve` for an event. */
export function receivedEventContext(event: EchoesReceivedEvent) {
  return {
    eventId: event.id,
    topic: event.topic,
    publisher: event.publisher,
    headers: event.headers,
    createdAt: event.createdAt,
    attempt: event.attempt,
    data: event.data,
  }
}
