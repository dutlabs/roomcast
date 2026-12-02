# roomcast

[![CI](https://github.com/dutlabs/roomcast/actions/workflows/ci.yml/badge.svg)](https://github.com/dutlabs/roomcast/actions/workflows/ci.yml)
[![License: MIT](https://img.shields.io/badge/license-MIT-blue.svg)](LICENSE)

**Frappe realtime, without Node.** A single Rust binary that takes the place of
`bench socketio`: same port, same config files, same Socket.IO protocol.

To use it, change one line in the `Procfile` of your Frappe bench:

```diff
- socketio: bench socketio
+ socketio: roomcast
```

> [!WARNING]
> **roomcast does not check permissions yet.** It asks Frappe who each client is,
> but then allows every subscription, so anyone Frappe accepts, Guests included,
> can receive the events of any document. Use it for development and testing only,
> never in production. It listens on all interfaces by default; on a network you
> do not trust, add `--listen 127.0.0.1:9000`.

## How it works

<p align="center">
  <picture>
    <source media="(prefers-color-scheme: dark)" srcset="docs/how-it-works-dark.svg">
    <img src="docs/how-it-works.svg" width="640" alt="Frappe publishes to Redis, roomcast delivers to the browser">
  </picture>
</p>

Frappe keeps publishing to Redis as it always did, and the Desk keeps using the
same client. Only the process in the middle changes.

## Install

On Linux and macOS, x86_64 and arm64:

```sh
curl -LsSf https://raw.githubusercontent.com/dutlabs/roomcast/main/install.sh | sh
```

It installs the newest release into `~/.local/bin`. Run the same command again to
update. On Linux it picks the glibc build when the system has glibc 2.35 or newer,
and the static musl build otherwise.

To pick a version or another directory:

```sh
curl -LsSf https://raw.githubusercontent.com/dutlabs/roomcast/main/install.sh |
    ROOMCAST_VERSION=v0.1.1 ROOMCAST_INSTALL_DIR=/usr/local/bin sh
```

You can [read the script](install.sh) before running it, or download an archive
from the [releases page](https://github.com/dutlabs/roomcast/releases).

If you download the archive with a browser on macOS, Gatekeeper may block the
binary. Clear the flag with `xattr -d com.apple.quarantine roomcast`.

To build from source (Rust 1.94 or newer):

```sh
cargo install --git https://github.com/dutlabs/roomcast --locked
```

## Use it in your bench

**1. Check what roomcast reads.** From the bench root:

```sh
roomcast --print-config
```

It prints the resolved config and exits. `redis` should match `redis_queue` in
`sites/common_site_config.json`.

**2. Edit the bench's `Procfile`.** It is at the root of your Frappe bench, not in
this repository. Replace the `socketio` line with:

```
socketio: roomcast
```

No options are needed: the port comes from your bench's config.

**3. Start the bench** as usual:

```sh
bench start
```

The `socketio` process should log something like this:

```
INFO roomcast 0.1.1
WARN permissions are not checked: any user may subscribe to any document
INFO listening on 0.0.0.0:9000
INFO subscribed to Redis events
```

**4. See it working.** Log in to the Desk as Administrator, then run this in
another terminal, with your site name:

```sh
bench --site mysite.localhost execute frappe.publish_realtime \
    --kwargs "{'event': 'msgprint', 'message': 'Hello from roomcast', 'user': 'Administrator'}"
```

A dialog with the message should open in the browser.

### Going back

Restore the original line and restart the bench:

```
socketio: bench socketio
```

Running `bench setup procfile` also rewrites the `Procfile`, which undoes the
change.

## Options

| Option            | Default                  | Description                                  |
| ----------------- | ------------------------ | -------------------------------------------- |
| `-l`, `--listen`  | `0.0.0.0:9000`           | `host:port` or `unix:/path`                  |
| `-r`, `--redis`   | `redis://127.0.0.1:11311`| Redis URL (`redis://` or `unix://`)          |
| `-s`, `--site`    |                          | The default site                             |
| `-c`, `--config`  |                          | Read this file instead of the bench's files  |
| `--log-level`     | `info`                   | `error`, `warn`, `info`, `debug` or `trace`  |
| `--print-config`  |                          | Print the resolved config and exit           |

### Configuration

You usually need no options: roomcast reads the bench's own config. Each source
overrides the one above it:

1. built-in defaults;
2. `config.json`;
3. `sites/common_site_config.json`;
4. environment: `FRAPPE_SITE`, `FRAPPE_REDIS_QUEUE`, `FRAPPE_SOCKETIO_PORT`,
   `FRAPPE_SOCKETIO_UDS`;
5. command-line options.

The keys read from the files are `socketio_port`, `socketio_uds`, `redis_queue`,
`default_site`, `webserver_host`, `webserver_port` and `developer_mode`. The
bench root is the current directory, or `FRAPPE_BENCH_ROOT`.

## Status

roomcast is an early preview.

| Feature                                           | Status                       |
| ------------------------------------------------- | ---------------------------- |
| Socket.IO over TCP or Unix socket                 | ✅ Works                     |
| Events from Redis (`publish_realtime`)            | ✅ Works                     |
| Document, doctype and task subscriptions          | ✅ Works                     |
| "Who is viewing this document"                    | ✅ Works                     |
| Open in editor (developer mode)                   | ✅ Works                     |
| Authentication                                    | ✅ Works                     |
| Permission checks                                 | ❌ Not yet, all are allowed  |
| HTTPS to the Frappe web server (no TLS)           | ❌ Not yet                   |
| Frappe Flow events                                | ❌ Not yet                   |
| Custom `realtime/handlers.js` from other apps     | 🚫 Out of scope              |
| Windows                                           | 🚫 Not supported             |

roomcast does not run JavaScript. If one of your apps ships its own
`realtime/handlers.js`, keep using `bench socketio`.

## Troubleshooting

- **The browser cannot connect:** run with `--log-level debug` to see why it was
  rejected. roomcast calls the Frappe web server at `http://127.0.0.1:8000`
  unless `webserver_host` or `webserver_port` say otherwise, and it needs the
  Redis of `redis_queue`.
- **`roomcast: command not found` in `bench start`:** add `~/.local/bin` to your
  `PATH`, or use the full path in the `Procfile`.
- **The port is already in use:** another realtime server is still running. Stop
  it, or choose another port.
- **Connected, but no events arrive:** compare the `redis` value from
  `roomcast --print-config` with `redis_queue`, and run with
  `--log-level debug` to see each event as it arrives.

Found a bug or a difference from `bench socketio`?
[Open an issue](https://github.com/dutlabs/roomcast/issues).

## Contributing

See [CONTRIBUTING.md](CONTRIBUTING.md) to build and test, and
[ARCHITECTURE.md](ARCHITECTURE.md) to understand the code.

## License

[MIT](LICENSE)
