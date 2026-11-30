//! The roomcast server.
//!
//! It serves Socket.IO over TCP or a Unix socket and stops on a signal.

mod auth;
mod redis;
mod rooms;

use std::sync::{Arc, Mutex};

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
use self::rooms::{doc_room, doctype_room, open_doc_room, task_room, user_room};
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

/// Documents currently open on a socket.
#[derive(Clone, Default)]
pub(in crate::server) struct OpenDocuments(Arc<Mutex<Vec<(String, String)>>>);

impl OpenDocuments {
    fn add(&self, doctype: &str, docname: &str) {
        let mut documents = self.0.lock().unwrap();
        if documents
            .iter()
            .any(|(dt, dn)| dt.as_str() == doctype && dn.as_str() == docname)
        {
            return;
        }

        documents.push((doctype.to_string(), docname.to_string()));
    }

    fn remove(&self, doctype: &str, docname: &str) {
        self.0
            .lock()
            .unwrap()
            .retain(|(dt, dn)| dt.as_str() != doctype || dn.as_str() != docname);
    }

    fn take(&self) -> Vec<(String, String)> {
        return std::mem::take(&mut *self.0.lock().unwrap());
    }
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
    socket.join(user_room(&identity.user_name));

    // Namespace room shared by every client of this site.
    socket.join("website");

    // Site-wide namespace room, for System Users only.
    if identity.user_type == "System User" {
        socket.join("all");
    }

    // Client events from Frappe's on_connection and frappe_handlers.
    socket.on("ping", on_ping);

    socket.on("doctype_subscribe", on_doctype_subscribe);
    socket.on("doctype_unsubscribe", on_doctype_unsubscribe);

    socket.on("task_subscribe", on_task_subscribe);
    socket.on("task_unsubscribe", on_task_unsubscribe);
    socket.on("progress_subscribe", on_progress_subscribe);

    socket.on("doc_subscribe", on_doc_subscribe);
    socket.on("doc_unsubscribe", on_doc_unsubscribe);
    socket.on("doc_open", on_doc_open);
    socket.on("doc_close", on_doc_close);

    socket.on_disconnect(on_disconnect);

    socket.on("open_in_editor", on_open_in_editor);

    // Flow handlers: a separate Redis-backed subsystem, not implemented yet.
    // socket.on("flow:subscribe", on_flow_subscribe);
    // socket.on("flow:unsubscribe", on_flow_unsubscribe);
}

/// Answers a client `ping` with `pong`.
async fn on_ping(socket: SocketRef) {
    debug!("ping from {}", socket.id);
    socket.emit("pong", &()).ok();
}

async fn on_doctype_subscribe(
    socket: SocketRef,
    Data(doctype): Data<String>,
    Extension(identity): Extension<Identity>,
    State(state): State<ServerState>,
) {
    let room = doctype_room(&doctype);

    if rooms::joined(&socket, &room) {
        debug!("doctype_subscribe: already joined {room}");
        return;
    }

    if !auth::has_permission(&state, &identity, &doctype, None).await {
        debug!("doctype_subscribe denied: {doctype}");
        return;
    }

    rooms::join(&socket, room, "doctype_subscribe");
}

async fn on_doctype_unsubscribe(socket: SocketRef, Data(doctype): Data<String>) {
    rooms::leave(&socket, doctype_room(&doctype), "doctype_unsubscribe");
}

async fn on_task_subscribe(socket: SocketRef, Data(task_id): Data<String>) {
    rooms::join(&socket, task_room(&task_id), "task_subscribe");
}

async fn on_task_unsubscribe(socket: SocketRef, Data(task_id): Data<String>) {
    rooms::leave(&socket, task_room(&task_id), "task_unsubscribe");
}

async fn on_progress_subscribe(socket: SocketRef, Data(task_id): Data<String>) {
    rooms::join(&socket, task_room(&task_id), "progress_subscribe");
}

async fn on_doc_subscribe(
    socket: SocketRef,
    Data((doctype, docname)): Data<(String, String)>,
    Extension(identity): Extension<Identity>,
    State(state): State<ServerState>,
) {
    let room = doc_room(&doctype, &docname);

    if rooms::joined(&socket, &room) {
        debug!("doc_subscribe: already joined {room}");
        return;
    }

    if !auth::has_permission(&state, &identity, &doctype, Some(docname.as_str())).await {
        debug!("doc_subscribe denied: {doctype}/{docname}");
        return;
    }

    rooms::join(&socket, room, "doc_subscribe");
}

