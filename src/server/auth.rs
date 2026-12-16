//! Frappe authentication for the dynamic site namespaces.
//!
//! A connection must be for its own site, come from that site's pages and carry
//! a credential that Frappe recognizes. Each client event then asks Frappe
//! for the permission it needs.

use axum::http::header::{AUTHORIZATION, COOKIE, HOST, ORIGIN};
use axum::http::{HeaderMap, HeaderName, HeaderValue, Uri};
use socketioxide::extract::{SocketRef, State};
use tracing::{debug, info};

use crate::server::flow_handlers::FlowChannels;

use super::ServerState;
use super::frappe::{Credential, Frappe, Identity, SITE_HEADER};
use super::handlers::OpenDocuments;

/// The reason a connection is refused, as the browser receives it.
pub(super) type AuthResult = std::result::Result<(), &'static str>;

/// A connected user: who Frappe says it is, and what it takes to ask Frappe
/// things on their behalf.
#[derive(Clone)]
pub(super) struct Session {
    pub(super) identity: Identity,
    pub(super) site: String,
    pub(super) credential: Credential,
    pub(super) frappe: Frappe,
}

/// Lets in only a client that Frappe recognizes.
pub(super) async fn authenticate(
    socket: SocketRef,
    State(state): State<ServerState>,
) -> AuthResult {
    let headers = &socket.req_parts().headers;

    // One site's namespace must not be reachable through another site's address.
    let site = site_name(headers, state.config.site.as_deref()).unwrap_or_default();
    if socket.ns().strip_prefix('/') != Some(site.as_str()) {
        info!(
            "connection refused: namespace {} is not the site {site:?}",
            socket.ns()
        );
        return Err("Invalid namespace");
    }

    // Browsers send cookies on cross-site WebSockets, so the page is checked here.
    if !same_origin(headers) {
        info!(
            "connection refused: origin {:?} does not match host {:?}",
            header(headers, ORIGIN),
            header(headers, HOST)
        );
        return Err("Invalid origin");
    }

    let Some(credential) = credential(headers) else {
        info!("connection refused: no credential for {site:?}");
        return Err("No authentication method used. Use cookie or authorization header.");
    };

    let Some(identity) = state
        .frappe
        .get_user_info(&site, &credential)
        .await
    else {
        info!(
            "connection refused: Frappe named no user on {site:?} \
             (invalid session, wrong secret or Frappe unreachable)"
        );
        return Err("Unauthorized");
    };

    debug!("connected: {} on {site:?}", identity.user_name);
    let _ = socket.extensions.insert(Session {
        identity,
        site,
        credential,
        frappe: state.frappe.clone(),
    });

    // Session state must exist before any client event can arrive.
    let _ = socket.extensions.insert(OpenDocuments::default());
    let _ = socket.extensions.insert(FlowChannels::default());
    return Ok(());
}

impl Session {
    /// Asks Frappe whether this user may read a doctype, or one document of it
    /// when `name` is given.
    pub(super) async fn has_permission(&self, doctype: &str, name: Option<&str>) -> crate::Result {
        return self
            .frappe
            .has_permission(&self.site, &self.credential, doctype, name)
            .await;
    }
}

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

/// The `Authorization` header or, without one, the `sid` cookie alone.
fn credential(headers: &HeaderMap) -> Option<Credential> {
    if let Some(authorization) = header(headers, AUTHORIZATION) {
        let value = HeaderValue::from_str(authorization).ok()?;
        return Some(Credential {
            name: AUTHORIZATION,
            value,
        });
    }

    // The other cookies are none of Frappe's business here.
    let sid = sid(headers)?;
    let value = HeaderValue::from_str(&format!("sid={sid}")).ok()?;

    return Some(Credential {
        name: COOKIE,
        value,
    });
}

