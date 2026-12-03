import {describe, expect, it} from 'bun:test'
import {decrypt, encrypt, generateKeys, isPostQuantum} from '../../crypto'
import {Config, getVariables} from '../../environment/getVariables'
import {migrateConfig} from './migrateConfig'

const legacySecretKey = 'QShwQT1+d5wk/F6FVpT5VmZFXm50aFRt9/LaDbwSEGo='

function getLegacyConfig(): Config {
  return {
    version: '1.0',
    publicKey: 'quyw/56O1P/BmjlHGfguZD27zKbjOtxNBDOTz+FOYho=',
    cleanKeys: {a_key: 'a_value'},
    encryptedKeys: {
      secret1:
        'nQCxsZxjVkOABeQSdIhYK7jSMYKUggUm9IWUGLpY3i4=:9gvH5IOhV/q5R4ngUIk2onf5oEZM5dIU89PRZ5TGjnnfcnrwkssLqsACNDmr0m4jQZVo0nBL',
    },
    readFromSecret: {},
  }
}

describe('migrateConfig', () => {
  it('should migrate a legacy config to post-quantum encryption', () => {
    const inputConfig = getLegacyConfig()

    const actual = migrateConfig(inputConfig, legacySecretKey)

    expect(actual.config.version).toEqual('2.0')
    expect(isPostQuantum(actual.config.publicKey)).toBe(true)
    expect(isPostQuantum(actual.secretKey)).toBe(true)
    expect(isPostQuantum(actual.config.encryptedKeys.secret1)).toBe(true)
    expect(actual.config.cleanKeys).toEqual(inputConfig.cleanKeys)
    expect(getVariables(actual.config, actual.secretKey)).toEqual({
      a_key: 'a_value',
      secret1: 'this_is_secret',
    })
  })

  it('should rotate the keypair of a post-quantum config', () => {
    const keys = generateKeys()
    const inputConfig: Config = {
      version: '2.0',
      publicKey: keys.encryptKey,
      cleanKeys: {},
      encryptedKeys: {secret: encrypt(keys.encryptKey, 'value')},
    }

    const actual = migrateConfig(inputConfig, keys.decryptKey)

    expect(actual.secretKey).not.toEqual(keys.decryptKey)
    expect(decrypt(actual.secretKey, actual.config.encryptedKeys.secret)).toEqual('value')
  })

  it('should throw when the secret key does not belong to the config', () => {
    const inputConfig = getLegacyConfig()

    expect(() => migrateConfig(inputConfig, generateKeys().decryptKey)).toThrow(
      'Failed to decrypt key "secret1". Is the secret key correct?',
    )
    expect(() => migrateConfig(inputConfig, 'not a key')).toThrow(
      'The secret key is not a valid orion-env secret key',
    )
  })
})
