import prompts from 'prompts'
import YAML from 'yaml'
import {isPostQuantum} from '../../crypto'
import {writeFile} from '../../files'
import {getConfig} from '../add/getConfig'
import {migrateConfig} from './migrateConfig'

interface MigrateOptions {
  path?: string
  secret?: string
}

/**
 * Migrates an env config file to a new post-quantum keypair, re-encrypting all keys.
 * Upgrades legacy files and can also be used to rotate the keypair of post-quantum files.
 */
export default async function envMigrate({path, secret}: MigrateOptions) {
  if (!path) {
    path = '.env.local.yml'
  }

  const config = getConfig(path)
  const wasPostQuantum = isPostQuantum(config.publicKey)
  const currentSecret = secret ?? (await promptForSecret())

  const result = migrateConfig(config, currentSecret)
  writeFile(path, YAML.stringify(result.config))

  const count = Object.keys(result.config.encryptedKeys).length
  console.log('')
  console.log(
    wasPostQuantum
      ? `Keypair rotated. ${count} keys were re-encrypted.`
      : `Env file migrated to post-quantum encryption. ${count} keys were re-encrypted.`,
  )
  console.log('')
  console.log('New secret key (save this securely, the old one no longer works):')
  console.log('')
  console.log(result.secretKey)
  console.log('')
  console.log(
    'Remember to update ORION_ENV_SECRET_KEY everywhere it is used (local env, CI, secret managers).',
  )
  console.log('')
}

async function promptForSecret(): Promise<string> {
  const response = await prompts({
    type: 'password',
    name: 'secret',
    message: 'Current secret key',
  })

  if (!response.secret) {
    throw new Error('Secret is required')
  }

  return response.secret as string
}
