import {afterAll, beforeAll, describe, expect, it} from 'bun:test'
import {generateId, getHostRegistry, sleep} from '@orion-js/helpers'
import {MongoDB} from '@orion-js/mongodb'
import {createEventJob, createRecurrentJob, jobsHistoryRepo, jobsRepo, startWorkers} from '.'
import type {HostExecuteAnswer} from './services/hostManifest'
import type {JobToRun} from './types/Worker'

const previousHost = process.env.ORION_HOST

beforeAll(() => {
  process.env.ORION_HOST = 'rust'
})

afterAll(() => {
  if (previousHost === undefined) delete process.env.ORION_HOST
  else process.env.ORION_HOST = previousHost
})

function getJobsService() {
  const service = getHostRegistry().services.get('jobs')
  if (!service) throw new Error('The jobs host service is not registered')
  return service
}

function execute(job: JobToRun): Promise<HostExecuteAnswer> {
  const {params, ...rest} = job
  const paramsBson = Buffer.from(MongoDB.BSON.serialize({params: params ?? null})).toString(
    'base64',
  )
  return getJobsService().actions.execute({
    job: {...rest, paramsBson},
  }) as Promise<HostExecuteAnswer>
}

/** Claims like the Rust host does, with the lock time it uses. */
async function claim(jobName: string) {
  const jobToRun = await jobsRepo.getJobAndLock([jobName], 30_000)
  if (!jobToRun) throw new Error(`No job "${jobName}" to claim`)
  return jobToRun
}

