import {defineConfig} from 'tsup'

export default defineConfig({
  entry: ['src/cli/index.ts'],
  format: ['esm', 'cjs'],
  dts: false,
  splitting: false,
  sourcemap: true,
  clean: true,
  // @noble/post-quantum is ESM-only, bundle it so the CJS build works on every Node version
  noExternal: [/^@noble\//],
  target: 'node16',
  outDir: 'dist-cli',
  outExtension({format}) {
    return {
      js: format === 'esm' ? '.js' : '.cjs',
    }
  },
})
