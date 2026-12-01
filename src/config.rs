//! The configuration of the roomcast server.

mod frappe;

use axum_unified_listener::Address;
use serde::Serialize;

pub use self::frappe::FrappeConfig;

use crate::{Args, Result};

/// The default Socket.IO port, as Frappe's realtime uses.
pub const DEFAULT_PORT: u16 = 9000;

/// The default Redis URL.
pub const DEFAULT_REDIS: &str = "redis://127.0.0.1:11311";

/// The Frappe web server when the bench does not say otherwise.
const DEFAULT_WEB_HOST: &str = "127.0.0.1";
const DEFAULT_WEB_PORT: u16 = 8000;

/// Config is what the roomcast server needs to run.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Config {
    /// Where the server listens: `IP:port`, `host:port` or `unix:/path`.
    pub listen: String,
    /// The Redis URL, for the events and the auth secret.
    pub redis: String,
    /// The default site for localhost connections.
    pub site: Option<String>,
    /// The base URL of the Frappe web server; only the Frappe files set it.
    pub webserver_url: String,
    /// Whether the bench is in developer mode; only the Frappe files set it.
    pub developer_mode: bool,
}

impl Default for Config {
    fn default() -> Self {
        Config {
            listen: format!("0.0.0.0:{DEFAULT_PORT}"),
            redis: DEFAULT_REDIS.to_string(),
            site: None,
            webserver_url: format!("http://{DEFAULT_WEB_HOST}:{DEFAULT_WEB_PORT}"),
            developer_mode: false,
        }
    }
}

impl Config {
    /// Builds the config from the Frappe layer; the command line overrides it.
    pub fn from_frappe(frappe: FrappeConfig) -> Config {
        let mut config = Config::default();

        if let Some(uds) = frappe.socketio_uds {
            config.listen = format!("unix:{}", uds.display());
        } else if let Some(port) = frappe.socketio_port {
            config.listen = format!("0.0.0.0:{port}");
        }

        if let Some(redis) = frappe.redis_queue {
            config.redis = redis;
        }

        if let Some(site) = frappe.default_site {
            config.site = Some(site);
        }

        config.webserver_url = webserver_url(frappe.webserver_host, frappe.webserver_port);
        config.developer_mode = frappe.developer_mode;

        return config;
    }

    /// Applies the command-line overrides to the config.
    pub(crate) fn from_args(args: &Args, mut config: Config) -> Result<Config> {
        if let Some(listen) = &args.listen {
            let address = listen.parse::<Address>().map_err(|err| {
                std::io::Error::new(
                    std::io::ErrorKind::InvalidInput,
                    format!("invalid --listen: {err}"),
                )
            })?;

            config.listen = address.to_string();
        }

        if !args.redis.is_empty() {
            config.redis = args.redis.clone();
        }

        if let Some(site) = &args.site {
            config.site = Some(site.clone());
        }

        return Ok(config);
    }
}

/// Builds the web server's base URL as Frappe's Python realtime does. It never
/// comes from the browser's headers: the auth secret is sent to this address.
fn webserver_url(host: Option<String>, port: Option<u16>) -> String {
    let host = host.unwrap_or_else(|| DEFAULT_WEB_HOST.to_string());

    // A full URL keeps its scheme's own port; a bare host gets Frappe's.
    let (scheme, address, port) = match host.split_once("://") {
        Some((scheme, address)) => (scheme, address, port),
        None => ("http", host.as_str(), port.or(Some(DEFAULT_WEB_PORT))),
    };

    // Request paths are appended later, so any path in the setting is dropped.
    let address = address.split('/').next().unwrap_or_default();

    // A port written in the host wins over `webserver_port`.
    let has_port = address
        .rsplit_once(':')
        .is_some_and(|(_, port)| port.parse::<u16>().is_ok());

    if !has_port && let Some(port) = port {
        return format!("{scheme}://{address}:{port}");
    }

    return format!("{scheme}://{address}");
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;

    #[test]
    fn defaults_to_tcp() {
        let config = Config::default();

        assert_eq!(config.listen, "0.0.0.0:9000");
        assert_eq!(config.redis, DEFAULT_REDIS);
        assert_eq!(config.site, None);
    }

    #[test]
    fn frappe_uds_wins_over_port() {
        let config = Config::from_frappe(FrappeConfig {
            socketio_port: Some(9001),
            socketio_uds: Some(PathBuf::from("/tmp/roomcast.sock")),
            redis_queue: Some("redis://127.0.0.1:11001".to_string()),
            default_site: Some("a.localhost".to_string()),
            webserver_host: Some("web.internal".to_string()),
            webserver_port: Some(8001),
            developer_mode: true,
        });

        assert_eq!(config.listen, "unix:/tmp/roomcast.sock");
        assert_eq!(config.redis, "redis://127.0.0.1:11001");
        assert_eq!(config.site.as_deref(), Some("a.localhost"));
        assert_eq!(config.webserver_url, "http://web.internal:8001");
        assert!(config.developer_mode);
    }

    #[test]
    fn frappe_port_builds_the_tcp_listen() {
        let config = Config::from_frappe(FrappeConfig {
            socketio_port: Some(9001),
            ..FrappeConfig::default()
        });

        assert_eq!(config.listen, "0.0.0.0:9001");
        assert_eq!(config.redis, DEFAULT_REDIS);
    }

    #[test]
    fn builds_the_webserver_url() {
        let url = |host: Option<&str>, port| webserver_url(host.map(str::to_string), port);

        assert_eq!(url(None, None), "http://127.0.0.1:8000");
        assert_eq!(url(None, Some(8001)), "http://127.0.0.1:8001");
        assert_eq!(url(Some("web"), None), "http://web:8000");
        assert_eq!(url(Some("web:81"), Some(8001)), "http://web:81");
        assert_eq!(url(Some("https://web"), None), "https://web");
        assert_eq!(url(Some("https://web/"), Some(8443)), "https://web:8443");
        assert_eq!(url(Some("[::1]"), None), "http://[::1]:8000");
    }
}
