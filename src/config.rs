//! The configuration of the roomcast server.

use std::fmt;
use std::net::{IpAddr, Ipv4Addr, SocketAddr, ToSocketAddrs};
use std::path::PathBuf;
use std::str::FromStr;

use serde::{Serialize, Serializer};

use crate::frappe::FrappeConfig;

/// The default Socket.IO port, as Frappe's realtime uses.
pub const DEFAULT_PORT: u16 = 9000;

/// The default Redis URL.
pub const DEFAULT_REDIS: &str = "redis://127.0.0.1:11311";

/// Endpoint is where the server listens: a TCP address or a Unix socket.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Endpoint {
    /// A TCP address.
    Tcp(SocketAddr),
    /// A Unix socket.
    Uds(PathBuf),
}

impl Endpoint {
    /// Listens on all interfaces at this port.
    fn tcp(port: u16) -> Endpoint {
        let ip = IpAddr::V4(Ipv4Addr::UNSPECIFIED);
        return Endpoint::Tcp(SocketAddr::new(ip, port));
    }
}

impl fmt::Display for Endpoint {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Endpoint::Tcp(addr) => return write!(f, "{addr}"),
            Endpoint::Uds(path) => return write!(f, "unix:{}", path.display()),
        }
    }
}

impl Serialize for Endpoint {
    fn serialize<S>(&self, serializer: S) -> Result<S::Ok, S::Error>
    where
        S: Serializer,
    {
        return serializer.serialize_str(&self.to_string());
    }
}

impl FromStr for Endpoint {
    type Err = String;

    /// Parses `IP:port`, `host:port` or `unix:/path`. A host is resolved,
    /// preferring IPv4 as Frappe's Node does.
    fn from_str(value: &str) -> Result<Self, Self::Err> {
        if let Some(path) = value.strip_prefix("unix:") {
            if path.is_empty() {
                return Err("missing Unix socket path".to_string());
            }

            return Ok(Endpoint::Uds(PathBuf::from(path)));
        }

        let addrs: Vec<SocketAddr> = value
            .to_socket_addrs()
            .map_err(|err| format!("cannot resolve {value}: {err}"))?
            .collect();

        let addr = addrs
            .iter()
            .find(|addr| addr.is_ipv4())
            .or_else(|| addrs.first())
            .copied()
            .ok_or_else(|| format!("{value} did not resolve to an address"))?;

        return Ok(Endpoint::Tcp(addr));
    }
}

impl cli::Param for Endpoint {
    const REQUIRED: bool = true;

    fn arg(arg: cli::clap::Arg) -> cli::clap::Arg {
        arg.value_parser(cli::clap::builder::ValueParser::new(Endpoint::from_str))
    }

    fn get(matches: &cli::clap::ArgMatches, id: &str) -> Self {
        matches
            .get_one::<Endpoint>(id)
            .cloned()
            .expect("a required Endpoint argument is present")
    }
}

/// Config is what the roomcast server needs to run.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Config {
    /// Where the server listens.
    pub listen: Endpoint,
    /// The Redis URL, for the events and the auth secret.
    pub redis: String,
    /// The default site for localhost connections.
    pub site: Option<String>,
}

impl Default for Config {
    fn default() -> Self {
        Config {
            listen: Endpoint::tcp(DEFAULT_PORT),
            redis: DEFAULT_REDIS.to_string(),
            site: None,
        }
    }
}

impl Config {
    /// Builds the config from the Frappe layer; the command line overrides it.
    pub fn from_frappe(frappe: FrappeConfig) -> Config {
        let mut config = Config::default();

        if let Some(uds) = frappe.socketio_uds {
            config.listen = Endpoint::Uds(uds);
        } else if let Some(port) = frappe.socketio_port {
            config.listen = Endpoint::tcp(port);
        }

        if let Some(redis) = frappe.redis_queue {
            config.redis = redis;
        }

        if let Some(site) = frappe.default_site {
            config.site = Some(site);
        }

        return config;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;

    #[test]
    fn defaults_to_tcp() {
        let config = Config::default();

        assert_eq!(
            config.listen,
            Endpoint::Tcp(SocketAddr::from(([0, 0, 0, 0], DEFAULT_PORT)))
        );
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
        });

        assert_eq!(
            config.listen,
            Endpoint::Uds(PathBuf::from("/tmp/roomcast.sock"))
        );
        assert_eq!(config.redis, "redis://127.0.0.1:11001");
        assert_eq!(config.site.as_deref(), Some("a.localhost"));
    }

    #[test]
    fn frappe_port_builds_the_tcp_listen() {
        let config = Config::from_frappe(FrappeConfig {
            socketio_port: Some(9001),
            ..FrappeConfig::default()
        });

        assert_eq!(
            config.listen,
            Endpoint::Tcp(SocketAddr::from(([0, 0, 0, 0], 9001)))
        );
        assert_eq!(config.redis, DEFAULT_REDIS);
    }

    #[test]
    fn parses_tcp_listen() {
        let listen: Endpoint = "0.0.0.0:9000".parse().unwrap();

        assert_eq!(
            listen,
            Endpoint::Tcp(SocketAddr::from(([0, 0, 0, 0], 9000)))
        );
    }

    #[test]
    fn parses_host_listen() {
        let listen: Endpoint = "localhost:9000".parse().unwrap();

        match listen {
            Endpoint::Tcp(addr) => assert_eq!(addr.port(), 9000),
            Endpoint::Uds(_) => panic!("expected a TCP address"),
        }
    }

    #[test]
    fn parses_unix_listen() {
        let listen: Endpoint = "unix:/tmp/roomcast.sock".parse().unwrap();

        assert_eq!(listen, Endpoint::Uds(PathBuf::from("/tmp/roomcast.sock")));
    }

    #[test]
    fn formats_the_listen_as_the_cli_form() {
        let tcp: Endpoint = "0.0.0.0:9000".parse().unwrap();
        assert_eq!(tcp.to_string(), "0.0.0.0:9000");

        let uds: Endpoint = "unix:/tmp/roomcast.sock".parse().unwrap();
        assert_eq!(uds.to_string(), "unix:/tmp/roomcast.sock");
    }

    #[test]
    fn rejects_an_empty_unix_listen() {
        assert!("unix:".parse::<Endpoint>().is_err());
    }

    #[test]
    fn rejects_an_invalid_listen() {
        assert!("not-an-address".parse::<Endpoint>().is_err());
    }
}
