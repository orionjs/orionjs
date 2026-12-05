import {mkdirSync, rmSync, writeFileSync} from 'node:fs'
import {internalGetEnv} from '@orion-js/env'
import express from 'express'
import {registerHostEndpoint} from './host'
import {registerReplEndpoint} from './repl'

global.appRef = null
global.serverRef = null

export interface StartOrionOptions {
  keepAliveTimeout?: number
}

/**
 * Set by the Orionjs Rust host. The host owns the public port and forwards the
 * requests it doesn't handle to this unix socket.
 */
export const getHostSocketPath = (): string | undefined => process.env.ORION_HOST_SOCKET

function listen(app: express.Express, port: number) {
  const socketPath = getHostSocketPath()
  if (!socketPath) return app.listen(port)

  // Only the host can reach the socket. Trust the hop it adds (the client's address), not the
  // X-Forwarded-For entries the client sent.
  app.set('trust proxy', 1)
  rmSync(socketPath, {force: true})
  return app.listen(socketPath)
}

export const startServer = (
  port: number = Number(internalGetEnv('http_port', 'PORT')),
  otherOptions: StartOrionOptions = {},
) => {
  const app = getApp()

  const server = listen(app, port)
  global.serverRef = server

  if (otherOptions.keepAliveTimeout) {
    server.keepAliveTimeout = otherOptions.keepAliveTimeout // Ensure all inactive connections are terminated by the ALB, by setting this a few seconds higher than the ALB idle timeout
    server.headersTimeout = otherOptions.keepAliveTimeout + 1000
  }

  if (process.env.ORION_REPL) {
    registerReplEndpoint()
    try {
      mkdirSync('.orion', {recursive: true})
      writeFileSync('.orion/port', String(port))
    } catch {}
  }

  return app
}

export const getApp = (): express.Express => {
  if (global.appRef) return global.appRef as express.Express

  const app = express()
  if (getHostSocketPath()) registerHostEndpoint(app)

  global.appRef = app

  return app
}

export const getServer = () => {
  return global.serverRef
}
