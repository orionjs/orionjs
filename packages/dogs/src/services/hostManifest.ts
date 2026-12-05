import {JobDefinition} from '../types/JobsDefinition'
import {StartWorkersConfig} from '../types/StartConfig'
import {JobToRun} from '../types/Worker'

/**
 * The `jobs.execute` request of the Rust host. `paramsBson` is the base64 BSON of `{params}`.
 */
export interface HostExecuteRequest {
  job: Omit<JobToRun, 'params'> & {paramsBson: string}
}

export type HostExecuteAnswer =
  /** The executor finished: it already wrote the success, error or max tries. */
  | {status: 'finished'}
  /** The execution became stale. It keeps running here but no longer owns the job. */
  | {status: 'stale'}
  /** Another execution owns the job; it was not run. */
  | {status: 'lockLost'}
  /** It was not run and the record was not touched, so the host can give the claim back. */
  | {status: 'rejected'; reason: 'unknownJob'}
  /** The executor threw an unexpected error. */
  | {status: 'failed'; message: string}

export interface HostFilterRequest {
  jobNames: string[]
}

/** Only what the host reads to claim the job. */
function getJobManifest(job: JobDefinition, workersGroup: number) {
  return {
    type: job.type,
    /** The startWorkers call that registered it; Node runs it with that call's config. */
    workersGroup,
    hasCanTakeJobs: Boolean(job.canTakeJobs),
    maxParallelExecutionsPerServer:
      job.type === 'event' ? (job.maxParallelExecutionsPerServer ?? null) : null,
  }
}

/**
 * What the Rust host needs to claim this app's jobs: the union of the jobs of every
 * `startWorkers` call. Each call is a workers group with its own `workersCount`, so the host
 * keeps the capacity of each call separate, like independent v4 schedulers.
 * Only serializable values; functions are reported as `has*` flags.
 */
export function getHostJobsManifest(configs: StartWorkersConfig[]) {
  const jobs: Record<string, ReturnType<typeof getJobManifest>> = {}
  configs.forEach((config, workersGroup) => {
    for (const [name, job] of Object.entries(config.jobs)) {
      jobs[name] = getJobManifest(job, workersGroup)
    }
  })

  return {
    config: {
      workersGroups: configs.map(config => config.workersCount),
      nPartitions: Math.max(1, ...configs.map(config => config.nPartitions)),
      hasJobsFilter: configs.some(config => Boolean(config.getJobsFilter)),
    },
    jobs,
  }
}
