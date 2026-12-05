import {afterAll, beforeAll, describe, expect, it} from 'bun:test'
import {generateId, getHostRegistry, sleep} from '@orion-js/helpers'
import {MongoDB} from '@orion-js/mongodb'
import {createEventJob, jobsRepo, startWorkers} from '.'
import {deserializeJobToRun} from './services/HostWorkerService'

const previousHost = process.env.ORION_HOST

beforeAll(() => {
  process.env.ORION_HOST = 'rust'
})

afterAll(() => {
  if (previousHost === undefined) delete process.env.ORION_HOST
  else process.env.ORION_HOST = previousHost
})

describe('Rust host: params, retention and stop', () => {
  it('reads the params like the driver reads documents', () => {
    const inputParams = {
      big: MongoDB.BSON.Long.fromString('9007199254740993'),
      price: {$literal: 1},
      at: new Date('2025-01-01T00:00:00.123Z'),
    }
    const paramsBson = Buffer.from(MongoDB.BSON.serialize({params: inputParams})).toString('base64')

    const actual = deserializeJobToRun({
      jobId: 'job-id',
      executionId: 'execution-id',
      lockId: 'execution-id',
      name: 'job',
      type: 'event',
      tries: 1,
      lockTime: 30_000,
      priority: 100,
      paramsBson,
    })

    expect(actual.params.big.toString()).toBe('9007199254740993')
    expect(actual.params.price).toEqual({$literal: 1})
    expect(actual.params.at).toEqual(inputParams.at)
  })

  it('keeps missing params missing and null params null', () => {
    const toBase64 = (document: object) =>
      Buffer.from(MongoDB.BSON.serialize(document)).toString('base64')
    const inputJob = {
      jobId: 'job-id',
      executionId: 'execution-id',
      lockId: 'execution-id',
      name: 'job',
      type: 'recurrent' as const,
      tries: 1,
      lockTime: 30_000,
      priority: 100,
    }

    const actualMissing = deserializeJobToRun({...inputJob, paramsBson: toBase64({})})
    const actualNull = deserializeJobToRun({...inputJob, paramsBson: toBase64({params: null})})

    expect(actualMissing.params).toBeUndefined()
    expect(actualNull.params).toBeNull()
  })

  it('applies the retention of each call only to its own jobs', async () => {
    const inputOwnName = `own_${generateId()}`
    const inputOtherName = `other_${generateId()}`
    const inputExpiresAt = new Date(Date.now() + 60_000)
    const raw = await jobsRepo.jobs.getRawCollection()
    for (const jobName of [inputOwnName, inputOtherName]) {
      await raw.insertOne({
        _id: generateId(),
        jobName,
        type: 'event',
        priority: 100,
        nextRunAt: new Date(),
        status: 'maxTriesReached',
        maxTriesReachedAt: new Date(),
        expiresAt: inputExpiresAt,
      })
    }

    const instance = startWorkers({
      jobs: {[inputOwnName]: createEventJob({resolve: async () => {}})},
      maxTriesReachedRetentionMs: null,
    })
    await sleep(200)
    await instance.stop()

    const actualOwn = await raw.findOne({jobName: inputOwnName})
    const actualOther = await raw.findOne({jobName: inputOtherName})
    expect(actualOwn.expiresAt).toBeUndefined()
    expect(actualOther.expiresAt).toEqual(inputExpiresAt)
  })

  it('stop waits for a dispatch that is still refreshing its lock', async () => {
    const inputName = `refresh_${generateId()}`
    let actualRan = false
    const job = createEventJob({
      resolve: async () => {
        actualRan = true
      },
    })
    const instance = startWorkers({jobs: {[inputName]: job}})
    await job.schedule({params: {}})
    const jobToRun = await jobsRepo.getJobAndLock([inputName], 30_000)
    const originalUpdateLockTime = jobsRepo.updateLockTime
    let releaseRefresh!: () => void
    const refreshGate = new Promise<void>(resolve => {
      releaseRefresh = resolve
    })
    jobsRepo.updateLockTime = async (...args) => {
      await refreshGate
      return originalUpdateLockTime.apply(jobsRepo, args)
    }

    try {
      const {params, ...rest} = jobToRun
      const paramsBson = Buffer.from(MongoDB.BSON.serialize({params})).toString('base64')
      const answer = getHostRegistry()
        .services.get('jobs')
        .actions.execute({job: {...rest, paramsBson}})
      let stopped = false
      const stopping = instance.stop().then(() => {
        stopped = true
      })
      await sleep(50)
      const actualStoppedBeforeRefresh = stopped
      releaseRefresh()
      await stopping

      expect(actualStoppedBeforeRefresh).toBe(false)
      expect(actualRan).toBe(true)
      expect(await answer).toEqual({status: 'finished'})
    } finally {
      jobsRepo.updateLockTime = originalUpdateLockTime
    }
  })
})
