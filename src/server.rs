//! The roomcast server.
//!
//! It serves Socket.IO over TCP or a Unix socket and stops on a signal.

mod redis;

use axum::Router;
use axum_unified_listener::Listener;
use socketioxide::SocketIo;
use socketioxide::extract::SocketRef;
use tokio::signal::unix::{SignalKind, signal};
use tracing::{debug, info};

use self::redis::Redis;
use crate::Result;
use crate::config::Config;

/// Serves Socket.IO until a signal asks the server to stop.
pub(crate) async fn serve(config: Config) -> Result {
    // Assemble the app before serving: auth and events share Redis through the
    // Socket.IO state, and the Socket.IO layer is mounted in the axum router.
    let redis = Redis::new(&config.redis)?;

    let (layer, io) = SocketIo::builder()
        .with_state(redis)
        .build_layer();

    let router = Router::new().layer(layer);

    // Register namespaces before serving; auth will add middleware to the
    // dynamic site namespace.
    io.ns("/", on_connect);
    io.dyn_ns("/{*site}", on_dyn_connect)?;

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

    let listener = Listener::bind(&config.listen).await?;
    info!("listening on {}", listener.address()?);

    axum::serve(listener, router)
        .with_graceful_shutdown(shutdown)
        .await?;

    info!("server stopped");

    return Ok(());
}

/// Handles a client that connected to the default namespace.
async fn on_connect(_socket: SocketRef) {}

/// Handles a client that connected to a dynamic site namespace.
///
/// The spike keeps the handler empty; the debug line proves it sees the
/// namespace path parsed from `/{*site}`.
async fn on_dyn_connect(socket: SocketRef) {
    debug!("socket connected to namespace {}", socket.ns());
}
