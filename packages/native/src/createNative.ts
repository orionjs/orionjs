import {Admission, type Ticket} from './admission'
import {packFrames, packr, unpackFrames, yieldToEventLoop} from './codec'
import {type NativeConfig, readConfig} from './config'
import {type ErrorEnvelope, NativeError, toError} from './errors'
import {loadAddon, type NativeAddon} from './loader'

export type ParamKind = 'packed' | 'framed' | 'raw' | 'bytes'
export type ReturnKind = 'single' | 'framed' | 'bytes' | 'void'

export interface ExportSpec {
  params: ParamKind[]
  returns: ReturnKind
}

export interface CreateNativeOptions {
  importMetaUrl: string
  /** Cargo package name of the library, e.g. `file-analyzer`. */
  library: string
  fingerprint?: string
}

interface CallArgs {
  packed: unknown[]
  framed: Buffer[][]
  raw: Uint8Array[][]
  bytes: Uint8Array[]
}

const STATUS_ERROR = 1

function warnSlowValue(name: string, ms: number) {
  console.warn(
    `[orion-native] ${name}: encoding or decoding one value took ${ms.toFixed(1)} ms on the JS thread. ` +
      'Pass large collections as a top-level Vec<T> param/return, RawBsonList, or Bytes.',
  )
}

function asArray(value: unknown, name: string, index: number): unknown[] {
  if (Array.isArray(value)) return value
  throw new TypeError(`[orion-native] ${name}: argument ${index} must be an array`)
}

function asBuffers(value: unknown, name: string, index: number): Uint8Array[] {
  const list = asArray(value, name, index)
  if (list.every(item => item instanceof Uint8Array)) return list as Uint8Array[]
  throw new TypeError(
    `[orion-native] ${name}: argument ${index} must be an array of raw BSON buffers`,
  )
}

function asBytes(value: unknown, name: string, index: number): Uint8Array {
  if (value instanceof Uint8Array) return value
  throw new TypeError(`[orion-native] ${name}: argument ${index} must be a Buffer or Uint8Array`)
}

/**
 * Concatenates raw BSON documents into chunks of about `frameBytes`, each with
 * a u32 offset table, yielding between chunks. Rust reads the chunks in place.
 */
async function packRaw(list: Uint8Array[], frameBytes: number): Promise<Uint8Array[]> {
  const parts: Uint8Array[] = []
  let start = 0
  while (start < list.length) {
    let end = start
    let bytes = 0
    while (end < list.length && (end === start || bytes + list[end].byteLength <= frameBytes)) {
      bytes += list[end].byteLength
      end++
    }
    const data = Buffer.allocUnsafeSlow(bytes)
    const offsets = new Uint32Array(end - start + 1)
    for (let index = start, position = 0; index < end; index++) {
      data.set(list[index], position)
      position += list[index].byteLength
      offsets[index - start + 1] = position
    }
    parts.push(data, new Uint8Array(offsets.buffer))
    start = end
    if (start < list.length) await yieldToEventLoop()
  }
  return parts
}

function byteLength(list: Uint8Array[]): number {
  let total = 0
  for (const item of list) total += item.byteLength
  return total
}

// One addon, one Rust thread pool: limits are shared by every library in the process.
let config: NativeConfig | undefined
let admission: Admission | undefined

export function createNative(options: CreateNativeOptions) {
  let addon: NativeAddon | undefined
  const warned = new Set<string>()

  const getAddon = () => {
    addon ??= loadAddon(options.importMetaUrl, options.library, options.fingerprint)
    config ??= readConfig()
    admission ??= new Admission(config)
    return addon
  }

  const onSlowValue = (name: string) => (ms: number) => {
    if (warned.has(name)) return
    warned.add(name)
    warnSlowValue(name, ms)
  }

  async function encodeArgs(name: string, spec: ExportSpec, args: unknown[], ticket: Ticket) {
    const encoded: CallArgs = {packed: [], framed: [], raw: [], bytes: []}
    for (const [index, kind] of spec.params.entries()) {
      const value = args[index]
      if (kind === 'packed') encoded.packed.push(value)
      if (kind === 'framed') {
        const items = asArray(value, name, index)
        encoded.framed.push(
          await packFrames(items, {config, ticket, onSlowFrame: onSlowValue(name)}),
        )
      }
      if (kind === 'raw') {
        const buffers = asBuffers(value, name, index)
        ticket.addBuffers(buffers.length)
        ticket.addInput(byteLength(buffers))
        encoded.raw.push(await packRaw(buffers, config.frameBytes))
      }
      if (kind === 'bytes') {
        const bytes = asBytes(value, name, index)
        ticket.addBuffers(1)
        ticket.addInput(bytes.byteLength)
        encoded.bytes.push(bytes)
      }
    }
    return encoded
  }

  async function decodeResult(name: string, spec: ExportSpec, frames: Buffer[]): Promise<unknown> {
    if (spec.returns === 'void') return undefined
    if (spec.returns === 'bytes') return frames[0] ?? Buffer.alloc(0)
    if (spec.returns === 'framed') return unpackFrames(frames)
    const start = performance.now()
    const value = packr.unpack(frames[0])
    const elapsed = performance.now() - start
    if (elapsed > config.slowFrameMs) onSlowValue(name)(elapsed)
    return value
  }

  async function invoke(name: string, spec: ExportSpec, args: unknown[], ticket: Ticket) {
    const native = getAddon()
    const encoded = await encodeArgs(name, spec, args, ticket)
    // Packed right before the call: packr reuses its buffer, Rust copies it synchronously.
    const start = performance.now()
    const packed = packr.pack(encoded.packed)
    const elapsed = performance.now() - start
    if (elapsed > config.slowFrameMs) onSlowValue(name)(elapsed)
    ticket.addInput(packed.length)

    const [header, ...frames] = await native.__orionCall(
      `${options.library}/${name}`,
      packed,
      encoded.framed,
      encoded.raw,
      encoded.bytes,
    )
    ticket.releaseInput()
    ticket.addOutput(byteLength(frames))
    if (header[0] === STATUS_ERROR) {
      throw toError(packr.unpack(frames[0]) as ErrorEnvelope, name)
    }
    return decodeResult(name, spec, frames)
  }

  /** Calls a Rust export. Always async; the Rust code runs off the JS thread. */
  async function call<T>(name: string, spec: ExportSpec, args: unknown[]): Promise<T> {
    getAddon()
    const ticket = admission.enter()
    try {
      return (await invoke(name, spec, args, ticket)) as T
    } finally {
      ticket.release()
    }
  }

  return {call}
}

export {NativeError}
