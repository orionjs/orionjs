import {appendFileSync, existsSync, readFileSync} from 'node:fs'
import {join} from 'node:path'
import chalk from 'chalk'
import writeFile from '../helpers/writeFile'
import {buildRust} from './buildRust'
import {rustDirectory} from './workspace'

function renderCargoToml(name: string): string {
  return `[package]
name = "${name}"
version = "0.1.0"
edition = "2021"
publish = false

[dependencies]
orion-native.workspace = true
`
}

const libRs = `use orion_native::prelude::*;

#[model]
pub struct Item {
  pub _id: String,
  pub price: f64,
  pub created_at: DateTime,
}

/// In TypeScript: \`total(items: Item[]): Promise<number>\`. Runs off the JS thread.
#[export]
pub fn total(items: Vec<Item>) -> Result<f64> {
  if items.is_empty() {
    return Err(NativeError::user("emptyItems", "There are no items to sum"));
  }
  Ok(items.iter().map(|item| item.price).sum())
}
`

function ignoreTargetDirectory() {
  const line = 'rust/target'
  const content = existsSync('.gitignore') ? readFileSync('.gitignore', 'utf8') : ''
  if (content.split('\n').includes(line)) return
  appendFileSync('.gitignore', `${content.endsWith('\n') || !content ? '' : '\n'}${line}\n`)
}

/** `orion rust new <name>`: scaffolds ./rust/<name> and builds it. */
export default async function newLibrary(name: string) {
  if (!/^[a-z][a-z0-9-]*$/.test(name)) {
    throw new Error('Use a kebab-case name for the library, like file-analyzer')
  }
  const directory = join(rustDirectory, name)
  if (existsSync(directory)) throw new Error(`${directory} already exists`)
  await writeFile(join(directory, 'Cargo.toml'), renderCargoToml(name))
  await writeFile(join(directory, 'src', 'lib.rs'), libRs)
  ignoreTargetDirectory()
  console.log(chalk.bold(`=> Created ${directory}. Building it...`))
  await buildRust()
  console.log(chalk.bold(`=> Done. Inject it with @Inject(() => ...) from app/rust/${name}.ts`))
}
