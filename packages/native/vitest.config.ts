import {fileURLToPath} from 'node:url'
import {defineConfig} from 'vitest/config'

export default defineConfig({
  resolve: {
    alias: {'@orion-js/native': fileURLToPath(new URL('./src/index.ts', import.meta.url))},
  },
  test: {
    globalSetup: ['./test/globalSetup.ts'],
    testTimeout: 30_000,
    env: {
      ORION_NATIVE_ADDON_PATH: fileURLToPath(
        new URL('./test/fixture/fixture.node', import.meta.url),
      ),
    },
  },
})
