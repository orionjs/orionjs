import {decrypt, encrypt, generateKeys, getEncryptKey} from '../../crypto'
import {Config, CURRENT_CONFIG_VERSION} from '../../environment/getVariables'

export interface MigrateConfigResult {
  config: Config
  secretKey: string
}

/**
 * Re-encrypts every encrypted key of the config with a new post-quantum keypair.
 * Works for legacy and post-quantum configs (in the latter it rotates the keypair).
 */
export function migrateConfig(config: Config, currentSecretKey: string): MigrateConfigResult {
  assertValidSecretKey(currentSecretKey)

  const decryptedKeys = decryptAllKeys(config.encryptedKeys, currentSecretKey)
  const newKeypair = generateKeys()
  const encryptedKeys = encryptAllKeys(decryptedKeys, newKeypair.encryptKey)

  assertRoundTrip({encryptedKeys, decryptedKeys, secretKey: newKeypair.decryptKey})

  return {
    config: {
      ...config,
      version: CURRENT_CONFIG_VERSION,
      publicKey: newKeypair.encryptKey,
      encryptedKeys,
    },
    secretKey: newKeypair.decryptKey,
  }
}

function assertValidSecretKey(secretKey: string) {
  try {
    getEncryptKey(secretKey)
  } catch {
    throw new Error('The secret key is not a valid orion-env secret key')
  }
}

function decryptAllKeys(encryptedKeys: Config['encryptedKeys'], secretKey: string) {
  const decrypted: Record<string, string> = {}

  for (const key in encryptedKeys ?? {}) {
    try {
      decrypted[key] = decrypt(secretKey, encryptedKeys[key])
    } catch {
      throw new Error(`Failed to decrypt key "${key}". Is the secret key correct?`)
    }
  }

  return decrypted
}

function encryptAllKeys(decryptedKeys: Record<string, string>, encryptKey: string) {
  const encrypted: Record<string, string> = {}

  for (const key in decryptedKeys) {
    encrypted[key] = encrypt(encryptKey, decryptedKeys[key])
  }

  return encrypted
}

function assertRoundTrip(params: {
  encryptedKeys: Record<string, string>
  decryptedKeys: Record<string, string>
  secretKey: string
}) {
  for (const key in params.encryptedKeys) {
    const actual = decrypt(params.secretKey, params.encryptedKeys[key])
    if (actual !== params.decryptedKeys[key]) {
      throw new Error(`Migration verification failed for key "${key}", the file was not modified`)
    }
  }
}