async fn on_doc_unsubscribe(socket: SocketRef, Data((doctype, docname)): Data<(String, String)>) {
    rooms::leave(&socket, doc_room(&doctype, &docname), "doc_unsubscribe");
}

async fn on_doc_open(
    socket: SocketRef,
    Data((doctype, docname)): Data<(String, String)>,
    Extension(identity): Extension<Identity>,
    Extension(documents): Extension<OpenDocuments>,
    State(state): State<ServerState>,
) {
    let room = open_doc_room(&doctype, &docname);

    if rooms::joined(&socket, &room) {
        notify_doc_viewers(&socket, &doctype, &docname).await;
        return;
    }

    if !auth::has_permission(&state, &identity, &doctype, Some(docname.as_str())).await {
        debug!("doc_open denied: {doctype}/{docname}");
        return;
    }

    rooms::join(&socket, room, "doc_open");
    documents.add(&doctype, &docname);

    notify_doc_viewers(&socket, &doctype, &docname).await;
}

async fn on_doc_close(
    socket: SocketRef,
    Data((doctype, docname)): Data<(String, String)>,
    Extension(documents): Extension<OpenDocuments>,
) {
    rooms::leave(&socket, open_doc_room(&doctype, &docname), "doc_close");
    documents.remove(&doctype, &docname);

    notify_doc_viewers(&socket, &doctype, &docname).await;
}

/// Single disconnect handler: socketioxide replaces duplicate registrations,
/// so the document and flow cleanups are called from here.
async fn on_disconnect(
    socket: SocketRef,
    reason: DisconnectReason,
    Extension(documents): Extension<OpenDocuments>,
) {
    info!("Socket.IO disconnected: {} {}", socket.id, reason);

    // The socket is leaving every open document; notify the remaining viewers.
    for (doctype, docname) in documents.take() {
        notify_doc_viewers(&socket, &doctype, &docname).await;
    }

    // flow::release_all(&socket);
}

/// Emits `doc_viewers` to the clients viewing an open document.
async fn notify_doc_viewers(socket: &SocketRef, doctype: &str, docname: &str) {
    let room = open_doc_room(doctype, docname);
    let self_user = socket
        .extensions
        .get::<Identity>()
        .map(|identity| identity.user_name);

    let mut users = Vec::new();
    for peer in socket.within(room.clone()).sockets() {
        if let Some(identity) = peer.extensions.get::<Identity>()
            && !users.contains(&identity.user_name)
        {
            users.push(identity.user_name);
        }
    }

    // Do not notify a lone viewer about themselves.
    if users.len() == 1 && self_user.as_deref() == Some(users[0].as_str()) {
        return;
    }

    debug!("doc_viewers: {doctype}/{docname} -> {users:?}");

    let payload = serde_json::json!({
        "doctype": doctype,
        "docname": docname,
        "users": users,
    });

    socket
        .within(room)
        .emit("doc_viewers", &payload)
        .await
        .ok();
}

async fn on_open_in_editor(Data(data): Data<serde_json::Value>) {
    debug!("TODO open_in_editor: {data:?}");
}

// Flow handlers, commented until the Redis-backed flow subsystem exists.
// async fn on_flow_subscribe(data: Data<serde_json::Value>, ack: Ack) {}
// async fn on_flow_unsubscribe(data: Data<String>) {}

#[cfg(test)]
mod tests {
    use super::OpenDocuments;

    #[test]
    fn tracks_open_documents_without_duplicates() {
        let documents = OpenDocuments::default();

        documents.add("Task", "abc");
        documents.add("Task", "abc");
        assert_eq!(documents.0.lock().unwrap().len(), 1);

        documents.remove("Task", "abc");
        assert!(documents.0.lock().unwrap().is_empty());
    }

    #[test]
    fn takes_open_documents_on_disconnect() {
        let documents = OpenDocuments::default();

        documents.add("Task", "abc");
        assert_eq!(
            documents.take(),
            vec![("Task".to_string(), "abc".to_string())]
        );
        assert!(documents.take().is_empty());
    }
}
