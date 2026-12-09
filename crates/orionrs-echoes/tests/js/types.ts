// Reads a JSON array of serialized objects from stdin. For each one, writes the type of each
// property as the JS echoes deserializer reads it ('Date' or its typeof) and the object
// serialized again by the JS serializer.
import deserialize from '../../../../packages/echoes/src/echo/deserialize'
import serialize from '../../../../packages/echoes/src/publish/serialize'

const input: string[] = JSON.parse(await Bun.stdin.text())
const typeOf = (value: unknown) => (value instanceof Date ? 'Date' : typeof value)
const output = input.map(text => {
  const value: Record<string, unknown> = deserialize(text)
  const types = Object.fromEntries(Object.entries(value).map(([key, item]) => [key, typeOf(item)]))
  return {types, serialized: serialize(value)}
})
console.log(JSON.stringify(output))
