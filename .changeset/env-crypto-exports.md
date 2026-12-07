---
'@orion-js/env': patch
---

Export the env file encryption from `@orion-js/env/crypto` (`generateKeys`, `getEncryptKey`, `encrypt`, `decrypt` and `isPostQuantum`) so apps can keep other files in the env format, under their own keypair, with post-quantum encryption. It is a subpath because the `app/env.d.ts` that `orion dev` generates declares the root module with only `env`. Already published for v4 in 4.6.2.
