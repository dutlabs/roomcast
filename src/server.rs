//! The roomcast server.
//!
//! It serves Socket.IO over TCP or a Unix socket and stops on a signal.

mod auth;
mod redis;
mod rooms;

use std::sync::Arc;

use axum::Router;
use axum_unified_listener::Listener;
use socketioxide::SocketIo;
use socketioxide::extract::{Data, Extension, SocketRef, State};
use socketioxide::handler::ConnectHandler;
use socketioxide::socket::DisconnectReason;
use tokio::signal::unix::{SignalKind, signal};
use tracing::{debug, info};

use self::auth::{Identity, authenticate};
use self::redis::Redis;
use self::rooms::{doc_room, doctype_room, task_room};
use crate::Result;
use crate::config::Config;

/// Shared state for authentication and client handlers.
#[derive(Clone)]
pub(in crate::server) struct ServerState {
    #[expect(
        dead_code,
        reason = "auth and handlers read this state in the next slices"
    )]
    pub(in crate::server) config: Arc<Config>,
    #[expect(
        dead_code,
        reason = "auth and handlers read this state in the next slices"
    )]
    pub(in crate::server) redis: Redis,
}

/// Serves Socket.IO until a signal asks the server to stop.
pub(crate) async fn serve(config: Config) -> Result {
    let config = Arc::new(config);

    // Assemble the app before serving: auth and events share Redis through the
    // Socket.IO state, and the Socket.IO layer is mounted in the axum router.
    let redis = Redis::new(&config.redis)?;
    let state = ServerState {
        config: Arc::clone(&config),
        redis,
    };

    let (layer, io) = SocketIo::builder()
        .with_state(state)
        .build_layer();

    let router = Router::new().layer(layer);

    // Only site namespaces are served: `/` is not a Frappe site, so a client
    // connecting to it gets "Invalid namespace". The temporary authenticate
    // middleware fills the Guest identity; real auth replaces it.
    io.dyn_ns("/{*site}", on_connect.with(authenticate))?;

    // Install the handlers before reporting readiness: a signal sent just after
    // the startup line must be handled, not kill the process by default.
    let mut interrupt = signal(SignalKind::interrupt())?;
    let mut terminate = signal(SignalKind::terminate())?;

    let shutdown = async move {
        let received = tokio::select! {
            _ = interrupt.recv() => "SIGINT",
            _ = terminate.recv() => "SIGTERM",
        };

        info!("received {received}, shutting down");
        io.close().await;
    };

    // Bind before the readiness line so it reports the effective address.
    let listener = Listener::bind(&config.listen).await?;
    info!("listening on {}", listener.address()?);

    // Serve until a signal closes the Socket.IO layer and axum drains.
    axum::serve(listener, router)
        .with_graceful_shutdown(shutdown)
        .await?;

    info!("server stopped");

    return Ok(());
}

/// Handles a client that connected to a dynamic site namespace.
async fn on_connect(socket: SocketRef, Extension(identity): Extension<Identity>) {
    info!("Socket.IO connected: {}", socket.ns());

    // Private namespace room used by publish_realtime(user=...).
    socket.join(format!("user:{}", identity.user_name));

    // Namespace room shared by every client of this site.
    socket.join("website");

    // Site-wide namespace room, for System Users only.
    if identity.user_type == "System User" {
        socket.join("all");
    }

    // Client events from Frappe's on_connection and frappe_handlers.
    socket.on("open_in_editor", on_open_in_editor);
    socket.on("ping", on_ping);

    socket.on("doc_subscribe", on_doc_subscribe);
    socket.on("doc_unsubscribe", on_doc_unsubscribe);
    socket.on("doc_open", on_doc_open);
    socket.on("doc_close", on_doc_close);

    socket.on("doctype_subscribe", on_doctype_subscribe);
    socket.on("doctype_unsubscribe", on_doctype_unsubscribe);

    socket.on("task_subscribe", on_task_subscribe);
    socket.on("task_unsubscribe", on_task_unsubscribe);
    socket.on("progress_subscribe", on_progress_subscribe);

    // Flow handlers: a separate Redis-backed subsystem, not implemented yet.
    // socket.on("flow:subscribe", on_flow_subscribe);
    // socket.on("flow:unsubscribe", on_flow_unsubscribe);

    socket.on_disconnect(on_disconnect);
}

