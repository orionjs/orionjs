import {createRoute, Route, Routes} from '@orion-js/http'
import {Inject} from '@orion-js/services'
import {ExampleId} from 'app/exampleComponent/schemas/ExampleSchema'
import {ExampleService} from 'app/exampleComponent/services/ExampleService'

@Routes()
export default class ExampleRoutes {
  @Inject(() => ExampleService)
  private exampleService!: ExampleService

  @Route()
  exampleStats = createRoute({
    path: '/example-stats',
    method: 'get',
    resolve: async () => {
      return {body: await this.exampleService.getExampleStats()}
    },
  })

  @Route()
  exampleSlugs = createRoute({
    path: '/example-slugs',
    method: 'get',
    resolve: async () => {
      return {body: await this.exampleService.getExampleSlugs()}
    },
  })

  @Route()
  example = createRoute({
    path: '/example/:exampleId',
    method: 'get',
    resolve: async req => {
      if (!req) throw new Error('Missing request')
      const {exampleId} = req.params
      return {
        body: await this.exampleService.getAExample(exampleId as ExampleId),
      }
    },
  })
}
