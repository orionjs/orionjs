import {join} from 'node:path'
import chalk from 'chalk'
import cleanDirectory from '../dev/watchAndCompile/cleanDirectory'
import {buildRust, hasRustLibraries} from '../rust'
import {build} from './build'
import {checkTs} from './checkTs'

export default async function (options: {output?: string}) {
  console.log(chalk.bold(`Building Orionjs App ${chalk.green(chalk.bold('V4'))}...`))

  if (!options.output) {
    options.output = './build'
  }

  await cleanDirectory(options.output)

  if (hasRustLibraries()) {
    // The bundle loads native.node from its own directory.
    await buildRust({release: true, check: true, addonPath: join(options.output, 'native.node')})
  }

  await checkTs()
  await build(options)

  console.log(chalk.bold('Build completed'))
}
