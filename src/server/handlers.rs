//! Client events of a site namespace, in the order of Frappe's `handlers.py`.

use std::sync::{Arc, Mutex};

use socketioxide::extract::{Data, Extension, SocketRef, State};
use socketioxide::socket::DisconnectReason;
use tracing::{debug, warn};

use super::ServerState;
use super::auth::Session;
use super::flow_handlers;
use super::rooms::{self, doc_room, doctype_room, open_doc_room, task_room, user_room};
use super::rooms::{SITE_ROOM, WEBSITE_ROOM};

/// Documents currently open on a socket.
#[derive(Clone, Default)]
pub(super) struct OpenDocuments(Arc<Mutex<Vec<(String, String)>>>);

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

/// Handles a client that connected to a dynamic site namespace.
pub(super) async fn on_connect(socket: SocketRef, Extension(session): Extension<Session>) {
    debug!("Socket.IO connected: {}", socket.ns());

    // Private namespace room used by publish_realtime(user=...).
    socket.join(user_room(&session.identity.user_name));

    // Namespace room shared by every client of this site.
    socket.join(WEBSITE_ROOM);

    // Site-wide namespace room, for System Users only.
    if session.identity.user_type == "System User" {
        socket.join(SITE_ROOM);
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

    socket.on("flow:subscribe", flow_handlers::on_flow_subscribe);
    socket.on("flow:unsubscribe", flow_handlers::on_flow_unsubscribe);
}

/// Answers a client `ping` with `pong`.
async fn on_ping(socket: SocketRef) {
    socket.emit("pong", &()).ok();
}

async fn on_doctype_subscribe(
    socket: SocketRef,
    Data(doctype): Data<String>,
    Extension(session): Extension<Session>,
) {
    let room = doctype_room(&doctype);

    if rooms::joined(&socket, &room) {
        return;
    }

    if let Err(err) = session.has_permission(&doctype, None).await {
        debug!("doctype_subscribe denied: {doctype}: {err}");
        return;
    }

    socket.join(room);
}

async fn on_doctype_unsubscribe(socket: SocketRef, Data(doctype): Data<String>) {
    socket.leave(doctype_room(&doctype));
}

async fn on_task_subscribe(socket: SocketRef, Data(task_id): Data<String>) {
    socket.join(task_room(&task_id));
}

async fn on_task_unsubscribe(socket: SocketRef, Data(task_id): Data<String>) {
    socket.leave(task_room(&task_id));
}

async fn on_progress_subscribe(socket: SocketRef, Data(task_id): Data<String>) {
    socket.join(task_room(&task_id));
}

async fn on_doc_subscribe(
    socket: SocketRef,
    Data((doctype, docname)): Data<(String, String)>,
    Extension(session): Extension<Session>,
) {
    let room = doc_room(&doctype, &docname);

    if rooms::joined(&socket, &room) {
        return;
    }

    if let Err(err) = session
        .has_permission(&doctype, Some(&docname))
        .await
    {
        debug!("doc_subscribe denied: {doctype}/{docname}: {err}");
        return;
    }

    socket.join(room);
}

async fn on_doc_unsubscribe(socket: SocketRef, Data((doctype, docname)): Data<(String, String)>) {
    socket.leave(doc_room(&doctype, &docname));
}

async fn on_doc_open(
    socket: SocketRef,
    Data((doctype, docname)): Data<(String, String)>,
    Extension(session): Extension<Session>,
    Extension(documents): Extension<OpenDocuments>,
) {
    let room = open_doc_room(&doctype, &docname);

    if rooms::joined(&socket, &room) {
        notify_doc_viewers(&socket, &doctype, &docname).await;
        return;
    }

    if let Err(err) = session
        .has_permission(&doctype, Some(&docname))
        .await
    {
        debug!("doc_open denied: {doctype}/{docname}: {err}");
        return;
    }

    socket.join(room);
    documents.add(&doctype, &docname);

    notify_doc_viewers(&socket, &doctype, &docname).await;
}

async fn on_doc_close(
    socket: SocketRef,
    Data((doctype, docname)): Data<(String, String)>,
    Extension(documents): Extension<OpenDocuments>,
) {
    socket.leave(open_doc_room(&doctype, &docname));
    documents.remove(&doctype, &docname);

    notify_doc_viewers(&socket, &doctype, &docname).await;
}

/// Single disconnect handler: socketioxide replaces duplicate registrations,
/// so the document and flow cleanups are called from here.
async fn on_disconnect(
    socket: SocketRef,
    reason: DisconnectReason,
    Extension(documents): Extension<OpenDocuments>,
    State(state): State<ServerState>,
) {
    debug!("Socket.IO disconnected: {} {}", socket.id, reason);

    // The socket is leaving every open document; notify the remaining viewers.
    for (doctype, docname) in documents.take() {
        // socketioxide removes the socket from its rooms only after this handler returns.
        socket.leave(open_doc_room(&doctype, &docname));
        notify_doc_viewers(&socket, &doctype, &docname).await;
    }

    flow_handlers::release_all(&state, &socket);
}

/// Emits `doc_viewers` to the clients viewing an open document.
async fn notify_doc_viewers(socket: &SocketRef, doctype: &str, docname: &str) {
    let room = open_doc_room(doctype, docname);
    let self_user = socket
        .extensions
        .get::<Session>()
        .map(|session| session.identity.user_name);

    let mut users = Vec::new();
    for peer in socket.within(room.clone()).sockets() {
        if let Some(session) = peer.extensions.get::<Session>() {
            users.push(session.identity.user_name);
        }
    }

    // Do not notify a lone viewer about themselves.
    if users.len() == 1 && self_user.as_deref() == Some(users[0].as_str()) {
        return;
    }

    // A user with several tabs open is listed once.
    users.sort();
    users.dedup();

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

/// Dev only: forwards esbuild's "open in editor" request to Redis.
async fn on_open_in_editor(Data(data): Data<serde_json::Value>, State(state): State<ServerState>) {
    // Outside developer mode, nothing a browser sends here reaches Redis.
    if !state.config.developer_mode {
        return;
    }

    let published = state
        .redis
        .publish("open_in_editor", &data.to_string())
        .await;

    if let Err(err) = published {
        warn!("cannot publish open_in_editor: {err}");
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;
    use std::time::Duration;

    use axum::Router;
    use axum::http::header::COOKIE;
    use axum::http::{HeaderValue, StatusCode};
    use futures_util::{SinkExt, StreamExt};
    use socketioxide::SocketIo;
    use socketioxide::extract::{Data, Extension, SocketRef, State};
    use socketioxide::handler::ConnectHandler;
    use tokio::net::{TcpListener, TcpStream};
    use tokio::sync::mpsc::{UnboundedReceiver, unbounded_channel};
    use tokio::time::timeout;
    use tokio_tungstenite::tungstenite::Message;
    use tokio_tungstenite::{MaybeTlsStream, WebSocketStream, connect_async};

    use super::super::ServerState;
    use super::super::auth::{AuthResult, Session};
    use super::super::frappe::{Credential, Frappe, Identity};
    use super::super::redis::Redis;
    use super::{OpenDocuments, on_connect};
    use crate::config::Config;
    use crate::server::flow_handlers::FlowChannels;
    use crate::testing::{ALLOWED, fake_frappe, fake_redis};

    type Client = WebSocketStream<MaybeTlsStream<TcpStream>>;

    /// Stands in for `authenticate`: the connect payload names the user.
    async fn identify(
        socket: SocketRef,
        Data(auth): Data<serde_json::Value>,
        State(state): State<ServerState>,
    ) -> AuthResult {
        let user_name = auth["user"].as_str().ok_or("missing user")?;
        let session = Session {
            identity: Identity {
                user_name: user_name.to_string(),
                user_type: "System User".to_string(),
                installed_apps: Vec::new(),
            },
            site: "a.localhost".to_string(),
            credential: Credential {
                name: COOKIE,
                value: HeaderValue::from_static("sid=abc"),
            },
            frappe: state.frappe.clone(),
        };

        let _ = socket.extensions.insert(session);
        let _ = socket.extensions.insert(OpenDocuments::default());
        let _ = socket.extensions.insert(FlowChannels::default());
        return Ok(());
    }

    /// Serves the real handlers over a Frappe that allows everything.
    async fn start() -> (String, UnboundedReceiver<()>) {
        return start_with(StatusCode::OK, ALLOWED).await;
    }

    /// Serves the real handlers over a Frappe that always answers `body`; the
    /// receiver yields once per ready socket.
    async fn start_with(status: StatusCode, body: &'static str) -> (String, UnboundedReceiver<()>) {
        let (web, _) = fake_frappe(status, &[body]).await;
        let config = Config::default();
        let redis = Redis::new(&fake_redis(&[Some("s3cret")])).unwrap();
        let frappe = Frappe::new(&web, redis.clone()).unwrap();
        let state = ServerState {
            config: Arc::new(config),
            frappe,
            redis,
            subscriptions: Arc::new(Default::default()),
        };
        let (layer, io) = SocketIo::builder()
            .with_state(state)
            .build_layer();

        // A client may only send events after on_connect registered them.
        let (sender, ready) = unbounded_channel();
        let handler = move |socket: SocketRef, session: Extension<Session>| {
            let sender = sender.clone();
            async move {
                on_connect(socket, session).await;
                sender.send(()).ok();
            }
        };
        io.dyn_ns("/{*site}", handler.with(identify))
            .unwrap();

        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let address = listener.local_addr().unwrap();
        tokio::spawn(async move {
            axum::serve(listener, Router::new().layer(layer))
                .await
                .unwrap();
        });

        let url = format!("ws://{address}/socket.io/?EIO=4&transport=websocket");
        return (url, ready);
    }

    async fn send(client: &mut Client, packet: &str) {
        client
            .send(Message::Text(packet.to_string().into()))
            .await
            .unwrap();
    }

    /// Connects `user` to a site and opens the document `Task/abc`.
    async fn open_task(url: &str, ready: &mut UnboundedReceiver<()>, user: &str) -> Client {
        let (mut client, _) = connect_async(url)
            .await
            .expect("websocket connects");

        let auth = serde_json::json!({ "user": user });
        send(&mut client, &format!("40/a.localhost,{auth}")).await;
        timeout(Duration::from_secs(5), ready.recv())
            .await
            .expect("a connect handler");

        send(&mut client, r#"42/a.localhost,["doc_open","Task","abc"]"#).await;
        return client;
    }

    /// Reads packets until a `doc_viewers` event lists exactly `users`.
    async fn expect_viewers(client: &mut Client, users: &[&str]) {
        let expected = format!("\"users\":{}", serde_json::json!(users));
        loop {
            let message = timeout(Duration::from_secs(5), client.next())
                .await
                .unwrap_or_else(|_| panic!("no doc_viewers with {users:?}"))
                .expect("an open websocket")
                .expect("a websocket message");

            if let Message::Text(text) = message
                && text.contains("\"doc_viewers\"")
                && text.contains(&expected)
            {
                return;
            }
        }
    }

    #[tokio::test]
    async fn answers_ping_with_pong() {
        let (url, mut ready) = start().await;
        let mut alice = open_task(&url, &mut ready, "alice").await;

        send(&mut alice, r#"42/a.localhost,["ping"]"#).await;

        loop {
            let message = timeout(Duration::from_secs(5), alice.next())
                .await
                .expect("a pong")
                .expect("an open websocket")
                .expect("a websocket message");

            if let Message::Text(text) = message
                && text.contains("\"pong\"")
            {
                return;
            }
        }
    }

    #[tokio::test]
    async fn does_not_open_a_document_that_frappe_refuses() {
        let (url, mut ready) = start_with(StatusCode::FORBIDDEN, "{}").await;
        let mut alice = open_task(&url, &mut ready, "alice").await;

        // Being listed as a viewer would show that the document was opened.
        let viewers = timeout(
            Duration::from_millis(500),
            expect_viewers(&mut alice, &["alice"]),
        )
        .await;

        assert!(viewers.is_err());
    }

    #[tokio::test]
    async fn drops_a_disconnected_user_from_the_viewers() {
        let (url, mut ready) = start().await;
        let mut alice = open_task(&url, &mut ready, "alice").await;
        let mut bob = open_task(&url, &mut ready, "bob").await;
        expect_viewers(&mut alice, &["alice", "bob"]).await;
        expect_viewers(&mut bob, &["alice", "bob"]).await;

        send(&mut alice, "41/a.localhost,").await;

        expect_viewers(&mut bob, &["bob"]).await;
    }

    #[tokio::test]
    async fn lists_a_user_with_two_tabs_once() {
        let (url, mut ready) = start().await;
        let mut first = open_task(&url, &mut ready, "alice").await;
        let mut second = open_task(&url, &mut ready, "alice").await;

        expect_viewers(&mut first, &["alice"]).await;
        expect_viewers(&mut second, &["alice"]).await;
    }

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
