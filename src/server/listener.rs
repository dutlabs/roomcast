//! A unified TCP and Unix-socket Listener for axum.

use std::io;
use std::os::unix::fs::FileTypeExt;
use std::path::PathBuf;
use std::time::Duration;

use tokio::io::{AsyncRead, AsyncWrite};
use tokio::net::{TcpListener, UnixListener};

use crate::Result;
use crate::config::Endpoint;

/// How long to wait after an accept error.
const ACCEPT_BACKOFF: Duration = Duration::from_millis(100);

/// A connection from either listener.
pub(super) trait Stream: AsyncRead + AsyncWrite + Unpin + Send {}

impl<T: AsyncRead + AsyncWrite + Unpin + Send> Stream for T {}

type Connection = Box<dyn Stream>;

/// A bound TCP or Unix-socket listener.
pub(super) enum Listener {
    Tcp(TcpListener),
    Uds(UnixListener, PathBuf),
}

impl Listener {
    /// Binds to the configured endpoint; an existing Unix socket is an error.
    pub(super) async fn bind(endpoint: &Endpoint) -> Result<Listener> {
        match endpoint {
            Endpoint::Tcp(addr) => {
                let listener = TcpListener::bind(*addr).await?;
                return Ok(Listener::Tcp(listener));
            }
            Endpoint::Uds(path) => {
                let listener = UnixListener::bind(path)
                    .map_err(|err| format!("cannot bind Unix socket {}: {err}", path.display()))?;
                return Ok(Listener::Uds(listener, path.to_path_buf()));
            }
        }
    }

    /// Reports the endpoint the listener is bound to.
    pub(super) fn address(&self) -> io::Result<Endpoint> {
        match self {
            Listener::Tcp(listener) => return Ok(Endpoint::Tcp(listener.local_addr()?)),
            Listener::Uds(_, path) => return Ok(Endpoint::Uds(path.clone())),
        }
    }
}

impl axum::serve::Listener for Listener {
    type Io = Connection;
    type Addr = ();

    async fn accept(&mut self) -> (Self::Io, Self::Addr) {
        loop {
            // Call Tokio's accept, not the axum Listener method with the same name.
            let accepted: io::Result<Connection> = match self {
                Listener::Tcp(listener) => match TcpListener::accept(listener).await {
                    Ok((stream, _)) => Ok(Box::new(stream) as Connection),
                    Err(err) => Err(err),
                },
                Listener::Uds(listener, _) => match UnixListener::accept(listener).await {
                    Ok((stream, _)) => Ok(Box::new(stream) as Connection),
                    Err(err) => Err(err),
                },
            };

            match accepted {
                Ok(connection) => return (connection, ()),
                Err(err) => {
                    eprintln!("accept error: {err}");
                    tokio::time::sleep(ACCEPT_BACKOFF).await;
                }
            }
        }
    }

    fn local_addr(&self) -> io::Result<Self::Addr> {
        return Ok(());
    }
}

impl Drop for Listener {
    fn drop(&mut self) {
        // Best effort: remove the Unix socket when the listener goes away.
        if let Listener::Uds(_, path) = self
            && let Ok(metadata) = std::fs::symlink_metadata(path.as_path())
            && metadata.file_type().is_socket()
        {
            let _ = std::fs::remove_file(path.as_path());
        }
    }
}
