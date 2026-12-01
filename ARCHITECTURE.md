# Architecture

roomcast sits between Redis and the browser. Frappe publishes events to Redis;
roomcast delivers them to Socket.IO namespaces and rooms.

## Layout

```
src/main.rs                 command line, logging and the Tokio runtime
src/config.rs               Config: what the server needs to run
src/config/frappe.rs        Frappe's config files and FRAPPE_* variables
src/server.rs               serve: Socket.IO, signals, shutdown
src/server/auth.rs          identity and middleware (provisional)
src/server/auth/request.rs  site and origin read from the request
src/server/bridge.rs        Redis events delivered to the sockets
src/server/handlers.rs      client events and open document tracking
src/server/flow_handlers.rs Flow events (stubs)
src/server/redis.rs         Redis commands and pub/sub
src/server/rooms.rs         room names shared with Frappe
```

## Startup

1. `FrappeConfig` reads the JSON files and the environment.
2. `Config::from_frappe` maps it to roomcast's own `Config`.
3. `Config::from_args` applies the command-line options.
4. `main` installs logging, builds the runtime and calls `server::serve`.

`serve` receives a ready `Config`. It does not read arguments, environment or
files, and it does not set up logging. Logs go to stderr; stdout is left for
`--print-config`.

## Namespaces and rooms

Each site is a namespace, `/<site>`, created when its first client connects. The
default namespace `/` is rejected.

| Room                         | Who is in it                        |
| ---------------------------- | ----------------------------------- |
| `user:<name>`                | the sockets of one user             |
| `website`                    | every client of the site            |
| `all`                        | System Users                        |
| `doctype:<doctype>`          | subscribers of a doctype            |
| `doc:<doctype>/<docname>`    | subscribers of a document           |
| `open_doc:<doctype>/<docname>` | clients viewing a document        |
| `task_progress:<task_id>`    | followers of a task                 |

## Events

Frappe publishes JSON on the Redis `events` channel:

```json
{ "namespace": "a.localhost", "room": "all", "event": "msgprint", "message": {} }
```

With a room, the event goes to that room of that site. Without one, it goes to
every site. Malformed messages are skipped, and a lost subscription is retried
after one second.

socketioxide cannot create a dynamic namespace from the server side, so an event
for a site with no connections is dropped; nobody would receive it anyway.

## Authentication

Not implemented. `authenticate` takes the identity from the unverified `user_id`
and `system_user` cookies, `has_permission` always returns true, and CORS accepts
any origin. All three must change before production use.

## Listening and shutdown

`axum` serves the Socket.IO layer, and `axum-unified-listener` covers TCP and
Unix sockets. Startup fails if the Unix socket path already exists, including a
file left behind by a crash.

On `SIGINT` or `SIGTERM`, roomcast stops the Redis bridge, closes the Socket.IO
sessions, waits for the remaining HTTP connections and removes the Unix socket.
There is no time limit for that wait.

## Scope

Only Frappe's core realtime behavior is ported. roomcast does not run JavaScript,
so `realtime/handlers.js` files from other apps are not executed.
