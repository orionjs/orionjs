# @orion-js/env

Share YAML configuration between services. Version 2.0 files encrypt private values with X-Wing (ML-KEM-768 and X25519) and AES-256-GCM. The reader also supports legacy version 1.0 files.

Install `bun add @orion-js/env`. The package reads the configured file when the module loads. Set its path before starting the application.

## Initialize a local file

Choose a new path. The init command writes a new key pair and file. Run it in a private terminal and store the printed secret separately.

```bash
bunx orion-env init --path catalog.yml
```

Inject the generated secret as `ORION_ENV_SECRET_KEY` before loading the file. The reader requires a key even when all entries are public. Edit only the `cleanKeys` section of the generated YAML, keeping its version and public key.

```yaml
cleanKeys:
  http_port: 3010
```

```typescript
import {env, internalGetEnv} from '@orion-js/env'

console.log(env.http_port)
console.log(internalGetEnv('http_port', 'PORT'))
```

Save the snippet as `config.ts`. Run `ORION_ENV_FILE_PATH=catalog.yml PORT=3200 bun config.ts`. Both reads should print 3010. `env` exposes file variables. `internalGetEnv` also tries the supplied process name when the file value is empty or missing.

## Add an encrypted value

```bash
bunx orion-env add --path catalog.yml
```

The public key lets collaborators add encrypted entries. `cleanKeys` are readable by anyone with the file. Keep secrets in `encryptedKeys` or the platform's secret store. `orion-env read` can output decrypted values, so avoid it in CI logs.

## Read a platform secret

```yaml
readFromSecret:
  CATALOG_CONFIG:
    - mongo_url
    - jwt_secret
```

The deployment provides `CATALOG_CONFIG` as a JSON object in the process environment. Only the listed values are imported as variables. The object can also carry `ORION_ENV_SECRET_KEY`. Check startup warnings for malformed JSON or absent names.

## Work with other libraries

`loadEnv({envFilePath, secretKey, override: false})` copies file entries into `process.env` for libraries that read it. The default options read `ORION_ENV_FILE_PATH`, `ORION_ENV_SECRET_KEY` and `ORION_ENV_OVERRIDE`. Any nonempty override variable enables replacement. Pass `override: false` to preserve existing keys. Use `writeDtsFileFromConfigFile(path, 'app/env.d.ts')` to generate declarations for file keys. A declaration cannot guarantee that a secret was supplied at runtime.

## Rotate or migrate a key

Keep the current file and matching key available for rollback. Run `bunx orion-env migrate --path catalog.yml` in a private terminal. The command prompts for the existing secret, rewrites the file and prints a new secret. It upgrades a legacy file to post-quantum encryption or rotates an existing key pair. Update the deployment's file and key together. Restart and verify a harmless setting before retiring the old pair. [Orionrs](https://orionrs.dev/data/env) can read both formats.
