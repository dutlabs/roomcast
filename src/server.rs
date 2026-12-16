//! The roomcast server.
//!
//! It serves Socket.IO over TCP or a Unix socket and stops on a signal.

mod auth;
mod bridge;
mod flow_handlers;
mod frappe;
mod handlers;
mod redis;
mod rooms;

use std::collections::{HashMap, HashSet};
use std::sync::{Arc, Mutex};

use axum::Router;
use axum_unified_listener::Listener;
use socketioxide::SocketIo;
use socketioxide::handler::ConnectHandler;
use socketioxide::socket::Sid;
use tokio::signal::unix::{SignalKind, signal};
use tokio::sync::watch;
use tower_http::cors::CorsLayer;
use tracing::info;

use self::auth::authenticate;
use self::frappe::Frappe;
use self::handlers::on_connect;
use self::redis::Redis;
use crate::Result;
use crate::config::Config;
use crate::server::flow_handlers::FlowState;

pub(crate) struct Subscription {
    sender: watch::Sender<FlowState>,
    receiver: watch::Receiver<FlowState>,
    relay: Option<tokio::task::JoinHandle<()>>,
    sockets: HashSet<Sid>,
}

impl Subscription {
    pub(crate) fn new() -> Subscription {
        let (sender, receiver) = watch::channel(FlowState::Pending);
        Subscription {
            sender,
            receiver,
            relay: None,
            sockets: HashSet::new(),
        }
    }

    pub(crate) fn mark_ready(&self) {
        let _ = self.sender.send(FlowState::Ready);
    }

    pub(crate) fn mark_failed(&self) {
        let _ = self.sender.send(FlowState::Failed);
    }
}

/// Shared state for authentication and client handlers.
#[derive(Clone)]
pub(in crate::server) struct ServerState {
    pub(in crate::server) config: Arc<Config>,
    pub(in crate::server) redis: Redis,
    pub(in crate::server) frappe: Frappe,
    pub(in crate::server) subscriptions: Arc<Mutex<HashMap<String, Subscription>>>,
}

#[cfg(test)]
impl ServerState {
    /// A state that talks to the fakes of `crate::testing`.
    fn for_tests(webserver_url: String, redis_url: String, site: Option<&str>) -> ServerState {
        let config = Config {
            site: site.map(str::to_string),
            ..Config::default()
        };
        let redis = Redis::new(&redis_url).unwrap();

        return ServerState {
            frappe: Frappe::new(&webserver_url, redis.clone()).unwrap(),
            redis,
            config: Arc::new(config),
            subscriptions: Arc::new(Mutex::new(HashMap::new())),
        };
    }
}

/// Serves Socket.IO until a signal asks the server to stop.
pub(crate) async fn serve(config: Config) -> Result {
    let config = Arc::new(config);

    // One Redis client, shared by the server state and the event bridge.
    let redis = Redis::new(&config.redis)?;

    // What authentication and client handlers can reach from a socket.
    let state = ServerState {
        config: Arc::clone(&config),
        redis: redis.clone(),
        frappe: Frappe::new(&config.webserver_url, redis.clone())?,
        subscriptions: Arc::new(Mutex::new(HashMap::new())),
    };

    // `io` manages namespaces and rooms; `layer` plugs Socket.IO into HTTP.
    let (layer, io) = SocketIo::builder()
        .with_state(state)
        .build_layer();

    // The browser reaches the port from the site's origin. Any origin is mirrored,
    // as Frappe does; `authenticate` is where the origin is checked.
    let router = Router::new()
        .layer(layer)
        .layer(CorsLayer::very_permissive());

    // Only site namespaces are served: `/` is not a Frappe site, so a client
    // connecting to it gets "Invalid namespace". The authenticate middleware
    // asks Frappe who the client is before any handler runs.
    io.dyn_ns("/{*site}", on_connect.with(authenticate))?;

    // A background task subscribes to Redis, receives the messages Frappe
    // publishes there and delivers them to Socket.IO.
    let bridge = bridge::run(redis, io.clone());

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
        bridge.abort();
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
