import {registerHostService} from '@orion-js/helpers'
import {logger} from '@orion-js/logger'
import {MongoDB} from '@orion-js/mongodb'
import {Inject, Service} from '@orion-js/services'
import {JobsRepo} from '../repos/JobsRepo'
import {StartWorkersConfig} from '../types/StartConfig'
import {JobToRun, WorkersInstance} from '../types/Worker'
import {ExecuteJobConfig, Executor} from './Executor'
import {
  getHostJobsManifest,
  HostExecuteAnswer,
  HostExecuteRequest,
  HostFilterRequest,
} from './hostManifest'
import {
  DEFAULT_JOBS_FILTER_TIMEOUT_MS,
  getTakeableJobNames,
  PendingFilterChecks,
} from './jobFilters'
import {getRandomPartition} from './partitions'

/** One `startWorkers` call: its jobs run with its own config and capacity. */
interface HostRegistration {
  config: StartWorkersConfig
  executeConfig: ExecuteJobConfig
  /** Resolves when each execution finishes or becomes stale, by executionId. */
  activeExecutions: Map<string, Promise<void>>
  pendingFilterChecks: PendingFilterChecks
}

/**
 * Jobs when the app runs as a worker of the Rust host (`ORION_HOST=rust`). The host schedules
 * and claims every job; this registers the `jobs` host service so the host can run the jobs
 * of every `startWorkers` call with the same Executor, and decide which ones this app can take.
 */
@Service()
export class HostWorkerService {
  @Inject(() => JobsRepo)
  private jobsRepo: JobsRepo

  @Inject(() => Executor)
  private executor: Executor

  private registrations: HostRegistration[] = []

  start(config: StartWorkersConfig, executeConfig: ExecuteJobConfig): WorkersInstance {
    const registration: HostRegistration = {
      config,
      executeConfig,
      activeExecutions: new Map(),
      pendingFilterChecks: new Map(),
    }
    this.registrations.push(registration)
    this.registerHostService()
    logger.info(`Jobs scheduled by the Rust host: ${Object.keys(config.jobs).join(', ')}`)

    void this.ensureRecords(config).catch(error => {
      logger.error('Error ensuring records for recurrent jobs', {error})
    })
    // Each call applies its own retention to its own jobs, like v4.
    void this.jobsRepo
      .ensureMaxTriesReachedRetention(config.maxTriesReachedRetentionMs, Object.keys(config.jobs))
      .catch(error => logger.error('Error ensuring maxTriesReached retention', {error}))

    let running = true
    return {
      get running() {
        return running
      },
      workersCount: config.workersCount,
      get runningExecutions() {
        return registration.activeExecutions.size
      },
      stop: async () => {
        if (running) {
          running = false
          // The host stops claiming these jobs; late dispatches are rejected as unknown.
          this.registrations = this.registrations.filter(item => item !== registration)
          this.registerHostService()
        }
        await Promise.all(registration.activeExecutions.values())
      },
    }
  }

  registerHostService() {
    registerHostService('jobs', {
      manifest: () => getHostJobsManifest(this.registrations.map(item => item.config)),
      actions: {
        execute: (body: HostExecuteRequest) => this.execute(body),
        filter: (body: HostFilterRequest) => this.filter(body),
      },
    })
  }

  /** The registration that runs a job; the last call that defines a name wins. */
  getOwner(jobName: string): HostRegistration | undefined {
    for (let index = this.registrations.length - 1; index >= 0; index--) {
      if (this.registrations[index].config.jobs[jobName]) return this.registrations[index]
    }
    return undefined
  }

  async ensureRecords(config: StartWorkersConfig) {
    for (const [name, job] of Object.entries(config.jobs)) {
      if (job.type !== 'recurrent') continue
      await this.jobsRepo.ensureJobRecord({...job, name}, getRandomPartition(config.nPartitions))
    }
  }

  async execute(body: HostExecuteRequest): Promise<HostExecuteAnswer> {
    const owner = this.getOwner(body.job.name)
    if (!owner) return {status: 'rejected', reason: 'unknownJob'}

    // The lock time of the call that registered the job, like its own v4 scheduler.
    const jobToRun = {...deserializeJobToRun(body.job), lockTime: owner.config.defaultLockTime}

    // Tracked from now on, so stop() also waits for a dispatch still refreshing its lock.
    const execution = trackExecution(owner, jobToRun.executionId)
    void this.startExecution(owner, jobToRun, execution.settle)
    return await execution.answer
  }

  async startExecution(owner: HostRegistration, jobToRun: JobToRun, settle: SettleExecution) {
    try {
      // Refreshing the lock marks the claim as started, so the host won't give it back, and
      // fences a dispatch that arrives after another execution took the job.
      const job = owner.config.jobs[jobToRun.name]
      const lockTime = job.lockTime ?? jobToRun.lockTime
      const ownsLock = await this.jobsRepo.updateLockTime(jobToRun.jobId, lockTime, jobToRun.lockId)
      if (!ownsLock) return settle({status: 'lockLost'})

      logger.debug(`Starting job execution "${jobToRun.executionId}"`, jobToRun)
      await this.executor.executeJob(owner.executeConfig, jobToRun, () => settle({status: 'stale'}))
      settle({status: 'finished'})
    } catch (error) {
      logger.error(`Unhandled error executing job "${jobToRun.name}"`, {error})
      settle({status: 'failed', message: error?.message ?? String(error)})
    }
  }

  /** Applies each call's getJobsFilter and canTakeJobs to that call's jobs only. */
  async filter(body: HostFilterRequest) {
    const namesByOwner = new Map<HostRegistration, string[]>()
    for (const jobName of body?.jobNames ?? []) {
      const owner = this.getOwner(jobName)
      if (!owner) continue
      namesByOwner.set(owner, [...(namesByOwner.get(owner) ?? []), jobName])
    }

    const takeable = await Promise.all(
      Array.from(namesByOwner, ([owner, jobNames]) =>
        getTakeableJobNames({
          jobs: owner.config.jobs,
          getJobsFilter: owner.config.getJobsFilter,
          jobNames,
          timeoutMs: DEFAULT_JOBS_FILTER_TIMEOUT_MS,
          pendingChecks: owner.pendingFilterChecks,
        }),
      ),
    )
    return {jobNames: takeable.flat()}
  }
}

type SettleExecution = (answer: HostExecuteAnswer) => void

/** Holds the registration's capacity until the first answer: finished, stale or not started. */
function trackExecution(owner: HostRegistration, executionId: string) {
  let resolveAnswer!: (answer: HostExecuteAnswer) => void
  const answer = new Promise<HostExecuteAnswer>(resolve => {
    resolveAnswer = resolve
  })
  let releaseCapacity!: () => void
  const capacity = new Promise<void>(resolve => {
    releaseCapacity = resolve
  })
  owner.activeExecutions.set(executionId, capacity)

  const settle: SettleExecution = result => {
    if (owner.activeExecutions.get(executionId) !== capacity) return
    owner.activeExecutions.delete(executionId)
    releaseCapacity()
    resolveAnswer(result)
  }
  return {answer, settle}
}

/** Params come as the base64 BSON of `{params}`, read like the driver reads documents. */
export function deserializeJobToRun(job: HostExecuteRequest['job']): JobToRun {
  const {paramsBson, ...rest} = job
  const {params} = MongoDB.BSON.deserialize(Buffer.from(paramsBson, 'base64'))
  return {...rest, params}
}
