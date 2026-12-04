import {UserError} from '@orion-js/helpers'
import {ValidationError} from '@orion-js/schema'

/** Errors raised by the bridge itself (limits, missing addon). */
export class NativeError extends Error {
  code: string
  isRetryable: boolean

  constructor(code: string, message: string, isRetryable = false) {
    super(message)
    this.name = 'NativeError'
    this.code = code
    this.isRetryable = isRetryable
  }
}

export function overloadedError(message: string) {
  return new NativeError('native/overloaded', `orion-native is overloaded: ${message}`, true)
}

export function payloadTooLargeError(message: string) {
  return new NativeError('native/payloadTooLarge', message)
}

export interface ErrorEnvelope {
  kind: 'user' | 'validation' | 'internal' | 'payloadTooLarge'
  code?: string
  message: string
  errors?: Record<string, string>
}

/** Turns the error a Rust export returned into the matching Orion error. */
export function toError(envelope: ErrorEnvelope, exportName: string): Error {
  if (envelope.kind === 'user') return new UserError(envelope.code, envelope.message)
  if (envelope.kind === 'validation') return new ValidationError(envelope.errors ?? {})
  if (envelope.kind === 'payloadTooLarge') return payloadTooLargeError(envelope.message)
  return new Error(`[orion-native] ${exportName}: ${envelope.message}`)
}
