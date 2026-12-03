import {describe, expect, it} from 'bun:test'
import {decrypt, encrypt, generateKeys, generateLegacyKeys, getEncryptKey, isPostQuantum} from '.'

const legacySecretKey = 'QShwQT1+d5wk/F6FVpT5VmZFXm50aFRt9/LaDbwSEGo='
const legacyEncrypted =
  'nQCxsZxjVkOABeQSdIhYK7jSMYKUggUm9IWUGLpY3i4=:9gvH5IOhV/q5R4ngUIk2onf5oEZM5dIU89PRZ5TGjnnfcnrwkssLqsACNDmr0m4jQZVo0nBL'

describe('Asymetric encryption lib', () => {
  it('should generate post-quantum public and private keys', () => {
    const {decryptKey, encryptKey} = generateKeys()

    expect(isPostQuantum(decryptKey)).toBe(true)
    expect(isPostQuantum(encryptKey)).toBe(true)
    expect(decryptKey).not.toEqual(encryptKey)
  })

  it('should decrypt a message using the decrypt key', () => {
    const inputMessage = 'hello ñandú 🔐'
    const {encryptKey, decryptKey} = generateKeys()

    const encrypted = encrypt(encryptKey, inputMessage)

    expect(isPostQuantum(encrypted)).toBe(true)
    expect(decrypt(decryptKey, encrypted)).toEqual(inputMessage)
  })

  it('should decrypt an empty message', () => {
    const {encryptKey, decryptKey} = generateKeys()

    expect(decrypt(decryptKey, encrypt(encryptKey, ''))).toEqual('')
  })

  it('should not produce two equal encryptions for the same message', () => {
    const {encryptKey} = generateKeys()

    expect(encrypt(encryptKey, 'hello')).not.toEqual(encrypt(encryptKey, 'hello'))
  })

  it('should fail to decrypt with another post-quantum key', () => {
    const encrypted = encrypt(generateKeys().encryptKey, 'hello')

    expect(() => decrypt(generateKeys().decryptKey, encrypted)).toThrow('Could not decrypt message')
  })

  it('should fail to decrypt a tampered message', () => {
    const {encryptKey, decryptKey} = generateKeys()
    const encrypted = encrypt(encryptKey, 'hello')
    const lastChar = encrypted.at(-2) === 'A' ? 'B' : 'A'
    const tampered = `${encrypted.slice(0, -2)}${lastChar}${encrypted.at(-1)}`

    expect(() => decrypt(decryptKey, tampered)).toThrow('Could not decrypt message')
  })

  it('should derive the encrypt key from the decrypt key', () => {
    const postQuantum = generateKeys()
    const legacy = generateLegacyKeys()

    expect(getEncryptKey(postQuantum.decryptKey)).toEqual(postQuantum.encryptKey)
    expect(getEncryptKey(legacy.decryptKey)).toEqual(legacy.encryptKey)
  })

  it('should still decrypt and encrypt legacy messages', () => {
    const {encryptKey, decryptKey} = generateLegacyKeys()

    const encrypted = encrypt(encryptKey, 'hello')

    expect(isPostQuantum(encrypted)).toBe(false)
    expect(decrypt(decryptKey, encrypted)).toEqual('hello')
    expect(decrypt(legacySecretKey, legacyEncrypted)).toEqual('this_is_secret')
  })

  it('should throw a clear error when the key and message schemes do not match', () => {
    const postQuantumEncrypted = encrypt(generateKeys().encryptKey, 'hello')

    expect(() => decrypt(legacySecretKey, postQuantumEncrypted)).toThrow(
      'The message uses post-quantum encryption but the secret key is a legacy key',
    )
    expect(() => decrypt(generateKeys().decryptKey, legacyEncrypted)).toThrow(
      'The message uses legacy encryption but the secret key is a post-quantum key',
    )
  })
})
