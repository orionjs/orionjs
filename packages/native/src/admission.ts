import type {NativeConfig} from './config'
import {overloadedError, payloadTooLargeError} from './errors'

/**
 * Bounds memory: how many calls and how many encoded bytes can be in flight.
 * A call fails fast instead of queueing when a limit is exceeded.
 */
export class Admission {
  inFlight = 0
  inFlightBytes = 0

  constructor(readonly config: NativeConfig) {}

  enter(): Ticket {
    if (this.inFlight >= this.config.maxInFlight) {
      throw overloadedError(`${this.inFlight} calls in flight (ORION_NATIVE_MAX_IN_FLIGHT)`)
    }
    this.inFlight++
    return new Ticket(this)
  }
}

/**
 * One call's reservation. Input and output are each capped by maxBytes;
 * both count toward the shared in-flight budget. Released exactly once.
 */
export class Ticket {
  inputBytes = 0
  outputBytes = 0
  buffers = 0
  private isReleased = false

  constructor(private readonly admission: Admission) {}

  addInput(count: number) {
    this.inputBytes += count
    this.reserve(count, this.inputBytes, 'input')
  }

  /** Rust has consumed the input once the call returns. */
  releaseInput() {
    this.admission.inFlightBytes -= this.inputBytes
    this.inputBytes = 0
  }

  addOutput(count: number) {
    this.outputBytes += count
    this.reserve(count, this.outputBytes, 'result')
  }

  addBuffers(count: number) {
    const {config} = this.admission
    this.buffers += count
    if (this.buffers <= config.maxBuffers) return
    throw payloadTooLargeError(
      `native call has more than ${config.maxBuffers} buffers (ORION_NATIVE_MAX_BUFFERS); split it in batches`,
    )
  }

  release() {
    if (this.isReleased) return
    this.isReleased = true
    this.admission.inFlight--
    this.admission.inFlightBytes -= this.inputBytes + this.outputBytes
  }

  private reserve(count: number, directionTotal: number, direction: string) {
    const {config} = this.admission
    this.admission.inFlightBytes += count
    if (directionTotal > config.maxBytes) {
      throw payloadTooLargeError(
        `native call ${direction} is larger than ORION_NATIVE_MAX_BYTES (${config.maxBytes} bytes)`,
      )
    }
    if (this.admission.inFlightBytes > config.maxInFlightBytes) {
      throw overloadedError(`more than ${config.maxInFlightBytes} bytes in flight`)
    }
  }
}
