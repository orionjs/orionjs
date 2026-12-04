import {Packr} from 'msgpackr'
import type {Ticket} from './admission'
import type {NativeConfig} from './config'

/**
 * - `skipValues`: object keys holding `undefined` are omitted (Rust `Option` = None).
 * - `encodeUndefinedAsNil`: positional/array `undefined` becomes nil instead of an ext.
 * - `int64AsType`: 64-bit integers decode as numbers, never BigInt.
 */
export const packr = new Packr({
  useRecords: false,
  structuredClone: false,
  skipValues: [undefined],
  encodeUndefinedAsNil: true,
  int64AsType: 'number',
} as ConstructorParameters<typeof Packr>[0])

export function yieldToEventLoop(): Promise<void> {
  return new Promise(resolve => setImmediate(resolve))
}

interface FrameOptions {
  config: NativeConfig
  ticket: Ticket
  onSlowFrame: (ms: number) => void
}

class FrameWriter {
  frames: Buffer[] = []
  private scratch: Buffer
  private length = 0
  count = 0

  constructor(private readonly options: FrameOptions) {
    this.scratch = Buffer.allocUnsafe(options.config.frameBytes * 2)
  }

  write(item: unknown) {
    const packed = packr.pack(item)
    this.ensureCapacity(packed.length)
    this.scratch.set(packed, this.length)
    this.length += packed.length
    this.count++
  }

  isFull(): boolean {
    const {frameBytes, frameItems} = this.options.config
    return this.length >= frameBytes || this.count >= frameItems
  }

  close() {
    if (this.length === 0) return
    const frame = Buffer.allocUnsafeSlow(this.length)
    this.scratch.copy(frame, 0, 0, this.length)
    this.frames.push(frame)
    this.options.ticket.addInput(frame.length)
    this.length = 0
    this.count = 0
  }

  private ensureCapacity(extra: number) {
    if (this.length + extra <= this.scratch.length) return
    const grown = Buffer.allocUnsafe((this.length + extra) * 2)
    this.scratch.copy(grown, 0, 0, this.length)
    this.scratch = grown
  }
}

/**
 * Packs items one by one into frames of at most `frameBytes` (overshooting by
 * at most one item) and `frameItems`, yielding to the event loop between frames.
 */
export async function packFrames(items: unknown[], options: FrameOptions): Promise<Buffer[]> {
  const writer = new FrameWriter(options)
  let frameStart = performance.now()
  for (let index = 0; index < items.length; index++) {
    writer.write(items[index])
    if (!writer.isFull()) continue
    const isSingleItemFrame = writer.count === 1
    writer.close()
    const elapsed = performance.now() - frameStart
    if (isSingleItemFrame && elapsed > options.config.slowFrameMs) options.onSlowFrame(elapsed)
    if (index < items.length - 1) await yieldToEventLoop()
    frameStart = performance.now()
  }
  writer.close()
  return writer.frames
}

/** Decodes frames of concatenated values, yielding between frames. */
export async function unpackFrames(frames: Buffer[]): Promise<unknown[]> {
  const items: unknown[] = []
  for (let index = 0; index < frames.length; index++) {
    const values = packr.unpackMultiple(frames[index]) as unknown[]
    for (const value of values) items.push(value)
    if (index < frames.length - 1) await yieldToEventLoop()
  }
  return items
}
