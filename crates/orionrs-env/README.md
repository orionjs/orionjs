# orionrs-env

Reads the encrypted env files of `@orion-js/env` (`orion-env`) from Rust: the same file, keys and encryption.

```rust
let env = orionrs_env::Env::load()?;
let mongo_url = env.get("mongo_url", "MONGO_URL");
```

See the [Orion v5 guide](https://www.orionjs.com/guides/v5).
