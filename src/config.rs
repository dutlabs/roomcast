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

/// Config is what the roomcast server needs to run.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Config {
    /// Where the server listens: `IP:port`, `host:port` or `unix:/path`.
    pub listen: String,
    /// The Redis URL, for the events and the auth secret.
    pub redis: String,
    /// The default site for localhost connections.
    pub site: Option<String>,
    /// Whether the bench is in developer mode; only the Frappe files set it.
    pub developer_mode: bool,
}

impl Default for Config {
    fn default() -> Self {
        Config {
            listen: format!("0.0.0.0:{DEFAULT_PORT}"),
            redis: DEFAULT_REDIS.to_string(),
            site: None,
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
            developer_mode: true,
        });

        assert_eq!(config.listen, "unix:/tmp/roomcast.sock");
        assert_eq!(config.redis, "redis://127.0.0.1:11001");
        assert_eq!(config.site.as_deref(), Some("a.localhost"));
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
}
