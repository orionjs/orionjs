import {createEventJob, EventJob, Jobs} from '@orion-js/dogs'
import {publish} from '@orion-js/echoes'
import {logger} from '@orion-js/logger'

/**
 * The recurrent createExamples job moved to the Rust host (server/src/jobs.rs). With the Rust
 * host, the host claims processExample and runs it here.
 */
@Jobs()
export default class ExampleJobs {
  @EventJob()
  processExample = createEventJob({
    params: {
      exampleId: {type: String},
    },
    resolve: async params => {
      logger.info('Processing example...', {exampleId: params.exampleId})
      await publish({topic: 'example.processed', params: {exampleId: params.exampleId}})
    },
  })
}
