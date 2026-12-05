// Reads a JSON array of serialized values from stdin, deserializes each one with the JS
// echoes deserializer and serializes it again with the JS serializer.
import deserialize from '../../../../packages/echoes/src/echo/deserialize'
import serialize from '../../../../packages/echoes/src/publish/serialize'

const input: string[] = JSON.parse(await Bun.stdin.text())
console.log(JSON.stringify(input.map(value => serialize(deserialize(value)))))
