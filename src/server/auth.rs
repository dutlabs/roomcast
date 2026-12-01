//! Frappe authentication for the dynamic site namespaces.
//!
//! The site and the origin are checked, but the user is still provisional and
//! insecure: Frappe is never asked, so whatever the browser's cookies say is
//! believed.

mod request;

use axum::http::HeaderMap;
use axum::http::header::COOKIE;
use percent_encoding::percent_decode_str;
use socketioxide::extract::{SocketRef, State};
use tracing::debug;

use self::request::{same_origin, site_name};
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

/// Checks the site and the origin, then trusts the cookies for the user.
pub(super) async fn authenticate(
    socket: SocketRef,
    State(state): State<ServerState>,
) -> AuthResult {
    let headers = &socket.req_parts().headers;

    // One site's namespace must not be reachable through another site's address.
    let site = site_name(headers, state.config.site.as_deref());
    if socket.ns().strip_prefix('/') != site.as_deref() {
        debug!(
            "connect rejected: namespace {} for site {site:?}",
            socket.ns()
        );
        return Err("Invalid namespace");
    }

    // Browsers send cookies on cross-site WebSockets, so the page is checked here.
    if !same_origin(headers) {
        debug!("connect rejected: origin is not the host");
        return Err("Invalid origin");
    }

    let identity = identity_from_cookies(headers);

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

/// Builds the identity from the `user_id` and `system_user` cookies that Frappe
/// sets at login; without them the client is a Guest.
fn identity_from_cookies(headers: &HeaderMap) -> Identity {
    let user_name = cookie(headers, "user_id")
        .filter(|name| !name.is_empty())
        .unwrap_or_else(|| "Guest".to_string());

    let user_type = if cookie(headers, "system_user").as_deref() == Some("yes") {
        "System User"
    } else {
        "Website User"
    };

    return Identity {
        user_name,
        user_type: user_type.to_string(),
    };
}

/// Reads one cookie, percent-decoded because Frappe encodes the values.
fn cookie(headers: &HeaderMap, name: &str) -> Option<String> {
    let header = headers.get(COOKIE)?.to_str().ok()?;

    for pair in header.split(';') {
        if let Some((key, value)) = pair.trim().split_once('=')
            && key == name
        {
            let value = percent_decode_str(value).decode_utf8_lossy();
            return Some(value.into_owned());
        }
    }

    return None;
}

#[cfg(test)]
mod tests {
    use axum::http::header::COOKIE;
    use axum::http::{HeaderMap, HeaderValue};

    use super::identity_from_cookies;

    fn cookies(value: &'static str) -> HeaderMap {
        let mut headers = HeaderMap::new();
        headers.insert(COOKIE, HeaderValue::from_static(value));
        return headers;
    }

    #[test]
    fn reads_a_system_user_from_the_cookies() {
        let headers = cookies("sid=abc; system_user=yes; user_id=ana%40example.com");
        let identity = identity_from_cookies(&headers);

        assert_eq!(identity.user_name, "ana@example.com");
        assert_eq!(identity.user_type, "System User");
    }

    #[test]
    fn reads_a_website_user_from_the_cookies() {
        let headers = cookies("system_user=no; user_id=bob%40example.com");
        let identity = identity_from_cookies(&headers);

        assert_eq!(identity.user_name, "bob@example.com");
        assert_eq!(identity.user_type, "Website User");
    }

    #[test]
    fn is_a_guest_without_cookies() {
        let identity = identity_from_cookies(&HeaderMap::new());

        assert_eq!(identity.user_name, "Guest");
        assert_eq!(identity.user_type, "Website User");
    }
}
