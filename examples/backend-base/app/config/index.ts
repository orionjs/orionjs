import './options'
import {type Component, mergeComponents} from '@orion-js/components'
import startEchoes from './echoes'
import startGraphQL from './graphql'
import startHttp from './http'
import startJobs from './jobs'
import './migrations'

/** GraphQL subscriptions are not part of components, so they are passed apart. */
export async function startApp<T extends Component<any>[]>(
  components: [...T],
  options: {subscriptions?: any[]} = {},
) {
  const controllers = mergeComponents(components)

  await startEchoes(controllers.echoes)
  startGraphQL(controllers.resolvers, controllers.modelResolvers, options.subscriptions ?? [])
  startHttp(controllers.routes)
  startJobs(controllers.jobs)

  return {procedures: controllers.trpc}
}
