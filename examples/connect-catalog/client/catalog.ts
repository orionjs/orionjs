import {ConnectError, createClient} from '@connectrpc/connect'
import {createConnectTransport} from '@connectrpc/connect-web'
import {CatalogService, FieldViolationSchema} from './gen/catalog/v1/catalog_pb'

export const baseUrl = globalThis.location?.origin ?? Bun.env.CATALOG_URL ?? 'http://127.0.0.1:3000'
const transport = createConnectTransport({baseUrl, useBinaryFormat: true})
export const catalog = createClient(CatalogService, transport)

if (import.meta.main) {
  try {
    const preview = await catalog.previewItem({name: Bun.argv[2] ?? '  Notebook  '})
    console.log(preview.name)
  } catch (error) {
    if (!(error instanceof ConnectError)) throw error
    const violations = error.findDetails(FieldViolationSchema)
    if (!violations.length) throw error
    for (const {field, code} of violations) console.error(field, code)
    process.exitCode = 1
  }
}
