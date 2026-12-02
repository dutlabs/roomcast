//! Frappe authentication for the dynamic site namespaces.
//!
//! The site and the origin are checked, but the user is still provisional and
//! insecure: Frappe is never asked, so whatever the browser's cookies say is
//! believed.

use axum::http::header::{COOKIE, HOST, ORIGIN};
use axum::http::{HeaderMap, HeaderName, Uri};
use percent_encoding::percent_decode_str;
use socketioxide::extract::{SocketRef, State};
use tracing::debug;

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

/// The header a proxy uses to say which site the request is for.
const SITE_HEADER: HeaderName = HeaderName::from_static("x-frappe-site-name");

/// The site the client is asking for, in Frappe's order of precedence.
fn site_name(headers: &HeaderMap, default_site: Option<&str>) -> Option<String> {
    if let Some(site) = header(headers, SITE_HEADER) {
        return hostname(site);
    }

    // A local address names no site, so the bench's default one is meant.
    let host = header(headers, HOST).and_then(hostname);
    let is_local = matches!(host.as_deref(), Some("localhost" | "127.0.0.1"));
    if is_local && let Some(site) = default_site {
        return Some(site.to_string());
    }

    if let Some(origin) = header(headers, ORIGIN) {
        return hostname(origin);
    }

    return host;
}

/// Whether the page that opened the socket belongs to the host being called.
fn same_origin(headers: &HeaderMap) -> bool {
    let Some(host) = header(headers, HOST) else {
        return false;
    };

    // Browsers omit Origin on same-origin polling.
    let Some(origin) = header(headers, ORIGIN) else {
        return true;
    };

    // Ports are ignored: in development the page and roomcast use different ones.
    return hostname(origin) == hostname(host);
}

/// The host name of a `Host` or `Origin` value, without scheme or port.
fn hostname(value: &str) -> Option<String> {
    let uri = value.parse::<Uri>().ok()?;

    return uri.host().map(str::to_ascii_lowercase);
}

/// Reads one text header; an empty one counts as absent.
fn header(headers: &HeaderMap, name: HeaderName) -> Option<&str> {
    let value = headers.get(name)?.to_str().ok()?;

    return Some(value).filter(|value| !value.is_empty());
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
    mod identity {
        use axum::http::header::COOKIE;
        use axum::http::{HeaderMap, HeaderValue};

        use super::super::identity_from_cookies;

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

    mod request {
        use axum::http::header::{HOST, ORIGIN};
        use axum::http::{HeaderMap, HeaderName, HeaderValue};

        use super::super::{SITE_HEADER, hostname, same_origin, site_name};

        fn headers(pairs: &[(HeaderName, &'static str)]) -> HeaderMap {
            let mut headers = HeaderMap::new();
            for (name, value) in pairs {
                headers.insert(name.clone(), HeaderValue::from_static(value));
            }
            return headers;
        }

        #[test]
        fn reads_the_host_name() {
            let name = |value| hostname(value);

            assert_eq!(name("a.localhost").as_deref(), Some("a.localhost"));
            assert_eq!(name("a.localhost:9000").as_deref(), Some("a.localhost"));
            assert_eq!(
                name("http://A.localhost:8000").as_deref(),
                Some("a.localhost")
            );
            assert_eq!(name("not a host"), None);
        }

        #[test]
        fn picks_the_site_in_frappe_order() {
            let site = |pairs: &[(HeaderName, &'static str)]| {
                return site_name(&headers(pairs), Some("default.localhost"));
            };

            let proxied = [(SITE_HEADER, "a.localhost"), (HOST, "localhost")];
            assert_eq!(site(&proxied).as_deref(), Some("a.localhost"));

            let local = [(HOST, "127.0.0.1:9000"), (ORIGIN, "http://b.localhost")];
            assert_eq!(site(&local).as_deref(), Some("default.localhost"));

            let browser = [(HOST, "c.localhost:9000"), (ORIGIN, "http://b.localhost")];
            assert_eq!(site(&browser).as_deref(), Some("b.localhost"));

            let host_only = [(HOST, "c.localhost:9000")];
            assert_eq!(site(&host_only).as_deref(), Some("c.localhost"));
        }

        #[test]
        fn keeps_localhost_without_a_default_site() {
            let site = site_name(&headers(&[(HOST, "localhost:9000")]), None);

            assert_eq!(site.as_deref(), Some("localhost"));
        }

        #[test]
        fn compares_the_origin_with_the_host() {
            let same = |pairs: &[(HeaderName, &'static str)]| same_origin(&headers(pairs));

            assert!(same(&[
                (HOST, "a.localhost:9000"),
                (ORIGIN, "http://a.localhost:8000")
            ]));
            assert!(same(&[(HOST, "a.localhost")]));
            assert!(!same(&[
                (HOST, "a.localhost"),
                (ORIGIN, "http://evil.example")
            ]));
            assert!(!same(&[(HOST, "a.localhost"), (ORIGIN, "null")]));
            assert!(!same(&[(ORIGIN, "http://a.localhost")]));
        }
    }
}
