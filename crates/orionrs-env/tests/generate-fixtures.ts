// Generates env files with the JS implementation (packages/env) so the Rust
// reader is tested against real orion-env output. Run: bunx tsx crates/orionrs-env/tests/generate-fixtures.ts
import {writeFileSync} from 'node:fs'
import {join} from 'node:path'
import YAML from '../../../packages/env/node_modules/yaml'
import {encrypt, generateKeys, generateLegacyKeys} from '../../../packages/env/src/crypto'

const directory = join(__dirname, 'fixtures')
const secrets = {api_secret: 'sk_live_ñandú 🔐', jwt_secret: 'a'.repeat(300)}

function writeFixture(
  name: string,
  keys: {encryptKey: string; decryptKey: string},
  version: string,
) {
  const encryptedKeys = Object.fromEntries(
    Object.entries(secrets).map(([key, value]) => [key, encrypt(keys.encryptKey, value)]),
  )
  const config = {
    version,
    publicKey: keys.encryptKey,
    cleanKeys: {http_port: 3010, debug: true, mongo_url: 'mongodb://localhost:3003/example'},
    encryptedKeys,
    readFromSecret: {},
  }
  writeFileSync(join(directory, `${name}.yml`), YAML.stringify(config))
  writeFileSync(join(directory, `${name}.key`), keys.decryptKey)
}

writeFixture('post-quantum', generateKeys(), '2.0')
writeFixture('legacy', generateLegacyKeys(), '1.0')