async fn on_open_in_editor(Data(data): Data<serde_json::Value>) {
    debug!("TODO open_in_editor: {data:?}");
}

/// Answers a client `ping` with `pong`.
async fn on_ping(socket: SocketRef) {
    debug!("ping from {}", socket.id);
    socket.emit("pong", &()).ok();
}

async fn on_doc_subscribe(
    socket: SocketRef,
    Data((doctype, docname)): Data<(String, String)>,
    Extension(identity): Extension<Identity>,
    State(state): State<ServerState>,
) {
    let room = doc_room(&doctype, &docname);

    // Already joined: skip the permission check and the duplicate join.
    if socket
        .rooms()
        .iter()
        .any(|joined| joined.as_ref() == room)
    {
        debug!("doc_subscribe: already joined {room}");
        return;
    }

    // Frappe's socket.has_permission(doctype, docname).
    if !auth::has_permission(&state, &identity, &doctype, Some(docname.as_str())).await {
        debug!("doc_subscribe denied: {doctype}/{docname}");
        return;
    }

    debug!("doc_subscribe: joining {room}");
    socket.join(room);
}

async fn on_doc_unsubscribe(socket: SocketRef, Data((doctype, docname)): Data<(String, String)>) {
    let room = doc_room(&doctype, &docname);
    debug!("doc_unsubscribe: leaving {room}");
    socket.leave(room);
}

async fn on_doc_open(Data((doctype, docname)): Data<(String, String)>) {
    debug!("TODO doc_open: {doctype}/{docname}");
}

async fn on_doc_close(Data((doctype, docname)): Data<(String, String)>) {
    debug!("TODO doc_close: {doctype}/{docname}");
}

async fn on_doctype_subscribe(
    socket: SocketRef,
    Data(doctype): Data<String>,
    Extension(identity): Extension<Identity>,
    State(state): State<ServerState>,
) {
    let room = doctype_room(&doctype);

    // Already joined: skip the permission check and the duplicate join.
    if socket
        .rooms()
        .iter()
        .any(|joined| joined.as_ref() == room)
    {
        debug!("doctype_subscribe: already joined {room}");
        return;
    }

    // Frappe's socket.has_permission; it always allows until the call exists.
    if !auth::has_permission(&state, &identity, &doctype, None).await {
        debug!("doctype_subscribe denied: {doctype}");
        return;
    }

    debug!("doctype_subscribe: joining {room}");
    socket.join(room);
}

async fn on_doctype_unsubscribe(socket: SocketRef, Data(doctype): Data<String>) {
    let room = doctype_room(&doctype);
    debug!("doctype_unsubscribe: leaving {room}");
    socket.leave(room);
}

async fn on_task_subscribe(socket: SocketRef, Data(task_id): Data<String>) {
    let room = task_room(&task_id);
    debug!("task_subscribe: joining {room}");
    socket.join(room);
}

async fn on_task_unsubscribe(socket: SocketRef, Data(task_id): Data<String>) {
    let room = task_room(&task_id);
    debug!("task_unsubscribe: leaving {room}");
    socket.leave(room);
}

async fn on_progress_subscribe(socket: SocketRef, Data(task_id): Data<String>) {
    let room = task_room(&task_id);
    debug!("progress_subscribe: joining {room}");
    socket.join(room);
}

// Flow handlers, commented until the Redis-backed flow subsystem exists.
// async fn on_flow_subscribe(data: Data<serde_json::Value>, ack: Ack) {}
// async fn on_flow_unsubscribe(data: Data<String>) {}

/// Single disconnect handler: socketioxide replaces duplicate registrations,
/// so the document and flow cleanups are called from here.
async fn on_disconnect(socket: SocketRef, reason: DisconnectReason) {
    info!("Socket.IO disconnected: {} {}", socket.id, reason);

    // notify_disconnected_documents(&socket);
    // flow::release_all(&socket);
}
