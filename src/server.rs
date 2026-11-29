//! The roomcast server.
//!
//! It serves Socket.IO over TCP or a Unix socket and stops on a signal.

mod listener;
mod redis;

use std::io::Write;

use axum::Router;
use socketioxide::SocketIo;
use socketioxide::extract::SocketRef;
use tokio::signal::unix::{SignalKind, signal};

use self::listener::Listener;
use self::redis::Redis;
use crate::{Config, Endpoint, Result};

/// Serves Socket.IO until a signal asks the server to stop.
pub async fn serve(config: Config) -> Result {
    // Assemble the app before serving: auth and events share Redis through the
    // Socket.IO state, and the Socket.IO layer is mounted in the axum router.
    let redis = Redis::new(&config.redis)?;

    let (layer, io) = SocketIo::builder()
        .with_state(redis)
        .build_layer();

    let router = Router::new().layer(layer);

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

    let endpoint = config
        .listen
        .parse::<Endpoint>()
        .map_err(|err| std::io::Error::new(std::io::ErrorKind::InvalidInput, err))?;
    let listener = Listener::bind(&endpoint).await?;
    println!("listening on {}", listener.address()?);
    std::io::stdout().flush()?;

    axum::serve(listener, router)
        .with_graceful_shutdown(shutdown)
        .await?;

    return Ok(());
}

/// Handles a client that connected to the default namespace.
async fn on_connect(_socket: SocketRef) {}
