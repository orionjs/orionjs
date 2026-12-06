import {env} from '@orion-js/env'
import {
  getServiceSubscriptions,
  ModelsResolversMap,
  startGraphQL as orionStartGraphQL,
  resolversSchemas,
} from '@orion-js/graphql'
import {logger} from '@orion-js/logger'
import {GlobalResolversMap} from '@orion-js/models'
import {isEmpty} from 'lodash-es'

export default function startGraphQL(
  resolvers: GlobalResolversMap,
  modelResolvers: ModelsResolversMap,
  subscriptions: any[],
) {
  if (isEmpty(resolvers)) return

  orionStartGraphQL({
    resolvers: {
      ...resolvers,
      ...resolversSchemas,
    },
    modelResolvers,
    subscriptions: Object.assign({}, ...subscriptions.map(getServiceSubscriptions)),
    useGraphiql: env.env !== 'prod', // show graphiql only in dev
  })

  logger.info('GraphQL started ✅')
}
