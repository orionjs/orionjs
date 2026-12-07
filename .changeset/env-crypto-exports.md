---
'@orion-js/env': patch
---

Export the env file encryption (`generateKeys`, `getEncryptKey`, `encrypt`, `decrypt` and `isPostQuantum`) so apps can keep other files in the env format, under their own keypair, with post-quantum encryption. Already published in 4.6.1.
