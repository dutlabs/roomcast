//! Binding, serving and closing the configured listener.

use std::future::Future;
use std::io::{self, Write};
use std::path::Path;

use axum::Router;
use tokio::net::{TcpListener, UnixListener};

use crate::Result;
use crate::config::Listen;

/// Serves the app on the configured listener until shutdown resolves.
pub(super) async fn serve<F>(listen: &Listen, app: Router, shutdown: F) -> Result
where
    F: Future<Output = ()> + Send + 'static,
{
    match listen {
        Listen::Tcp(addr) => {
            let listener = TcpListener::bind(*addr).await?;
            announce(listener.local_addr()?.to_string())?;

            axum::serve(listener, app)
                .with_graceful_shutdown(shutdown)
                .await?;
        }
        Listen::Uds(path) => {
            let listener = bind_uds(path)?;
            announce(format!("unix:{}", path.display()))?;

            let result = axum::serve(listener, app)
                .with_graceful_shutdown(shutdown)
                .await;
            remove_socket(path);
            result?;
        }
    }

    return Ok(());
}

/// Writes the readiness line and makes it visible to a piped stdout.
fn announce(address: String) -> io::Result<()> {
    println!("listening on {address}");
    return io::stdout().flush();
}

/// Binds a Unix socket, replacing a stale socket at the same path.
fn bind_uds(path: &Path) -> Result<UnixListener> {
    remove_stale_socket(path)?;
    return Ok(UnixListener::bind(path)?);
}

/// Removes the Unix socket after a clean shutdown; best effort.
fn remove_socket(path: &Path) {
    use std::os::unix::fs::FileTypeExt;

    if let Ok(metadata) = std::fs::symlink_metadata(path)
        && metadata.file_type().is_socket()
    {
        let _ = std::fs::remove_file(path);
    }
}

/// Removes a leftover socket; anything else at the path is left alone.
fn remove_stale_socket(path: &Path) -> Result {
    use std::os::unix::fs::FileTypeExt;

    match std::fs::symlink_metadata(path) {
        Ok(metadata) if metadata.file_type().is_socket() => {
            std::fs::remove_file(path)?;
            return Ok(());
        }
        Ok(_) => {
            return Err(
                format!("refusing to remove {}: it is not a socket", path.display()).into(),
            );
        }
        Err(err) if err.kind() == io::ErrorKind::NotFound => return Ok(()),
        Err(err) => return Err(err.into()),
    }
}
