import {logger} from '@orion-js/logger'
import {registerTRPCRoute} from '@orion-js/trpc'
import {startApp} from './config'
import {t} from './config/trpc'
import exampleComponent from './exampleComponent'
import subscriptions from './exampleComponent/controllers/subscriptions'

const {procedures} = await startApp([exampleComponent], {subscriptions})
const appRouter = t.router(procedures)

registerTRPCRoute({appRouter})
logger.info('tRPC started at /trpc')

export type AppRouter = typeof appRouter
