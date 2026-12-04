import {mkdirSync, writeFileSync} from 'node:fs'
import {createRequire} from 'node:module'
import {generateBindings} from '../src/generateBindings'

/** Generates the fixture bindings the same way `orion rust build` does. */
export default function setup() {
  const addonPath = new URL('./fixture/fixture.node', import.meta.url).pathname
  const addon = createRequire(import.meta.url)(addonPath)
  const directory = new URL('./fixture/bindings/', import.meta.url)
  mkdirSync(directory, {recursive: true})
  for (const file of generateBindings(addon.__orionSchema())) {
    writeFileSync(new URL(file.fileName, directory), file.content)
  }
}
