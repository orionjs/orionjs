export {createNative, type ExportSpec, type ParamKind, type ReturnKind} from './createNative'
export {NativeError} from './errors'
export {
  type BindingsFile,
  generateBindings,
  getServiceName,
  type NativeSchema,
} from './generateBindings'
export {resolveAddonPath} from './loader'
export {getLibraryFingerprint} from './schema'

/**
 * What a Rust model accepts as input: optional fields may also be `null`
 * (Mongo documents often carry explicit nulls). Outputs use the plain type.
 */
export type NativeInput<T> = T extends
  | Date
  | Uint8Array
  | string
  | number
  | boolean
  | null
  | undefined
  ? T
  : T extends (infer U)[]
    ? NativeInput<U>[]
    : {
        [K in keyof T]: undefined extends T[K]
          ? NativeInput<Exclude<T[K], undefined>> | null | undefined
          : NativeInput<T[K]>
      }
