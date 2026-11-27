# roomcast

A drop-in Rust replacement for Frappe's Node.js realtime server.

`roomcast` speaks Socket.IO to the browser, consumes events from Redis, and
reads the same `config.json` and `sites/common_site_config.json` as Frappe.
The goal is to run `apps/frappe/socketio.js` without Node.

## Status

Early. The command line, the Frappe config layer and a `serve` stub exist;
the Socket.IO server is next.

## Usage

```sh
cargo run -- --help
cargo run -- --config /path/to/common_site_config.json
cargo run -- --listen 0.0.0.0:9000 --redis redis://127.0.0.1:11311 --site a.localhost
```

`--listen` accepts `host:port` or `unix:/path`.

The config is resolved in this order:

1. defaults (`0.0.0.0:9000`, `redis://127.0.0.1:11311`);
2. `config.json` at the bench root;
3. `sites/common_site_config.json`;
4. `FRAPPE_SITE`, `FRAPPE_REDIS_QUEUE`, `FRAPPE_SOCKETIO_PORT` and
   `FRAPPE_SOCKETIO_UDS`;
5. command-line flags.

The bench root is `FRAPPE_BENCH_ROOT` or the current directory. `--config`
selects one file instead of steps 2 and 3.

## Build

```sh
cargo fmt --check
cargo clippy --all-targets
cargo test --workspace
```

## Layout

```
src/config.rs      Config and Listen
src/frappe.rs      Frappe config layer (JSON + FRAPPE_* env)
src/server.rs      serve stub
```

## License

[MIT](LICENSE)
