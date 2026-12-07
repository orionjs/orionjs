---
"@orion-js/echoes": patch
---

`request()` no longer calls an error the service answered a network error: it throws `Echoes request error calling <service>/<method>: <message>`. Calls that get no answer (connection errors, non-200 statuses) still throw `Echoes request network error calling ...`.
