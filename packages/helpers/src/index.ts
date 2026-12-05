import createMap from './createMap'
import createMapArray from './createMapArray'
import generateId from './generateId'
import hashObject from './hashObject'
import sleep from './sleep'

export * from './clone'

import type {OrionErrorInformation} from './Errors'
// Import all error-related exports from the Errors module
import {
  isOrionError,
  isPermissionsError,
  isUserError,
  OrionError,
  PermissionsError,
  UserError,
} from './Errors'

export * from './composeMiddlewares'
export * from './generateUUID'
export * from './normalize'
export * from './retries'
export * from './searchTokens'
export * from './shortenMongoId'
export {
  // Utility functions
  createMap,
  createMapArray,
  generateId,
  hashObject,
  sleep,
  // Error classes
  OrionError,
  PermissionsError,
  UserError,
  // Error type guards
  isOrionError,
  isUserError,
  isPermissionsError,
}

export type {OrionErrorInformation}
export * from './host'
