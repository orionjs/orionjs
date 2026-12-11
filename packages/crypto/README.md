# @orion-js/crypto

Install `bun add @orion-js/crypto`. Choose the operation based on what the reader of the data must be able to do. For application configuration, use [orion-env](https://orionrs.dev/v4/overview/other-modules/env) and its key rotation command.

## Check a user password

```typescript
import {hashWithSalt} from '@orion-js/crypto'

export function register(password: string) {
  return hashWithSalt.hash(password)
}

export function matches(password: string, stored: string) {
  return hashWithSalt.compare(password, stored)
}
```

Store the encoded bcrypt result. Compare against it when authenticating. Each fresh hash uses a salt, so comparing two generated hashes is unreliable. These helpers run synchronously and default to ten rounds. Account for CPU time under load.

## Verify a message

```typescript
import {sign} from '@orion-js/crypto'

export function verifyMessage(payload: string, signature: string, key: string) {
  return sign.verify(payload, signature, key)
}
```

The sender uses `sign.sign(payload, key)` for an HMAC-SHA256 signature. Both parties must use exactly the same string. Reformatting JSON can change the signature. A valid signature alone cannot tell you whether the message is fresh.

## Read an existing format

| API | Purpose |
| --- | --- |
| `hash.hash(text)` and `hash.compare(text, digest)` | Deterministic SHA-256 digest encoded as Base64 for content comparison |
| `symmetric.encrypt(text, key)` and `symmetric.decrypt(ciphertext, key)` | Shared-key AES-256-CTR. `symmetric.generatePassword()` creates a key. CTR alone provides no integrity check. |
| `asymmetric.generateKeys()` | Generates separate `encryptKey` and `decryptKey` values |
| `asymmetric.encrypt(encryptKey, message)` and `asymmetric.decrypt(decryptKey, ciphertext)` | Public-key encryption and private-key decryption |

Keep keys out of source files and logs. Test a round trip and the failure cases before changing the format of stored data.
