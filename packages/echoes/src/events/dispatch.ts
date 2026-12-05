import {receivedEventContext} from '../echo/context'
import type {EchoesMap, EchoesReceivedEvent} from '../types'

function getEventEcho(echoes: EchoesMap, topic: string) {
  const echo = echoes[topic]
  if (!echo || echo.type !== 'event') {
    throw new Error(`Echoes: no event echo handles the topic "${topic}"`)
  }
  return echo
}

/** Runs the event echo of the event's topic. */
export async function handleEvent(echoes: EchoesMap, event: EchoesReceivedEvent) {
  const echo = getEventEcho(echoes, event.topic)
  if (echo.onEvent) {
    await echo.onEvent(event)
    return
  }
  await echo.resolve(event.data.params, receivedEventContext(event))
}

/** Runs a batch receiver once, or a single receiver once per event, in order. */
export async function handleEvents(echoes: EchoesMap, events: EchoesReceivedEvent[]) {
  if (events.length === 0) return
  const echo = getEventEcho(echoes, events[0].topic)
  if (echo.onEvents) {
    await echo.onEvents(events)
    return
  }
  for (const event of events) await handleEvent(echoes, event)
}
