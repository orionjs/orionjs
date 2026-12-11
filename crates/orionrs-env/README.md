# orionrs-env

Read the YAML files created by `@orion-js/env` from a Rust service. The reader supports both legacy and X-Wing encrypted values. Supply the file path through `ORION_ENV_FILE_PATH` and inject `ORION_ENV_SECRET_KEY` separately for encrypted entries.

```rust
fn port() -> Result<String, Box<dyn std::error::Error>> {
    let env = orionrs_env::Env::load()?;
    Ok(env.get("http_port", "PORT").unwrap_or_else(|| "3000".to_owned()))
}
```

A nonempty file value wins. Without a file the example reads `PORT`, falling back to `3000` when the variable is missing or empty.

[Configuration and troubleshooting](https://orionrs.dev/data/env) · [Create or rotate a key](https://orionrs.dev/v4/overview/other-modules/env)
