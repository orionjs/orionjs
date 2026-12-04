import {Inject, Service} from '@orion-js/services'
import type {PaginationParams} from '@orion-js/trpc'
import {ExampleRepository} from 'app/exampleComponent/repos/Example'
import {ExampleId, ExampleType} from 'app/exampleComponent/schemas/ExampleSchema'
import {type ExampleStats, ExampleStatsService} from 'app/rust/example-stats'
import {TextToolsService} from 'app/rust/text-tools'

@Service()
export class ExampleService {
  @Inject(() => ExampleRepository)
  private exampleRepository!: ExampleRepository

  @Inject(() => ExampleStatsService)
  private exampleStats!: ExampleStatsService

  @Inject(() => TextToolsService)
  private textTools!: TextToolsService

  async getAExample(id: ExampleId): Promise<ExampleType> {
    return await this.exampleRepository.getExampleById(id)
  }

  async getExamples(): Promise<ExampleType[]> {
    return await this.exampleRepository.getAllExamples()
  }

  async getPaginatedExamples(
    paginationParams: PaginationParams,
    filter: {name?: string},
  ): Promise<ExampleType[]> {
    return await this.exampleRepository.getPaginatedExamples(paginationParams, filter)
  }

  async getExamplesCount(filter: {name?: string}): Promise<number> {
    return await this.exampleRepository.getExamplesCount(filter)
  }

  /** Computed in Rust (./rust/example-stats) from raw Mongo documents. */
  async getExampleStats(): Promise<ExampleStats> {
    const examples = await this.exampleRepository.getAllExamplesRaw()
    return await this.exampleStats.getExampleStats(examples)
  }

  /** URL slugs for every example name, computed in Rust (./rust/text-tools). */
  async getExampleSlugs(): Promise<string[]> {
    const examples = await this.exampleRepository.getAllExamples()
    return await this.textTools.slugify(examples.map(example => example.name))
  }

  async makeExample() {
    const randomName = Math.random().toString(36).substring(7)
    await this.exampleRepository.createExample(randomName)
  }
}
