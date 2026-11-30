//! Frappe authentication for the dynamic site namespaces.

use socketioxide::extract::SocketRef;

use super::ServerState;
use super::handlers::OpenDocuments;

/// What authentication can fail with for now.
pub(super) type AuthResult = std::result::Result<(), &'static str>;

/// Per-socket identity, temporary until Frappe authentication lands.
#[derive(Clone)]
pub(super) struct Identity {
    pub(super) user_name: String,
    pub(super) user_type: String,
}

/// Temporary authentication: accepts every connection as Guest.
pub(super) async fn authenticate(socket: SocketRef) -> AuthResult {
    let identity = Identity {
        user_name: "Guest".to_string(),
        user_type: "Website User".to_string(),
    };

    let _ = socket.extensions.insert(identity);

    // Session state must exist before any client event can arrive.
    let _ = socket.extensions.insert(OpenDocuments::default());
    return Ok(());
}

/// Temporary permission check; always allows until the Frappe call exists.
pub(super) async fn has_permission(
    _state: &ServerState,
    _identity: &Identity,
    _doctype: &str,
    _name: Option<&str>,
) -> bool {
    return true;
}
