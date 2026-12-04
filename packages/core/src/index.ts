#!/usr/bin/env node
import chalk from 'chalk'
import {Command} from 'commander'
import create from './create'
import dev from './dev'
import prod from './prod'
import './handleErrors'
import version from './version'
import 'dotenv/config'
import build from './build'
import check from './check'
import info from './info'
import repl from './repl'
import {newLibrary, rustBuild} from './rust'

const program = new Command()

const run =
  action =>
  async (...args) => {
    try {
      await action(...args)
    } catch (e) {
      console.error(chalk.red(`Error: ${e.message}`))
    }
  }

program
  .command('dev')
  .description('Run the Orionjs app in development mode')
  .option('--node', 'Use Node.js runtime instead of Bun')
  .option('--repl', 'Enable REPL endpoint for orion repl')
  .option('--no-typecheck', 'Disable continuous TypeScript diagnostics')
  .allowUnknownOption()
  .action(run(dev))

program.command('check').description('Runs a typescript check').action(run(check))

program
  .command('build')
  .description('Build the Orionjs app for production')
  .option('--output [path]', 'Path of the output file')
  .action(run(build))

program
  .command('prod')
  .allowUnknownOption()
  .option('--node', 'Use Node.js runtime instead of Bun')
  .option(
    '--path [path]',
    'Path of the compiled Orionjs app. If not provided, the app will be compiled and then run',
  )
  .description('Run the Orionjs app in production mode')
  .action(run(prod))

program
  .command('create')
  .description('Creates a new Orionjs project')
  .option('--name [name]', 'Name of the project')
  .option('--kit [kit]', 'Which starter kit to use')
  .action(run(create))

program.command('info').description('Print runtime and version info').action(run(info))

program
  .command('repl')
  .description('Evaluate an expression against a running Orionjs dev server')
  .requiredOption('-e, --expression <expression>', 'Expression to evaluate')
  .option('--port <port>', 'Port of the dev server (default: auto-detect from .orion/port)')
  .action(run(repl))

const rust = program.command('rust').description('Rust libraries in ./rust, called from the app')

rust
  .command('build')
  .description('Compile ./rust into one addon and update app/rust')
  .option('--release', 'Build with optimizations')
  .option('--check', 'Fail if app/rust is out of date instead of updating it')
  .action(run(rustBuild))

rust
  .command('new <name>')
  .description('Create a Rust library in ./rust/<name> with an example export')
  .action(run(newLibrary))

program.version(version, '-v --version')

program.parse(process.argv)

if (!process.argv.slice(2).length) {
  program.outputHelp()
}
