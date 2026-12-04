import {existsSync} from 'node:fs'
import {createRequire} from 'node:module'
import {join} from 'node:path'
import {fileURLToPath} from 'node:url'
import {NativeError} from './errors'
import type {NativeSchema} from './generateBindings'
import {getLibraryFingerprint} from './schema'

export interface NativeAddon {
  __orionCall(
    name: string,
    packed: Buffer,
    framed: Buffer[][],
    raw: Uint8Array[][],
    bytes: Uint8Array[],
  ): Promise<Buffer[]>
  __orionSchema(): string
}

/**
 * Resolution order: ORION_NATIVE_ADDON_PATH (set by `orion dev`), `native.node`
 * next to the module (production bundle), then `.orion/rust/native.node`
 * (`orion rust build`).
 */
export function resolveAddonPath(importMetaUrl: string): string {
  const fromEnv = process.env.ORION_NATIVE_ADDON_PATH
  if (fromEnv) return fromEnv

  const sibling = fileURLToPath(new URL('./native.node', importMetaUrl))
  if (existsSync(sibling)) return sibling

  const local = join(process.cwd(), '.orion', 'rust', 'native.node')
  if (existsSync(local)) return local

  throw new NativeError(
    'native/addonNotFound',
    'orion-native: native addon not found. Run `orion rust build` (or `orion dev`).',
  )
}

const schemas = new WeakMap<NativeAddon, NativeSchema>()

function getSchema(addon: NativeAddon): NativeSchema {
  if (!schemas.has(addon)) schemas.set(addon, JSON.parse(addon.__orionSchema()))
  return schemas.get(addon)
}

/** Loads the addon (once per process) and checks the library's bindings match it. */
export function loadAddon(
  importMetaUrl: string,
  library: string,
  fingerprint?: string,
): NativeAddon {
  const path = resolveAddonPath(importMetaUrl)
  const addon = createRequire(importMetaUrl)(path) as NativeAddon
  if (!fingerprint) return addon

  if (getLibraryFingerprint(getSchema(addon), library) === fingerprint) return addon
  throw new NativeError(
    'native/bindingsOutOfDate',
    `orion-native: app/rust/${library}.ts does not match the compiled addon at ${path}. Run \`orion rust build\`.`,
  )
}
