import {availableParallelism} from 'node:os'

export interface NativeConfig {
  frameBytes: number
  frameItems: number
  maxBytes: number
  maxInFlight: number
  maxInFlightBytes: number
  maxBuffers: number
  slowFrameMs: number
}

function envNumber(name: string, fallback: number): number {
  const value = Number(process.env[name])
  return Number.isFinite(value) && value > 0 ? value : fallback
}

function getPoolThreads(): number {
  const cores = typeof availableParallelism === 'function' ? availableParallelism() : 2
  return envNumber('ORION_NATIVE_THREADS', Math.max(1, cores - 1))
}

function validateConfig(config: NativeConfig) {
  const isOrdered =
    config.frameBytes <= config.maxBytes && config.maxBytes <= config.maxInFlightBytes
  if (isOrdered) return
  throw new Error(
    'orion-native: expected ORION_NATIVE_FRAME_BYTES <= ORION_NATIVE_MAX_BYTES <= ORION_NATIVE_MAX_INFLIGHT_BYTES',
  )
}

/** Limits shared with the Rust side, which reads the same env vars. */
export function readConfig(): NativeConfig {
  const config: NativeConfig = {
    frameBytes: envNumber('ORION_NATIVE_FRAME_BYTES', 512 * 1024),
    frameItems: 512,
    maxBytes: envNumber('ORION_NATIVE_MAX_BYTES', 64 * 1024 * 1024),
    maxInFlight: envNumber('ORION_NATIVE_MAX_IN_FLIGHT', Math.max(256, 64 * getPoolThreads())),
    maxInFlightBytes: envNumber('ORION_NATIVE_MAX_INFLIGHT_BYTES', 256 * 1024 * 1024),
    maxBuffers: envNumber('ORION_NATIVE_MAX_BUFFERS', 100_000),
    slowFrameMs: envNumber('ORION_NATIVE_SLOW_FRAME_MS', 10),
  }
  validateConfig(config)
  return config
}
