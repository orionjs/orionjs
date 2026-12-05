import '@orion-js/echoes-orion'
import {EchoesMap, startService} from '@orion-js/echoes'
import {env} from '@orion-js/env'
import {logger} from '@orion-js/logger'
import {services} from './services'

export default async function startEchoes(echoes: EchoesMap) {
  await startService({
    echoes,
    requests: {
      key: env.echoes_password,
      services,
    },
    events: {
      pulse: {
        connectionString: env.mongo_url,
        consumerGroup: 'backend-base',
      },
    },
  })
  logger.info('Echoes started ✅')
}
