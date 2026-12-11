# @orion-js/telemetry

Start OpenTelemetry for a Node.js service and expose metrics for Prometheus. Install with `bun add @orion-js/telemetry`. Initialize telemetry once, before importing the application modules you want to instrument.

```js
// telemetry.cjs
const {setupTelemetry} = require('@orion-js/telemetry')

setupTelemetry({metrics: {port: 9464}})
```

Preload the file when launching the compiled service. Replace `server.js` with your entry point.

```bash
node --require ./telemetry.cjs server.js
```

In another terminal, run `curl -fsS http://localhost:9464/metrics`. Configure Prometheus to scrape that path over the monitoring network. Restrict access to the metrics port.

## Configuration

- `setupTelemetry({})` starts the Node SDK with automatic instrumentation, host metrics and the Prometheus exporter on port 9464. GraphQL instrumentation skips individual resolver spans.
- `metrics.disable: true` skips the built-in Prometheus exporter and host metrics. The Node SDK still starts.
- `nodeSDKConfig` accepts Node SDK options. They override the supplied defaults, including the instrumentation list or metric reader if you provide replacements.
