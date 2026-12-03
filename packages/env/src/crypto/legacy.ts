import {
  generateKeyPair,
  getKeyPairFromSecretKey,
  decrypt as tweetDecrypt,
  encrypt as tweetEncrypt,
} from './tweetnacl'
import {decodeBase64, encodeBase64} from './util'

/**
 * Legacy (pre post-quantum) encryption based on X25519 + XSalsa20-Poly1305 (tweetnacl box).
 * Kept so existing env files can still be read and migrated.
 */
export function generateLegacyKeys() {
  const {publicKey, secretKey} = generateKeyPair()

  return {
    encryptKey: encodeBase64(publicKey),
    decryptKey: encodeBase64(secretKey),
  }
}

export function getLegacyEncryptKey(decryptKey: string) {
  return encodeBase64(getKeyPairFromSecretKey(decodeBase64(decryptKey)).publicKey)
}

/**
 * Creates a temporal keypair just to encrypt one message.
 * Saves the public key in the result so that the message can be decrypted.
 */
export function encryptLegacy(encryptKey: string, message: string) {
  const encryptPublicKey = decodeBase64(encryptKey)
  const tempPair = generateKeyPair()
  const encrypted = tweetEncrypt(tempPair.secretKey, encryptPublicKey, message)
  const tempPublicKey = encodeBase64(tempPair.publicKey)
  return `${tempPublicKey}:${encrypted}`
}

export function decryptLegacy(decryptKey: string, encrypted: string) {
  const decryptSecretKey = decodeBase64(decryptKey)
  const [messagePublicKey, encryptedMessage] = encrypted.split(':')

  return tweetDecrypt(decryptSecretKey, decodeBase64(messagePublicKey), encryptedMessage)
}
