//! What authentication reads from the browser's request: the site and the origin.

use axum::http::header::{HOST, ORIGIN};
use axum::http::{HeaderMap, HeaderName, Uri};

/// The header a proxy uses to say which site the request is for.
const SITE_HEADER: HeaderName = HeaderName::from_static("x-frappe-site-name");

/// The site the client is asking for, in Frappe's order of precedence.
pub(super) fn site_name(headers: &HeaderMap, default_site: Option<&str>) -> Option<String> {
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
pub(super) fn same_origin(headers: &HeaderMap) -> bool {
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

#[cfg(test)]
mod tests {
    use axum::http::header::{HOST, ORIGIN};
    use axum::http::{HeaderMap, HeaderName, HeaderValue};

    use super::{SITE_HEADER, hostname, same_origin, site_name};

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
