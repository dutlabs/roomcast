# roomcast

A drop-in Rust replacement for Frappe's Node.js realtime server.

`roomcast` speaks Socket.IO to the browser, consumes events from Redis, and
reads the same `config.json` and `sites/common_site_config.json` as Frappe.
The goal is to run `apps/frappe/socketio.js` without Node.

roomcast targets Unix (Linux and macOS); Windows is not supported.

## Status

Early. The command line, the Frappe config layer and the first server slice
(Socket.IO over TCP or a Unix socket, with graceful shutdown and logging) exist.
Redis and Frappe authentication come next.

## Usage

```sh
cargo run -- --help
cargo run -- --config /path/to/common_site_config.json
cargo run -- --listen 0.0.0.0:9000 --redis redis://127.0.0.1:11311 --site a.localhost
cargo run -- --print-config
```

`--listen` accepts `host:port` or `unix:/path`.

Logs go to stderr. `--log-level` accepts `error`, `warn`, `info` (the default),
`debug`, `trace` or `1`–`5`; names are case-insensitive.

The config is resolved in this order:

1. defaults (`0.0.0.0:9000`, `redis://127.0.0.1:11311`);
2. `config.json` at the bench root;
3. `sites/common_site_config.json`;
4. `FRAPPE_SITE`, `FRAPPE_REDIS_QUEUE`, `FRAPPE_SOCKETIO_PORT` and
   `FRAPPE_SOCKETIO_UDS`;
5. command-line flags.

The bench root is `FRAPPE_BENCH_ROOT` or the current directory. `--config`
selects one file instead of steps 2 and 3. `--print-config` resolves the config,
prints it as JSON and exits without listening.

The server stops on `SIGINT` or `SIGTERM`.

## Build

```sh
cargo fmt --check
cargo clippy --all-targets
cargo test --workspace
```

## Layout

```
src/config.rs           Config
src/frappe.rs           Frappe config layer (JSON + FRAPPE_* env)
src/server.rs           serve: Socket.IO, signals, shutdown
src/server/redis.rs     Redis client: commands and pub/sub
```

## License

[MIT](LICENSE)
