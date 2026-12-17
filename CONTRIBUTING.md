# Contributing to Scopeboard

Use [Discussions](https://github.com/vt-global-de/scopeboard/discussions) for setup and usage questions. Use [Issues](https://github.com/vt-global-de/scopeboard/issues) for reproducible bugs and feature requests. See [SECURITY.md](SECURITY.md) for private vulnerability reporting.

## Development

Use the Rust version in the [Dockerfile](Dockerfile), the `wasm32-unknown-unknown` target, `cargo-leptos 0.3.13` and a local PostgreSQL database. The [README](README.md) explains how to start the application. Use a disposable planning repository when testing Git writes.

```sh
cargo fmt --all --check
cargo clippy --workspace --all-targets --locked -- -D warnings
cargo test --workspace --locked
cargo check -p scopeboard-frontend --target wasm32-unknown-unknown --locked
```

Set `SCOPEBOARD_TEST_DATABASE_URL` to a disposable database for the PostgreSQL and Git integration tests. Without it, those tests are skipped.

Describe the behaviour you changed and how you tested it in your pull request. Update the changelog and the English and German documentation when users need to change a command, configuration value, API call or planning file.
