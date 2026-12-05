import {randomUUID} from 'node:crypto'

/**
 * Orion v5 runs the app as a worker of the Rust host (`ORION_HOST=rust`). The host owns the
 * public port, and the job scheduler and event consumers it lists in `ORION_HOST_SERVICES`, and
 * calls back into the app for the controllers that are still in JavaScript.
 */
export function isRustHost(service?: 'jobs' | 'echoes'): boolean {
  if (process.env.ORION_HOST !== 'rust') return false
  // The host lists the services it runs; the others keep running in the app, like in v4.
  const services = process.env.ORION_HOST_SERVICES
  if (!service || services === undefined) return true
  return services.split(',').includes(service)
}

/**
 * A part of the app the Rust host can call: its manifest says what it handles and the actions
 * run it. Packages register one each (dogs as `jobs`, echoes as `echoes`).
 */
export interface HostService {
  manifest(): unknown
  actions: Record<string, (body: any) => Promise<unknown>>
}

export interface HostRegistry {
  /** Changes on every process start, so the host notices restarts. */
  instanceId: string
  /** Increases on every registration, so the host can wait for changes. */
  version: number
  services: Map<string, HostService>
  listeners: Set<() => void>
}

// A global symbol keeps one registry even when several copies of the packages are installed.
const REGISTRY_KEY = Symbol.for('orionjs.host.registry')

export function getHostRegistry(): HostRegistry {
  const store = globalThis as unknown as Record<symbol, HostRegistry | undefined>
  store[REGISTRY_KEY] ??= {
    instanceId: randomUUID(),
    version: 0,
    services: new Map(),
    listeners: new Set(),
  }
  return store[REGISTRY_KEY]
}

export function registerHostService(name: string, service: HostService): void {
  const registry = getHostRegistry()
  registry.services.set(name, service)
  registry.version++
  for (const listener of registry.listeners) listener()
}