describe('startWorkers as a worker of the Rust host', () => {
  it('registers the jobs without claiming them', async () => {
    const inputEventName = `event_${generateId()}`
    const inputRecurrentName = `recurrent_${generateId()}`
    let actualRuns = 0
    const eventJob = createEventJob({
      maxParallelExecutionsPerServer: 2,
      canTakeJobs: async () => true,
      resolve: async () => {
        actualRuns++
      },
    })
    const recurrentJob = createRecurrentJob({runEvery: '1s', resolve: async () => {}})

    const instance = startWorkers({
      jobs: {[inputEventName]: eventJob, [inputRecurrentName]: recurrentJob},
      pollInterval: 10,
      nPartitions: 4,
    })
    await eventJob.schedule({params: {a: 1}})
    await sleep(200)
    const actualManifest = getJobsService().manifest() as any
    await instance.stop()

    const actualEvent = await jobsRepo.jobs.findOne({jobName: inputEventName})
    const actualRecurrent = await jobsRepo.jobs.findOne({jobName: inputRecurrentName})
    const actualManifestAfterStop = getJobsService().manifest() as any
    expect(actualRuns).toBe(0)
    expect(actualEvent.lockId).toBeUndefined()
    expect(actualEvent.partition).toBeLessThan(4)
    expect(actualRecurrent.type).toBe('recurrent')
    expect(JSON.parse(JSON.stringify(actualManifest))).toEqual(actualManifest)
    expect(actualManifest.config).toMatchObject({
      workersGroups: [4],
      nPartitions: 4,
    })
    expect(actualManifest.jobs[inputEventName]).toMatchObject({
      type: 'event',
      workersGroup: 0,
      maxParallelExecutionsPerServer: 2,
      hasCanTakeJobs: true,
    })
    expect(actualManifestAfterStop.jobs[inputEventName]).toBeUndefined()
    expect(actualManifest.jobs[inputRecurrentName]).toEqual({
      type: 'recurrent',
      workersGroup: 0,
      hasCanTakeJobs: false,
      maxParallelExecutionsPerServer: null,
    })
  })

  it('executes a claimed job with its params and writes the result', async () => {
    const inputName = `event_${generateId()}`
    const inputDate = new Date('2025-01-01T00:00:00.000Z')
    let actualParams: any
    const job = createEventJob({
      resolve: async params => {
        actualParams = params
        return {ok: true}
      },
    })
    const instance = startWorkers({jobs: {[inputName]: job}})
    await job.schedule({params: {date: inputDate, count: 2, ratio: 1.5}})

    const jobToRun = await claim(inputName)
    const actualAnswer = await execute(jobToRun)
    await instance.stop()
    await sleep(50)

    expect(actualAnswer).toEqual({status: 'finished'})
    expect(actualParams.date).toBeInstanceOf(Date)
    expect(actualParams).toEqual({date: inputDate, count: 2, ratio: 1.5})
    expect(await jobsRepo.jobs.findOne({_id: jobToRun.jobId})).toBeNull()
    const actualHistory = await jobsHistoryRepo.history.findOne({executionId: jobToRun.executionId})
    expect(actualHistory.status).toBe('success')
  })

  it('does not run a job whose lock is no longer owned or that it does not know', async () => {
    const inputName = `event_${generateId()}`
    let actualRuns = 0
    const job = createEventJob({resolve: async () => void actualRuns++})
    const instance = startWorkers({jobs: {[inputName]: job}})
    await job.schedule({params: {}})
    const jobToRun = await claim(inputName)

    const actualLockLost = await execute({...jobToRun, lockId: 'other-lock'})
    const actualUnknown = await execute({...jobToRun, name: `unknown_${generateId()}`})
    await instance.stop()
    const actualAfterStop = await execute(jobToRun)

    expect(actualLockLost).toEqual({status: 'lockLost'})
    expect(actualUnknown).toEqual({status: 'rejected', reason: 'unknownJob'})
    expect(actualAfterStop).toEqual({status: 'rejected', reason: 'unknownJob'})
    expect(actualRuns).toBe(0)
  })

  it('answers stale when the lock expires and stop waits for running executions', async () => {
    const inputStaleName = `stale_${generateId()}`
    const inputSlowName = `slow_${generateId()}`
    let slowFinished = false
    const staleJob = createEventJob({lockTime: 50, resolve: () => sleep(300)})
    const slowJob = createEventJob({
      resolve: async () => {
        await sleep(150)
        slowFinished = true
      },
    })
    const instance = startWorkers({jobs: {[inputStaleName]: staleJob, [inputSlowName]: slowJob}})
    await staleJob.schedule({params: {}})
    await slowJob.schedule({params: {}})

    const actualStale = await execute(await claim(inputStaleName))
    const slowAnswer = execute(await claim(inputSlowName))
    await sleep(20)
    const runningBeforeStop = instance.runningExecutions
    await instance.stop()

    expect(actualStale).toEqual({status: 'stale'})
    expect(runningBeforeStop).toBe(1)
    expect(slowFinished).toBe(true)
    expect(await slowAnswer).toEqual({status: 'finished'})
    await sleep(300) // the stale execution keeps running detached
  })

  it('filters with getJobsFilter and canTakeJobs', async () => {
    const inputNames = [`a_${generateId()}`, `b_${generateId()}`, `c_${generateId()}`]
    const resolve = async () => {}
    const instance = startWorkers({
      jobs: {
        [inputNames[0]]: createEventJob({resolve}),
        [inputNames[1]]: createEventJob({resolve, canTakeJobs: async () => false}),
        [inputNames[2]]: createEventJob({resolve}),
      },
      getJobsFilter: async () => ({deny: [inputNames[2]]}),
    })

    const actual = await getJobsService().actions.filter({jobNames: [...inputNames, 'unknown']})
    await instance.stop()

    expect(actual).toEqual({jobNames: [inputNames[0]]})
  })

  it('keeps the jobs and config of every startWorkers call', async () => {
    const migrateName = `migrate_${generateId()}`
    const appEventName = `appEvent_${generateId()}`
    const appSlowName = `appSlow_${generateId()}`
    const appDeniedName = `appDenied_${generateId()}`
    const actualMaxTriesReached: string[] = []
    let actualMigrateLockTime: number
    const migrations = startWorkers({
      defaultLockTime: 1_200_000,
      workersCount: 1,
      getJobsFilter: async () => ({allow: [migrateName]}),
      onMaxTriesReached: async () => void actualMaxTriesReached.push('migrations'),
      jobs: {
        [migrateName]: createRecurrentJob({
          runEvery: 30_000,
          resolve: async (_, context) => {
            actualMigrateLockTime = context.record.lockTime
          },
        }),
      },
    })
    const appEvent = createEventJob({resolve: async () => {}})
    const appSlow = createEventJob({resolve: () => sleep(200)})
    const app = startWorkers({
      workersCount: 3,
      maxTries: 1,
      onMaxTriesReached: async () => void actualMaxTriesReached.push('app'),
      jobs: {
        [appEventName]: appEvent,
        [appSlowName]: appSlow,
        [appDeniedName]: createEventJob({canTakeJobs: async () => false, resolve: async () => {}}),
      },
    })
    const actualManifest = getJobsService().manifest() as any
    const actualFilter = await getJobsService().actions.filter({
      jobNames: [migrateName, appEventName, appDeniedName],
    })

    let migrateRecord: any
    while (!migrateRecord) migrateRecord = await jobsRepo.jobs.findOne({jobName: migrateName})
    const actualMigrate = await execute(await claim(migrateName))
    await appEvent.schedule({params: {}})
    await jobsRepo.jobs.updateOne({jobName: appEventName}, {$set: {tries: 1}})
    const actualAppEvent = await execute(await claim(appEventName))
    await appSlow.schedule({params: {}})
    const slowAnswer = execute(await claim(appSlowName))
    await sleep(20)
    const stopStartedAt = Date.now()
    await migrations.stop()
    const actualMigrationsStopMs = Date.now() - stopStartedAt
    const actualAppRunning = app.runningExecutions
    await app.stop()

    expect(Object.keys(actualManifest.jobs).sort()).toEqual(
      [migrateName, appEventName, appSlowName, appDeniedName].sort(),
    )
    expect(actualManifest.config).toEqual({
      workersGroups: [1, 3],
      nPartitions: 1,
      hasJobsFilter: true,
    })
    expect(actualManifest.jobs[migrateName]).toMatchObject({workersGroup: 0})
    expect(actualManifest.jobs[appEventName]).toMatchObject({workersGroup: 1})
    expect(actualFilter).toEqual({jobNames: [migrateName, appEventName]})
    expect(actualMigrate).toEqual({status: 'finished'})
    expect(actualMigrateLockTime).toBe(1_200_000)
    expect(actualAppEvent).toEqual({status: 'finished'})
    expect(actualMaxTriesReached).toEqual(['app'])
    const appEventRecord = await jobsRepo.jobs.findOne({jobName: appEventName})
    expect(appEventRecord.status).toBe('maxTriesReached')
    expect(actualMigrationsStopMs).toBeLessThan(100)
    expect(actualAppRunning).toBe(1)
    expect(await slowAnswer).toEqual({status: 'finished'})
  })
})
