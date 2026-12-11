# Call backend-base from a tRPC client

This example imports the `AppRouter` type from [the backend](../app/index.ts). The runtime client uses an HTTP batch link with the same SuperJSON transformer as the server.

## Check the client locally

From this directory, install the client dependencies and run the configuration check.

```bash
bun install --ignore-scripts
TRPC_DRY_RUN=1 bun run dev
```

Expect `tRPC client configured with SuperJSON`. The dry run makes no requests. With the backend dependencies installed, run `bun run check` to type-check calls against the router.

## Create and list examples

Start backend-base with a development database. The next command creates a record, then queries the list and prints its length.

```bash
bun run dev
```

The default endpoint is `http://localhost:3010/trpc`. To change it, set `TRPC_URL` to the full URL, including the router path. If calls reach the server but values decode incorrectly, compare the transformer in [client.ts](client.ts) with the server configuration.

[Orionjs tRPC guide](https://orionrs.dev/v4/overview/controllers/trpc/intro)
