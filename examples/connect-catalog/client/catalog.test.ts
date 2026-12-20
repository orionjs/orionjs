import {expect, test} from 'bun:test'
import {Code, ConnectError} from '@connectrpc/connect'
import {baseUrl, catalog} from './catalog'
import {FieldViolationSchema} from './gen/catalog/v1/catalog_pb'

test('previews an item over binary Connect', async () => {
  expect.assertions(2)
  const preview = await catalog.previewItem(
    {name: '  Notebook  '},
    {
      onHeader: headers => expect(headers.get('content-type')).toBe('application/proto'),
    },
  )
  expect(preview.name).toBe('Notebook')
})

test.each([
  ['required', '  '],
  ['stringTooLong', 'x'.repeat(81)],
])('decodes the typed %s field error', async (code, name) => {
  try {
    await catalog.previewItem({name})
    throw new Error('Expected an invalid name to fail validation')
  } catch (error) {
    if (!(error instanceof ConnectError)) throw error
    expect(error.code).toBe(Code.InvalidArgument)
    expect(error.findDetails(FieldViolationSchema)[0]).toMatchObject({field: 'name', code})
  }
})

test('the same RPC accepts JSON next to a plain Axum health check', async () => {
  const health = await fetch(`${baseUrl}/health`)
  expect(health.status).toBe(200)
  expect(await health.text()).toBe('ok')

  const response = await fetch(`${baseUrl}/catalog.v1.CatalogService/PreviewItem`, {
    method: 'POST',
    headers: {'Content-Type': 'application/json'},
    body: JSON.stringify({name: '  Notebook  '}),
  })
  expect(response.status).toBe(200)
  expect(await response.json()).toMatchObject({name: 'Notebook'})
})
