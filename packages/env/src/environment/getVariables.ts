import {decrypt, isPostQuantum} from '../crypto'

/**
 * 1.0: legacy encryption (X25519 + XSalsa20-Poly1305)
 * 2.0: post-quantum hybrid encryption (X-Wing: ML-KEM-768 + X25519, AES-256-GCM)
 */
export const CURRENT_CONFIG_VERSION = '2.0'

export interface Config {
  version: string
  publicKey: string
  cleanKeys: {
    [key: string]: string
  }
  encryptedKeys: {
    [key: string]: string
  }
  readFromSecret?: {
    [key: string]: string[]
  }
}

export interface Variables {
  [key: string]: string
}

function readSecrets(readFromSecret): {variables: Variables; secretKey: string} {
  const variables: Variables = {}
  let secretKey = null
  if (!readFromSecret) return {variables, secretKey}
  for (const secretName in readFromSecret) {
    const keys = readFromSecret[secretName]
    if (!process.env[secretName]) {
      console.warn(
        `@orion/env could not find the secret "${secretName}" in the environment. Related variables will be undefined.`,
      )
      continue
    }

    try {
      const values = JSON.parse(process.env[secretName])
      if (values.ORION_ENV_SECRET_KEY) {
        secretKey = values.ORION_ENV_SECRET_KEY
      }
      for (const key of keys) {
        if (values[key]) {
          variables[key] = values[key]
        } else {
          console.warn(
            `@orion/env could not find the variable "${key}" in the secret "${secretName}". Related variables will be undefined.`,
          )
        }
      }
    } catch {
      console.warn(
        `'@orion/env found a the secret "${secretName}" variable in the environment but it is not a valid JSON. Related variables will be undefined.'`,
      )
    }
  }
  return {variables, secretKey: secretKey}
}

function getSchemeMismatchHint(decryptKey: string, encrypted: string) {
  if (isPostQuantum(decryptKey) === isPostQuantum(encrypted)) return ''
  if (isPostQuantum(encrypted)) {
    return '. The env file uses post-quantum encryption but the secret key is a legacy key, use the secret key printed by "orion-env migrate"'
  }
  return '. The env file uses legacy encryption but the secret key is a post-quantum key, run "orion-env migrate" to upgrade the env file'
}

export function getVariables(config: Config, secretKey?: string): Variables {
  const {cleanKeys, encryptedKeys, readFromSecret} = config
  const {variables, secretKey: foundSecretKey} = readSecrets(readFromSecret)
  const decryptKey = foundSecretKey || secretKey
  if (!decryptKey) {
    throw new Error(
      'Orion encrypted env was passed but process.env.ORION_ENV_SECRET_KEY is not defined',
    )
  }

  for (const key in cleanKeys) {
    const value = cleanKeys[key]
    variables[key] = value
  }

  for (const key in encryptedKeys) {
    const encrypted = encryptedKeys[key]
    try {
      variables[key] = decrypt(decryptKey, encrypted)
    } catch {
      throw new Error(
        `Orion encrypted env was passed but process.env.ORION_ENV_SECRET_KEY is not the right key for "${key}"${getSchemeMismatchHint(decryptKey, encrypted)}`,
      )
    }
  }
  return variables
}
