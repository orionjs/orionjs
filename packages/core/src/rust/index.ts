import {buildRust} from './buildRust'

export {buildRust} from './buildRust'
export {default as newLibrary} from './newLibrary'
export {startRust, watchRust} from './watchRust'
export {hasRustLibraries} from './workspace'

/** `orion rust build [--release] [--check]` */
export async function rustBuild(options: {release?: boolean; check?: boolean}) {
  await buildRust({release: options.release, check: options.check})
}
