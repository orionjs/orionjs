import {getHostRegistry, registerHostService} from '@orion-js/helpers'
import express from 'express'
import request from 'supertest'
import {registerHostEndpoint} from './host'

describe('host endpoint', () => {
  const previousToken = process.env.ORION_HOST_TOKEN

  beforeAll(() => {
    process.env.ORION_HOST_TOKEN = 'a'.repeat(64)
    registerHostService('test', {manifest: () => ({ok: true}), actions: {echo: async body => body}})
  })

  afterAll(() => {
    getHostRegistry().services.delete('test')
    if (previousToken === undefined) delete process.env.ORION_HOST_TOKEN
    else process.env.ORION_HOST_TOKEN = previousToken
  })

  function createApp() {
    const app = express()
    registerHostEndpoint(app)
    return app
  }

  it('runs actions for requests with the host token', async () => {
    const actualResponse = await request(createApp())
      .post('/__orion/host/test.echo')
      .set('x-orion-host-token', 'a'.repeat(64))
      .send({hello: 'host'})
    expect(actualResponse.status).toBe(200)
    expect(actualResponse.body).toEqual({hello: 'host'})
  })

  it('ignores requests without the host token', async () => {
    for (const token of [undefined, 'b'.repeat(64), 'ñ'.repeat(64)]) {
      const pending = request(createApp()).post('/__orion/host/test.echo').send({})
      const actualResponse = await (token ? pending.set('x-orion-host-token', token) : pending)
      expect(actualResponse.status).toBe(404)
    }
  })

  it('answers 503 for actions that are not registered yet', async () => {
    const actualResponse = await request(createApp())
      .post('/__orion/host/missing.action')
      .set('x-orion-host-token', 'a'.repeat(64))
      .send({})
    expect(actualResponse.status).toBe(503)
  })
})
