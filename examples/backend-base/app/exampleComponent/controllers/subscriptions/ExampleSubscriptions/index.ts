import {createSubscription, Subscription, Subscriptions} from '@orion-js/graphql'

@Subscriptions()
export default class ExampleSubscriptions {
  /** Published by the createExample mutation, over the /subscriptions WebSocket. */
  @Subscription()
  exampleCreated = createSubscription({
    returns: 'string',
  })
}
