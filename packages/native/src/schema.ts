import {createHash} from 'node:crypto'
import type {NativeSchema} from './generateBindings'

/**
 * Short, stable hash of the part of the schema one library owns. Each
 * generated file checks its own, so editing one library leaves the others alone.
 */
export function getLibraryFingerprint(schema: NativeSchema, library: string): string {
  const owned = {
    models: schema.models.filter(model => model.library === library),
    exports: schema.exports.filter(def => def.library === library),
  }
  return createHash('sha256').update(JSON.stringify(owned)).digest('hex').slice(0, 16)
}
