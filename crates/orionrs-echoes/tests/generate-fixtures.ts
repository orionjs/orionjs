// Regenerates fixtures/serialize-javascript.json with the real echoes serializer:
//   bun crates/orionrs-echoes/tests/generate-fixtures.ts
import {writeFileSync} from 'node:fs'
import serialize from '../../../packages/echoes/src/publish/serialize'

class Model {
  constructor(
    public _id: string,
    private status: string,
  ) {}
  update() {}
  toJSON() {
    return {_id: this._id, status: this.status}
  }
}

const sparse: unknown[] = []
sparse.length = 4
sparse[0] = 'first'
sparse[2] = undefined

const values: Record<string, unknown> = {
  object: {name: 'Pulse', count: 3, ok: true, nothing: null, nested: {list: [1, 'two', false]}},
  strings: {
    html: '</script><b>&</b>',
    quotes: 'say "hi" \\ back',
    whitespace: 'line\nbreak\ttab\r\u0001\u001f',
    unicode: 'ñandú 漢字 😀 \u2028\u2029',
  },
  numbers: {
    integer: 42,
    negative: -7,
    float: 1.5,
    tiny: 1e-7,
    small: 0.000001,
    huge: 1e21,
    big: 123456789012345680000,
    long: 9007199254740991,
    sum: 0.1 + 0.2,
    infinity: Infinity,
    negativeInfinity: -Infinity,
    notANumber: Number.NaN,
  },
  dates: {at: new Date('2026-08-04T12:00:00.123Z'), list: [new Date(0), new Date(-1)]},
  regexps: {flags: /echoes/giu, slash: /a\/b<c>/, plain: /x/},
  undefinedValues: {missing: undefined, list: [1, undefined, 3]},
  map: new Map<unknown, unknown>([
    ['a', 1],
    ['b', new Date(1000)],
  ]),
  objectKeyMap: new Map<unknown, unknown>([[{key: 1}, 'value']]),
  set: new Set([1, 'two', undefined]),
  url: {url: new URL('https://orionjs.com/docs?x=1&y=</')},
  bigint: {small: 42n, huge: 123456789012345678901234567890n},
  sparse: {sparse},
  binary: {buffer: Buffer.from([0, 127, 255]), typed: new Uint16Array([1, 65535])},
  model: {model: new Model('m1', 'ready'), method() {}},
  topLevelUndefined: undefined,
  topLevelString: 'hello </world>',
  topLevelNumber: -12.5,
  topLevelNull: null,
  emptyContainers: {object: {}, array: []},
}

const fixtures = Object.fromEntries(
  Object.entries(values).map(([name, value]) => [name, serialize(value)]),
)
writeFileSync(
  new URL('./fixtures/serialize-javascript.json', import.meta.url),
  `${JSON.stringify(fixtures, null, 2)}\n`,
)
console.log(fixtures)
