---
"@orion-js/env": patch
"@orion-js/crypto": patch
---

Add post-quantum encryption to env files (X-Wing: ML-KEM-768 + X25519 with AES-256-GCM). New files are post-quantum by default, legacy files keep working, and `orion-env migrate` upgrades a legacy file (or rotates the keypair of a post-quantum one). Replace `tweetnacl-es6` with `tweetnacl` in env and crypto so the CJS builds can be required on Node.js 22, 24 and 26.