/// The `sid` cookie, as sent: it is hexadecimal, so there is nothing to decode.
fn sid(headers: &HeaderMap) -> Option<&str> {
    for pair in header(headers, COOKIE)?.split(';') {
        if let Some(("sid", value)) = pair.trim().split_once('=') {
            return Some(value).filter(|value| !value.is_empty());
        }
    }

    return None;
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

#[cfg(test)]
mod tests {
    mod connect {
        use std::time::Duration;

        use axum::Router;
        use axum::http::header::COOKIE;
        use axum::http::{HeaderValue, StatusCode};
        use futures_util::{SinkExt, StreamExt};
        use socketioxide::SocketIo;
        use socketioxide::extract::{Extension, SocketRef};
        use socketioxide::handler::ConnectHandler;
        use tokio::net::TcpListener;
        use tokio::sync::mpsc::unbounded_channel;
        use tokio::time::timeout;
        use tokio_tungstenite::connect_async;
        use tokio_tungstenite::tungstenite::Message;
        use tokio_tungstenite::tungstenite::client::IntoClientRequest;

        use super::super::{ServerState, Session, authenticate};
        use crate::testing::{ANA, EMPTY, fake_frappe, fake_redis};

        /// Connects to `/a.localhost` with a `sid` cookie. Returns the packet that
        /// answers the connect and, when it was accepted, the user's name.
        async fn connect(user_info: &'static str) -> (String, Option<String>) {
            let (web, _) = fake_frappe(StatusCode::OK, &[user_info]).await;
            let redis = fake_redis(&[Some("s3cret")]);

            // The test connects by IP, so the site comes from `default_site`.
            let (layer, io) = SocketIo::builder()
                .with_state(ServerState::for_tests(web, redis, Some("a.localhost")))
                .build_layer();

            let (sender, mut users) = unbounded_channel();
            let handler = move |_: SocketRef, Extension(session): Extension<Session>| {
                let sender = sender.clone();
                async move {
                    sender.send(session.identity.user_name).ok();
                }
            };
            io.dyn_ns("/{*site}", handler.with(authenticate))
                .unwrap();

            let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
            let address = listener.local_addr().unwrap();
            tokio::spawn(async move {
                axum::serve(listener, Router::new().layer(layer))
                    .await
                    .unwrap();
            });

            let url = format!("ws://{address}/socket.io/?EIO=4&transport=websocket");
            let mut request = url.into_client_request().unwrap();
            request
                .headers_mut()
                .insert(COOKIE, HeaderValue::from_static("sid=abc"));
            let (mut client, _) = connect_async(request)
                .await
                .expect("websocket connects");
            client
                .send(Message::Text("40/a.localhost,".into()))
                .await
                .unwrap();

            // The Engine.IO open packet comes first; `4x` is a Socket.IO answer.
            let answer = loop {
                let message = timeout(Duration::from_secs(5), client.next())
                    .await
                    .expect("an answer")
                    .expect("an open websocket")
                    .expect("a websocket message");

                if let Message::Text(text) = message
                    && text.starts_with('4')
                {
                    break text.to_string();
                }
            };

            // The connect handler only runs for an accepted socket.
            let user = if answer.starts_with("40") {
                timeout(Duration::from_secs(5), users.recv())
                    .await
                    .expect("a connect handler")
            } else {
                None
            };

            return (answer, user);
        }

        #[tokio::test]
        async fn accepts_the_user_that_frappe_names() {
            let (answer, user) = connect(ANA).await;

            assert!(answer.starts_with("40/a.localhost,"), "{answer}");
            assert_eq!(user.as_deref(), Some("ana"));
        }

        #[tokio::test]
        async fn refuses_a_credential_frappe_does_not_recognize() {
            let (answer, user) = connect(EMPTY).await;

            assert!(answer.contains("Unauthorized"), "{answer}");
            assert_eq!(user, None);
        }
    }

    mod request {
        use axum::http::header::{AUTHORIZATION, COOKIE, HOST, ORIGIN};
        use axum::http::{HeaderMap, HeaderName, HeaderValue};

        use super::super::{SITE_HEADER, credential, hostname, same_origin, site_name};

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

        #[test]
        fn prefers_the_authorization_header() {
            let both = headers(&[(AUTHORIZATION, "token a:b"), (COOKIE, "sid=abc")]);
            let found = credential(&both).expect("a credential");

            assert_eq!(found.name, AUTHORIZATION);
            assert_eq!(found.value, "token a:b");
        }

        #[test]
        fn keeps_only_the_sid_cookie() {
            let cookies = headers(&[(COOKIE, "user_id=ana; sid=abc; system_user=yes")]);
            let found = credential(&cookies).expect("a credential");

            assert_eq!(found.name, COOKIE);
            assert_eq!(found.value, "sid=abc");
        }

        #[test]
        fn has_no_credential_without_sid_or_authorization() {
            assert!(credential(&headers(&[])).is_none());
            assert!(credential(&headers(&[(COOKIE, "user_id=ana; sid=")])).is_none());
        }
    }
}
