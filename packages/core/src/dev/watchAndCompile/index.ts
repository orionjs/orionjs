import {startRust, watchRust} from '../../rust'
import {Runner, RunnerOptions} from '../runner'
import cleanDirectory from './cleanDirectory'
import {watchAndBundle} from './watchAndBundle'
import {watchAndTypecheck} from './watchAndTypecheck'
import {watchEnvFile} from './writeEnvFile'

export default async function watchAndCompile(runner: Runner, options: RunnerOptions) {
  await cleanDirectory()
  const hasRust = await startRust()
  const requestTypecheck = options.typecheck ? watchAndTypecheck(runner) : undefined
  const bundler = await watchAndBundle(runner, options, requestTypecheck)
  if (hasRust) {
    watchRust(async ({bindingsChanged}) => {
      // A changed bundle already restarts the app (Node runner or bun --watch),
      // so restart here only when the Rust body changed but the bindings didn't.
      if (bindingsChanged) return bundler.rebuild()
      runner.restart()
    })
  }
  requestTypecheck?.()
  watchEnvFile(runner)
}
