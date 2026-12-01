# Contributing to roomcast

## Requirements

- Rust 1.94 or newer.
- Linux or macOS.

The tests need neither Redis nor a Frappe bench.

## Build and run

```sh
cargo build
cargo run -- --help
cargo run -- --listen 127.0.0.1:9000 --redis redis://127.0.0.1:11000
```

## Before sending a change

CI runs these on every pull request:

```sh
cargo fmt --check
cargo clippy --workspace --all-targets --locked -- -D warnings
cargo test --workspace --locked
```

## Guidelines

- Discuss design changes in an issue before writing them.
- Keep changes small and do not add features nobody asked for.
- Write code, comments and docs in English.
- Prefer readability over idiom; `return` at the end of a function is welcome.
- Prefer `if` over `match` when it reads better.
- Comment to explain why, not to repeat the line below.
- `handlers.rs` and `rooms.rs` follow the order of Frappe's
  `frappe/realtime/handlers.py`.
- Add a test for behavior that is easy to break.

## Tests

- Unit tests live inside their modules.
- `tests/cli.rs` and `tests/config.rs` run the real binary. They clear the
  environment, use temporary directories and rely on `--print-config`, so no port
  is bound.
- `tests/server.rs` starts the binary and checks the handshake over TCP and Unix
  sockets, CORS, and shutdown.
- `tests/namespaces.rs` checks dynamic namespace and room delivery in-process.

## Releases

Pushing a `v*` tag creates a GitHub pre-release with binaries for Linux and
macOS, on x86_64 and arm64. `install.sh` picks up the newest one by itself.
