# Editing the Orion documentation

Mintlify builds [orionrs.dev](https://orionrs.dev) from this directory. Run the commands below from `docs/` with Node.js and npm installed.

```bash
npx mintlify dev
```

Open the URL printed by the CLI. Use the version selector to check both the default Rust site and the TypeScript site.

## Choose the page location

| Content | Directory | Example URL |
| --- | --- | --- |
| Orionrs v5 | `overview/`, `http/`, `graphql/`, `data/`, `async/` or `guides/` | `/overview/quickstart` |
| Orionjs v4 | `v4/` | `/v4/overview/quickstart` |
| Dated articles shared by both versions | `blog/` | `/blog/repl-command` |

Give each MDX file a title and a description. Register its path without the extension in the appropriate version and tab in [docs.json](docs.json). Use links rooted at `/` and include `/v4/` for TypeScript pages.

When moving a page, update internal links and add a redirect from the old URL to the new one. Keep redirects out of the way of active routes. For an article describing a retired feature, add a dated note or link to the current guide and preserve the historical example.

## Check a change

1. Follow the example in a clean project with the dependencies shown on the page. Check a successful response and a failure a reader might encounter.
2. Run the site checks from this directory.

```bash
npx mintlify validate
npx mintlify broken-links
```

3. Open a pull request against `master`. After it merges, check the changed page and any redirected URL on [orionrs.dev](https://orionrs.dev). The Mintlify GitHub integration handles deployment separately from crate and npm releases.
