//! The Frappe web server: what roomcast asks it, and how.

use std::time::Duration;

use axum::http::{HeaderName, HeaderValue};
use reqwest::Client;
use serde::Deserialize;
use serde::de::DeserializeOwned;
use tracing::warn;

use super::redis::Redis;
use crate::Result;

/// The Redis key of the secret Frappe shares with its realtime server.
const SECRET_KEY: &str = "socketio_auth_secret";

/// The header that carries the secret.
const SECRET_HEADER: &str = "x-frappe-socket-secret";

/// The header that says which site a request is for.
pub(super) const SITE_HEADER: HeaderName = HeaderName::from_static("x-frappe-site-name");

/// The method that says who a credential belongs to.
const USER_INFO_PATH: &str = "/api/method/frappe.realtime.get_user_info";

/// The method that says whether a credential may read a document or a doctype.
const HAS_PERMISSION_PATH: &str = "/api/method/frappe.realtime.has_permission";

/// How long one call may take, as in the Python realtime.
const TIMEOUT: Duration = Duration::from_secs(10);

/// What proves who the client is: the one header repeated to Frappe.
#[derive(Clone)]
pub(in crate::server) struct Credential {
    pub(in crate::server) name: HeaderName,
    pub(in crate::server) value: HeaderValue,
}

/// Who Frappe says a credential belongs to.
#[derive(Clone, Debug, Default, Deserialize)]
#[serde(default)]
pub(in crate::server) struct Identity {
    #[serde(rename = "user")]
    pub(in crate::server) user_name: String,
    pub(in crate::server) user_type: String,
    pub(in crate::server) installed_apps: Vec<String>,
}

/// The Frappe web server, as the realtime server sees it.
#[derive(Clone)]
pub(in crate::server) struct Frappe {
    http: Client,
    url: String,
    redis: Redis,
}

impl Frappe {
    /// Prepares the calls to the web server at `url`. The secret is read from
    /// `redis`.
    pub(in crate::server) fn new(url: &str, redis: Redis) -> reqwest::Result<Frappe> {
        // No cookies, so one user's session cannot leak into another's call. No
        // proxy either: the secret must not leave through one named in the
        // environment.
        //
        // Connections are not kept for reuse: Frappe's development server closes
        // each one after answering, and sending on a closed one fails.
        let http = Client::builder()
            .timeout(TIMEOUT)
            .no_proxy()
            .pool_max_idle_per_host(0)
            .build()?;

        return Ok(Frappe {
            http,
            url: url.to_string(),
            redis,
        });
    }

    /// Asks Frappe who owns the credential; `None` refuses the connection.
    pub(in crate::server) async fn get_user_info(
        &self,
        site: &str,
        credential: &Credential,
    ) -> Option<Identity> {
        let mut identity: Identity = self
            .get(USER_INFO_PATH, &[], site, credential)
            .await
            .inspect_err(|err| warn!("cannot authenticate with Frappe: {err:?}"))
            .ok()?;

        // Frappe's own realtime servers ask again when the session is not ready
        // yet: no user at all, or a logged-in user without installed apps.
        let lacks_apps = identity.user_name != "Guest" && identity.installed_apps.is_empty();
        if identity.user_name.is_empty() || lacks_apps {
            identity = self
                .get(USER_INFO_PATH, &[], site, credential)
                .await
                .inspect_err(|err| warn!("cannot authenticate with Frappe: {err:?}"))
                .ok()?;
        }

        // Frappe answers `{}` to a wrong secret or an invalid session.
        return Some(identity).filter(|identity| !identity.user_name.is_empty());
    }

    /// Asks Frappe whether the credential may read a doctype, or one document
    /// of it when `name` is given. The error says why not: Frappe answers a
    /// refusal with an error status.
    pub(in crate::server) async fn has_permission(
        &self,
        site: &str,
        credential: &Credential,
        doctype: &str,
        name: Option<&str>,
    ) -> Result {
        let query = [("doctype", doctype), ("name", name.unwrap_or_default())];
        let allowed: bool = self
            .get(HAS_PERMISSION_PATH, &query, site, credential)
            .await?;

        if !allowed {
            return Err("Frappe does not allow it".into());
        }

        return Ok(());
    }

    /// One GET call on behalf of a client; returns what Frappe put in `message`.
    async fn get<T: DeserializeOwned + Default>(
        &self,
        path: &str,
        query: &[(&str, &str)],
        site: &str,
        credential: &Credential,
    ) -> Result<T> {
        // Frappe wraps what a method returns in `message`. The parameter is this
        // struct's own, not the function's.
        #[derive(Deserialize)]
        struct FrappeReply<M> {
            #[serde(default)]
            message: M,
        }

        // Read on every call: Frappe creates the secret when first asked.
        let secret = self.redis.get(SECRET_KEY).await?;

        let mut request = self
            .http
            .get(format!("{}{path}", self.url))
            .query(query)
            .header(credential.name.clone(), credential.value.clone())
            .header(SITE_HEADER, site);

        if let Some(secret) = secret {
            request = request.header(SECRET_HEADER, secret);
        }

        let reply: FrappeReply<T> = request
            .send()
            .await?
            .error_for_status()?
            .json()
            .await?;

        return Ok(reply.message);
    }
}

#[cfg(test)]
mod tests {
    use axum::http::header::COOKIE;
    use axum::http::{HeaderValue, StatusCode};

    use super::{Credential, Frappe, Identity, Redis};
    use crate::testing::{ALLOWED, ANA, EMPTY, fake_frappe, fake_redis};

