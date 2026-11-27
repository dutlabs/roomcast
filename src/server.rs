//! The roomcast server.
//!
//! It serves Socket.IO over TCP or a Unix socket and stops on a signal.

mod listener;

use axum::Router;
use socketioxide::SocketIo;
use socketioxide::extract::SocketRef;
use tokio::signal::unix::{SignalKind, signal};

use crate::{Config, Result};

/// Serves Socket.IO until a signal asks the server to stop.
pub async fn serve(config: Config) -> Result {
    let (layer, io) = SocketIo::new_layer();
    let app = Router::new().layer(layer);

    // Register namespaces before serving; auth will add the per-site ones here.
    io.ns("/", on_connect);

    // Install the handlers before reporting readiness: a signal sent just after
    // the startup line must be handled, not kill the process by default.
    let mut interrupt = signal(SignalKind::interrupt())?;
    let mut terminate = signal(SignalKind::terminate())?;

    let shutdown = async move {
        tokio::select! {
            _ = interrupt.recv() => {}
            _ = terminate.recv() => {}
        }

        io.close().await;
    };

    return listener::serve(&config.listen, app, shutdown).await;
}

/// Handles a client that connected to the default namespace.
async fn on_connect(_socket: SocketRef) {}
