//! The roomcast server.
//!
//! It serves Socket.IO over TCP or a Unix socket and stops on a signal.

mod auth;
mod bridge;
mod flow_handlers;
mod handlers;
mod redis;
mod rooms;

use std::sync::Arc;

use axum::Router;
use axum_unified_listener::Listener;
use socketioxide::SocketIo;
use socketioxide::handler::ConnectHandler;
use tokio::signal::unix::{SignalKind, signal};
use tower_http::cors::CorsLayer;
use tracing::info;

use self::auth::authenticate;
use self::handlers::on_connect;
use self::redis::Redis;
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

    // One Redis client, shared by the server state and the event bridge.
    let redis = Redis::new(&config.redis)?;

    // What authentication and client handlers can reach from a socket.
    let state = ServerState {
        config: Arc::clone(&config),
        redis: redis.clone(),
    };

    // `io` manages namespaces and rooms; `layer` plugs Socket.IO into HTTP.
    let (layer, io) = SocketIo::builder()
        .with_state(state)
        .build_layer();

    // The browser reaches the port from the site's origin. Mirroring any origin
    // is provisional, until the Origin check comes with authentication.
    let router = Router::new()
        .layer(layer)
        .layer(CorsLayer::very_permissive());

    // Only site namespaces are served: `/` is not a Frappe site, so a client
    // connecting to it gets "Invalid namespace". The temporary authenticate
    // middleware fills the Guest identity; real auth replaces it.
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