    /// Runs `get_user_info` for the cookie `sid=abc` on `a.localhost`.
    async fn authenticate(webserver_url: String, redis_url: String) -> Option<Identity> {
        let frappe = Frappe::new(&webserver_url, Redis::new(&redis_url).unwrap()).unwrap();
        let credential = Credential {
            name: COOKIE,
            value: HeaderValue::from_static("sid=abc"),
        };

        return frappe
            .get_user_info("a.localhost", &credential)
            .await;
    }

    #[tokio::test]
    async fn sends_the_credential_the_site_and_the_secret() {
        let (web, calls) = fake_frappe(StatusCode::OK, &[ANA]).await;

        let info = authenticate(web, fake_redis(&[Some("s3cret")]))
            .await
            .expect("a user");

        assert_eq!(info.user_name, "ana");
        assert_eq!(info.user_type, "System User");
        assert_eq!(info.installed_apps, ["frappe"]);

        let calls = calls.lock().unwrap();
        assert_eq!(calls.len(), 1);
        assert_eq!(calls[0].headers["cookie"], "sid=abc");
        assert_eq!(calls[0].headers["x-frappe-site-name"], "a.localhost");
        assert_eq!(calls[0].headers["x-frappe-socket-secret"], "s3cret");
    }

    #[tokio::test]
    async fn reads_the_secret_again_after_an_empty_answer() {
        let (web, calls) = fake_frappe(StatusCode::OK, &[EMPTY, ANA]).await;

        let info = authenticate(web, fake_redis(&[None, Some("s3cret")])).await;

        assert!(info.is_some());
        let calls = calls.lock().unwrap();
        assert!(
            !calls[0]
                .headers
                .contains_key("x-frappe-socket-secret")
        );
        assert_eq!(calls[1].headers["x-frappe-socket-secret"], "s3cret");
    }

    #[tokio::test]
    async fn refuses_after_two_empty_answers() {
        let (web, calls) = fake_frappe(StatusCode::OK, &[EMPTY]).await;

        let info = authenticate(web, fake_redis(&[Some("s3cret")])).await;

        assert!(info.is_none());
        assert_eq!(calls.lock().unwrap().len(), 2);
    }

    #[tokio::test]
    async fn asks_twice_for_a_user_without_apps_and_accepts_it() {
        let body = r#"{"message": {"user": "ana", "installed_apps": []}}"#;
        let (web, calls) = fake_frappe(StatusCode::OK, &[body]).await;

        let info = authenticate(web, fake_redis(&[Some("s3cret")])).await;

        assert!(info.is_some());
        assert_eq!(calls.lock().unwrap().len(), 2);
    }

    #[tokio::test]
    async fn asks_once_for_a_guest_without_apps() {
        let body = r#"{"message": {"user": "Guest"}}"#;
        let (web, calls) = fake_frappe(StatusCode::OK, &[body]).await;

        let info = authenticate(web, fake_redis(&[Some("s3cret")])).await;

        assert!(info.is_some());
        assert_eq!(calls.lock().unwrap().len(), 1);
    }

    #[tokio::test]
    async fn refuses_when_frappe_answers_an_error() {
        let (web, _) = fake_frappe(StatusCode::FORBIDDEN, &[ANA]).await;

        let info = authenticate(web, fake_redis(&[Some("s3cret")])).await;

        assert!(info.is_none());
    }

    /// Asks `has_permission` for the cookie `sid=abc` on `a.localhost`.
    async fn ask(webserver_url: String, redis_url: String, name: Option<&str>) -> crate::Result {
        let frappe = Frappe::new(&webserver_url, Redis::new(&redis_url).unwrap()).unwrap();
        let credential = Credential {
            name: COOKIE,
            value: HeaderValue::from_static("sid=abc"),
        };

        return frappe
            .has_permission("a.localhost", &credential, "ToDo", name)
            .await;
    }

    #[tokio::test]
    async fn asks_whether_the_user_may_read_a_doctype() {
        let (web, calls) = fake_frappe(StatusCode::OK, &[ALLOWED]).await;

        ask(web, fake_redis(&[Some("s3cret")]), None)
            .await
            .expect("allowed");

        let calls = calls.lock().unwrap();
        assert_eq!(calls.len(), 1);
        assert_eq!(
            calls[0].uri.path(),
            "/api/method/frappe.realtime.has_permission"
        );
        assert_eq!(calls[0].uri.query(), Some("doctype=ToDo&name="));
        assert_eq!(calls[0].headers["cookie"], "sid=abc");
        assert_eq!(calls[0].headers["x-frappe-site-name"], "a.localhost");
        assert_eq!(calls[0].headers["x-frappe-socket-secret"], "s3cret");
    }

    #[tokio::test]
    async fn asks_about_one_document_with_its_name_encoded() {
        let (web, calls) = fake_frappe(StatusCode::OK, &[ALLOWED]).await;

        ask(web, fake_redis(&[None]), Some("A&B"))
            .await
            .expect("allowed");

        let calls = calls.lock().unwrap();
        assert_eq!(calls[0].uri.query(), Some("doctype=ToDo&name=A%26B"));
    }

    #[tokio::test]
    async fn refuses_when_frappe_answers_with_an_error() {
        let (web, _) = fake_frappe(StatusCode::FORBIDDEN, &["{}"]).await;

        let answer = ask(web, fake_redis(&[None]), Some("abc")).await;

        assert!(answer.is_err());
    }

    #[tokio::test]
    async fn refuses_when_frappe_says_no() {
        let (web, _) = fake_frappe(StatusCode::OK, &[r#"{"message": false}"#]).await;

        let answer = ask(web, fake_redis(&[None]), None).await;

        assert!(answer.is_err());
    }
}
