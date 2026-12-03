import {decryptLegacy, encryptLegacy, generateLegacyKeys, getLegacyEncryptKey} from './legacy'
import {
  decryptPostQuantum,
  encryptPostQuantum,
  generatePostQuantumKeys,
  getPostQuantumEncryptKey,
  isPostQuantum,
} from './postQuantum'

export {generateLegacyKeys, isPostQuantum}

/**
 * Generates a post-quantum keypair (X-Wing: ML-KEM-768 + X25519).
 */
export function generateKeys() {
  return generatePostQuantumKeys()
}

/**
 * Returns the encrypt (public) key that corresponds to the given decrypt (secret) key.
 */
export function getEncryptKey(decryptKey: string) {
  if (isPostQuantum(decryptKey)) return getPostQuantumEncryptKey(decryptKey)
  return getLegacyEncryptKey(decryptKey)
}

/**
 * Encrypts a message with the scheme of the given encrypt key (post-quantum or legacy).
 */
export function encrypt(encryptKey: string, message: string) {
  if (isPostQuantum(encryptKey)) return encryptPostQuantum(encryptKey, message)
  return encryptLegacy(encryptKey, message)
}

/**
 * Decrypts a message using the decrypt key. Supports post-quantum and legacy messages.
 */
export function decrypt(decryptKey: string, encrypted: string) {
  assertSameScheme(decryptKey, encrypted)
  if (isPostQuantum(encrypted)) return decryptPostQuantum(decryptKey, encrypted)
  return decryptLegacy(decryptKey, encrypted)
}

function assertSameScheme(decryptKey: string, encrypted: string) {
  if (isPostQuantum(decryptKey) === isPostQuantum(encrypted)) return

  const messageScheme = isPostQuantum(encrypted) ? 'post-quantum' : 'legacy'
  const keyScheme = isPostQuantum(decryptKey) ? 'post-quantum' : 'legacy'
  throw new Error(
    `The message uses ${messageScheme} encryption but the secret key is a ${keyScheme} key`,
  )
}
