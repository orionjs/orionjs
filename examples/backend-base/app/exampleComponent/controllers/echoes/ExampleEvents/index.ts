import {createEchoEvent, EchoEvent, Echoes} from '@orion-js/echoes'
import {logger} from '@orion-js/logger'
import {Inject} from '@orion-js/services'
import ExampleJobs from 'app/exampleComponent/controllers/jobs/ExampleJobs'

/**
 * With the Rust host, the host consumes these events and delivers them here.
 */
@Echoes()
export class ExampleEvents {
  @Inject(() => ExampleJobs)
  private exampleJobs!: ExampleJobs

  @EchoEvent()
  'example.created' = createEchoEvent({
    params: {
      exampleId: {type: String},
    },
    resolve: async params => {
      if (!params) throw new Error('Missing params')
      logger.info('Example created, scheduling its processing', {exampleId: params.exampleId})
      await this.exampleJobs.processExample.schedule({params: {exampleId: params.exampleId}})
    },
  })
}
