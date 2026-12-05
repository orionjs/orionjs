import type {EchoesRequestHandlerRegistrar} from './runtime'
import type {EchoesSchema, InferEchoesSchema} from './schema'

export interface EchoRequestConfig<
  TParamsSchema extends EchoesSchema,
  TReturnsSchema extends EchoesSchema,
> {
  params?: TParamsSchema
  returns?: TReturnsSchema
  resolve(
    params?: InferEchoesSchema<TParamsSchema>,
    context?: any,
  ): Promise<InferEchoesSchema<TReturnsSchema>>
  attemptsBeforeDeadLetter?: number
}

export interface EchoEventConfig<
  TParamsSchema extends EchoesSchema,
  TReturnsSchema extends EchoesSchema,
> {
  params?: TParamsSchema
  returns?: TReturnsSchema
  /** Integer version for persisted Pulse subscription settings. Higher versions win. */
  configVersion?: number
  /** Maximum simultaneous resolve invocations for this event. */
  maxConcurrency?: number
  resolve(
    params?: InferEchoesSchema<TParamsSchema>,
    context?: any,
  ): Promise<InferEchoesSchema<TReturnsSchema>>
  attemptsBeforeDeadLetter?: number
}

export interface EchoBatchItem<TParams = any> {
  params: TParams
  context: Record<string, any>
}

export interface EchoBatchEventConfig<TParamsSchema extends EchoesSchema = any> {
  params?: TParamsSchema
  /** Integer version for persisted Pulse subscription settings. Higher versions win. */
  configVersion?: number
  /** Maximum number of events passed to one resolveBatch invocation. */
  batchSize: number
  /** Maximum simultaneous resolveBatch invocations for this event. */
  maxConcurrency?: number
  resolveBatch(events: EchoBatchItem<InferEchoesSchema<TParamsSchema>>[]): Promise<void>
  attemptsBeforeDeadLetter?: number
}

export type EchoConfig<
  TParamsSchema extends EchoesSchema,
  TReturnsSchema extends EchoesSchema,
  TEchoType extends 'event' | 'request' = 'event' | 'request',
> = (TEchoType extends 'event'
  ? EchoEventConfig<TParamsSchema, TReturnsSchema>
  : EchoRequestConfig<TParamsSchema, TReturnsSchema>) & {
  type: TEchoType
}

export type EchoType<
  TParamsSchema extends EchoesSchema = any,
  TReturnsSchema extends EchoesSchema = any,
  TEchoType extends 'event' | 'request' = 'event' | 'request',
> = {
  params?: TParamsSchema
  returns?: TReturnsSchema
  attemptsBeforeDeadLetter?: number
  configVersion?: number
  maxConcurrency?: number
  receiverMode?: 'single' | 'batch'
  batchSize?: number
  type: TEchoType
  resolve(
    params?: InferEchoesSchema<TParamsSchema>,
    context?: any,
  ): Promise<InferEchoesSchema<TReturnsSchema>>
  onEvent?(event: EchoesReceivedEvent): Promise<void>
  resolveBatch?(events: EchoBatchItem<InferEchoesSchema<TParamsSchema>>[]): Promise<void>
  onEvents?(events: EchoesReceivedEvent[]): Promise<void>
  onRequest(serializedParams: string): any
}

export interface EchoesEventPayload<TParams = any> {
  params: TParams
}

export interface EchoesReceivedEvent<TParams = any> {
  id: string
  topic: string
  data: EchoesEventPayload<TParams>
  /** Consumer group of the service that published the event. */
  publisher?: string
  headers?: Record<string, string>
  createdAt: Date
  attempt: number
}

export interface PublishOptions<TParams = any> {
  topic: string
  params: TParams
}

export interface RequestOptions<TParams> {
  method: string
  service: string
  params: TParams
  retries?: number
  timeout?: number
}

export interface RequestHandlerResponse {
  result?: any
  error?: any
  isUserError?: boolean
  isValidationError?: boolean
  errorInfo?: {
    error: string // 'validationError',
    message: string // 'Validation Error',
    extra?: any // this.extra
    validationErrors?: any // this.validationErrors
    labels?: Record<string, string>
  }
}

export interface MakeRequestParams {
  url: string
  retries?: number
  timeout?: number
  data: {
    body: object
    signature: string
  }
}

export interface RequestMakerResult {
  statusCode: number
  data: object
}

export type RequestMaker = (options: MakeRequestParams) => Promise<RequestMakerResult>

export interface RequestsConfig {
  /**
   * The secret key used to sign all requests. Shared between all your services.
   * You can also set the env var echoes_password or process.env.ECHOES_PASSWORD
   */
  key?: string
  /**
   * The path of the echoes http receiver. Defaults to /echoes-services
   */
  handlerPath?: string
  /**
   * Map of all the services that have echoes requests handlers
   */
  services?: {
    [key: string]: string
  }
  /**
   * A custom function that makes requests to the services.
   */
  makeRequest?: RequestMaker
  /**
   * Registers the HTTP receiver in standalone servers. Orion applications get
   * this from @orion-js/echoes-orion automatically.
   */
  registerHandler?: EchoesRequestHandlerRegistrar
}

export interface EchoesMap {
  [key: string]: EchoType<any, any>
}

export interface EchoesPulseEventsConfig {
  connectionString: string
  consumerGroup: string
  databaseName?: string
  collectionPrefix?: string
  eventRetentionMs?: number | null
  historyRetentionMs?: number | null
  pollIntervalMs?: number
  workerCount?: number
  maxPoolSize?: number
  maxIdleTimeMS?: number
  lockTimeoutMs?: number
  discoveryLockTimeoutMs?: number
  onError?: (error: Error) => void
  /**
   * Subscription defaults used by every Echoes event handled through Pulse.
   * Event-level attemptsBeforeDeadLetter overrides maxRetries when configured.
   */
  subscription?: {
    configVersion?: number
    offsetReset?: 'latest' | 'earliest'
    delivery?: 'at-least-once' | 'at-most-once'
    maxRetries?: number
    retryDelayMs?: number
    retryBackoffMultiplier?: number
    maxConcurrency?: number
  }
}

export interface EchoesEventsConfig {
  /**
   * Pulse, the event transport. Without it the service only handles requests.
   */
  pulse?: EchoesPulseEventsConfig
}

export interface EchoesOptions {
  echoes: EchoesMap
  requests?: RequestsConfig
  events?: EchoesEventsConfig
}

export interface EchoesConfigHandler {
  requests?: RequestsConfig
  echoes?: EchoesMap
  events?: {
    publish<TParams = any>(options: PublishOptions<TParams>): Promise<any>
    close(): Promise<void>
  }
}
