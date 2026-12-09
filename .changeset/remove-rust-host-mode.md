---
'@orion-js/helpers': patch
'@orion-js/http': patch
'@orion-js/echoes': patch
'@orion-js/dogs': patch
---

Remove the worker mode of the Orion v5 Rust host (`ORION_HOST=rust`): orionrs no longer runs an Orionjs app as its worker. Removes `isRustHost`, `registerHostService` and `getHostRegistry` from helpers, the host socket and `/__orion/host` endpoint from http (`getHostSocketPath`), and the `jobs` and `echoes` host services. Apps always listen on their port, poll their jobs and consume their Pulse events, like in v4.
