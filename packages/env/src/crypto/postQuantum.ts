import {createCipheriv, createDecipheriv, randomBytes} from 'node:crypto'
import {ml_kem768_x25519 as xwing} from '@noble/post-quantum/hybrid.js'

/**
 * Post-quantum hybrid encryption.
 *
 * Each value is encrypted with a fresh X-Wing (ML-KEM-768 + X25519) encapsulation.
 * The resulting 32 byte shared secret is used as an AES-256-GCM key.
 * Being hybrid, it stays secure as long as either ML-KEM or X25519 is unbroken.
 *
 * Keys and encrypted values are base64 strings prefixed with `pq1:`.
 * Encrypted payload layout: kemCipherText (1120) | nonce (12) | cipherText | authTag (16)
 */
export const POST_QUANTUM_PREFIX = 'pq1:'

const SYMMETRIC_ALGORITHM = 'aes-256-gcm'
const NONCE_LENGTH = 12
const AUTH_TAG_LENGTH = 16
const KEM_CIPHERTEXT_LENGTH = xwing.lengths.cipherText

export function isPostQuantum(value: string) {
  return typeof value === 'string' && value.startsWith(POST_QUANTUM_PREFIX)
}

function encode(bytes: Uint8Array) {
  return `${POST_QUANTUM_PREFIX}${Buffer.from(bytes).toString('base64')}`
}

function decode(value: string, expectedLength?: number) {
  if (!isPostQuantum(value)) {
    throw new Error('Value is not a post-quantum key or message')
  }

  const bytes = new Uint8Array(Buffer.from(value.slice(POST_QUANTUM_PREFIX.length), 'base64'))
  if (expectedLength && bytes.length !== expectedLength) {
    throw new Error(
      `Invalid post-quantum key length: expected ${expectedLength}, got ${bytes.length}`,
    )
  }

  return bytes
}

export function generatePostQuantumKeys() {
  const {publicKey, secretKey} = xwing.keygen()

  return {
    encryptKey: encode(publicKey),
    decryptKey: encode(secretKey),
  }
}

export function getPostQuantumEncryptKey(decryptKey: string) {
  return encode(xwing.getPublicKey(decode(decryptKey, xwing.lengths.secretKey)))
}

export function encryptPostQuantum(encryptKey: string, message: string) {
  const publicKey = decode(encryptKey, xwing.lengths.publicKey)
  const {cipherText: kemCipherText, sharedSecret} = xwing.encapsulate(publicKey)

  const nonce = randomBytes(NONCE_LENGTH)
  const cipher = createCipheriv(SYMMETRIC_ALGORITHM, sharedSecret, nonce)
  const cipherText = Buffer.concat([cipher.update(message, 'utf8'), cipher.final()])

  return encode(Buffer.concat([kemCipherText, nonce, cipherText, cipher.getAuthTag()]))
}

export function decryptPostQuantum(decryptKey: string, encrypted: string) {
  const secretKey = decode(decryptKey, xwing.lengths.secretKey)
  const payload = decode(encrypted)

  if (payload.length < KEM_CIPHERTEXT_LENGTH + NONCE_LENGTH + AUTH_TAG_LENGTH) {
    throw new Error('Could not decrypt message')
  }

  const nonceEnd = KEM_CIPHERTEXT_LENGTH + NONCE_LENGTH
  const kemCipherText = payload.subarray(0, KEM_CIPHERTEXT_LENGTH)
  const nonce = payload.subarray(KEM_CIPHERTEXT_LENGTH, nonceEnd)
  const cipherText = payload.subarray(nonceEnd, payload.length - AUTH_TAG_LENGTH)
  const authTag = payload.subarray(payload.length - AUTH_TAG_LENGTH)

  try {
    const sharedSecret = xwing.decapsulate(kemCipherText, secretKey)
    const decipher = createDecipheriv(SYMMETRIC_ALGORITHM, sharedSecret, nonce)
    decipher.setAuthTag(authTag)
    return Buffer.concat([decipher.update(cipherText), decipher.final()]).toString('utf8')
  } catch {
    throw new Error('Could not decrypt message')
  }
}
