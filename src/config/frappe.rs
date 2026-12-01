//! The Frappe configuration layer: the JSON files and the `FRAPPE_*` variables.
//!
//! The Node realtime reads `config.json` and `sites/common_site_config.json`,
//! then applies a few environment overrides. This module mirrors that.

use std::env;
use std::fs;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Deserializer};
use serde_json::{Value, json};

use crate::Result;

/// The bench configuration file.
const CONFIG_FILE: &str = "config.json";

/// The common site configuration file, inside the bench.
const COMMON_FILE: &str = "sites/common_site_config.json";

/// FrappeConfig is what roomcast reads from the Frappe bench.
#[derive(Clone, Debug, Default, Deserialize, PartialEq, Eq)]
pub struct FrappeConfig {
    /// The `socketio_port` key.
    pub socketio_port: Option<u16>,
    /// The `socketio_uds` key.
    pub socketio_uds: Option<PathBuf>,
    /// The `redis_queue` key.
    pub redis_queue: Option<String>,
    /// The `default_site` key.
    pub default_site: Option<String>,
    /// The `webserver_host` key: a host name or a full URL.
    pub webserver_host: Option<String>,
    /// The `webserver_port` key.
    pub webserver_port: Option<u16>,
    /// The `developer_mode` key.
    #[serde(default, deserialize_with = "flag")]
    pub developer_mode: bool,
}

impl FrappeConfig {
    /// Reads the config from path, or from the bench when path is None, and
    /// applies the Frappe environment overrides.
    pub fn load(path: Option<&Path>) -> Result<FrappeConfig> {
        let mut config = match path {
            Some(path) => FrappeConfig::read_from_file(path)?,
            None => FrappeConfig::read_from_bench()?,
        };

        config.apply_env()?;
        config.normalize();

        return Ok(config);
    }

    /// Applies the environment overrides that the Node realtime uses.
    fn apply_env(&mut self) -> Result {
        if let Some(site) = env_value("FRAPPE_SITE") {
            self.default_site = Some(site);
        }

        if let Some(redis) = env_value("FRAPPE_REDIS_QUEUE") {
            self.redis_queue = Some(redis);
        }

        if let Some(port) = env_value("FRAPPE_SOCKETIO_PORT") {
            let port = port
                .parse()
                .map_err(|_| format!("invalid FRAPPE_SOCKETIO_PORT: {port}"))?;
            self.socketio_port = Some(port);
        }

        if let Some(uds) = env_value("FRAPPE_SOCKETIO_UDS") {
            self.socketio_uds = Some(PathBuf::from(uds));
        }

        return Ok(());
    }

    /// Drops the empty values, as the Node `get_conf` only copies truthy ones.
    fn normalize(&mut self) {
        self.socketio_port = self.socketio_port.filter(|port| *port != 0);

        self.socketio_uds = self
            .socketio_uds
            .take()
            .filter(|path| !path.as_os_str().is_empty());

        self.redis_queue = self
            .redis_queue
            .take()
            .filter(|value| !value.is_empty());

        self.default_site = self
            .default_site
            .take()
            .filter(|value| !value.is_empty());

        self.webserver_host = self
            .webserver_host
            .take()
            .filter(|value| !value.is_empty());

        self.webserver_port = self.webserver_port.filter(|port| *port != 0);
    }

    /// Reads and normalizes one JSON file.
    fn read_from_file(path: &Path) -> Result<FrappeConfig> {
        let text = fs::read_to_string(path)
            .map_err(|err| format!("cannot read {}: {err}", path.display()))?;

        let mut config: FrappeConfig = serde_json::from_str(&text)
            .map_err(|err| format!("invalid JSON in {}: {err}", path.display()))?;

        config.normalize();

        return Ok(config);
    }

    /// Reads config.json and sites/common_site_config.json, in that order.
    fn read_from_bench() -> Result<FrappeConfig> {
        let bench = bench_path()?;
        let mut config = FrappeConfig::default();

        config.merge_from_file(&bench.join(CONFIG_FILE))?;
        config.merge_from_file(&bench.join(COMMON_FILE))?;

        return Ok(config);
    }

    /// Merges one file into self when the file exists.
    fn merge_from_file(&mut self, path: &Path) -> Result {
        if path.exists() {
            self.merge_from_config(FrappeConfig::read_from_file(path)?);
        }

        return Ok(());
    }

    /// Merges other into self; only its present values win.
    fn merge_from_config(&mut self, other: FrappeConfig) {
        if other.socketio_port.is_some() {
            self.socketio_port = other.socketio_port;
        }

        if let Some(uds) = other.socketio_uds {
            self.socketio_uds = Some(uds);
        }

        if let Some(redis) = other.redis_queue {
            self.redis_queue = Some(redis);
        }

        if let Some(site) = other.default_site {
            self.default_site = Some(site);
        }

        if let Some(host) = other.webserver_host {
            self.webserver_host = Some(host);
        }

        if other.webserver_port.is_some() {
            self.webserver_port = other.webserver_port;
        }

        if other.developer_mode {
            self.developer_mode = true;
        }
    }
}

/// Frappe writes flags as 0 or 1; a hand-edited file may use true or false.
fn flag<'de, D>(deserializer: D) -> std::result::Result<bool, D::Error>
where
    D: Deserializer<'de>,
{
    let value = Value::deserialize(deserializer)?;

    return Ok(value == json!(1) || value == json!(true));
}

/// Reads the bench root: FRAPPE_BENCH_ROOT or the current directory.
fn bench_path() -> Result<PathBuf> {
    match env::var_os("FRAPPE_BENCH_ROOT").filter(|value| !value.is_empty()) {
        Some(root) => return Ok(PathBuf::from(root)),
        None => return Ok(env::current_dir()?),
    }
}

/// Reads an environment variable; an empty value is treated as unset.
fn env_value(name: &str) -> Option<String> {
    env::var(name)
        .ok()
        .filter(|value| !value.is_empty())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;
    use tempfile::TempDir;

    #[test]
    fn reads_the_keys() {
        let dir = TempDir::new().unwrap();
        let path = dir.path().join("common_site_config.json");
        fs::write(
            &path,
            r#"{
                "socketio_port": 9001,
                "socketio_uds": "/tmp/roomcast.sock",
                "redis_queue": "redis://127.0.0.1:11001",
                "default_site": "a.localhost",
                "webserver_port": 8001
            }"#,
        )
        .unwrap();

        let config = FrappeConfig::read_from_file(&path).unwrap();

        assert_eq!(config.socketio_port, Some(9001));
        assert_eq!(
            config.socketio_uds,
            Some(PathBuf::from("/tmp/roomcast.sock"))
        );
        assert_eq!(
            config.redis_queue.as_deref(),
            Some("redis://127.0.0.1:11001")
        );
        assert_eq!(config.default_site.as_deref(), Some("a.localhost"));
        assert_eq!(config.webserver_port, Some(8001));
    }

    #[test]
    fn ignores_empty_values() {
        let dir = TempDir::new().unwrap();
        let path = dir.path().join("config.json");
        fs::write(
            &path,
            r#"{
                "socketio_port": 0,
                "socketio_uds": "",
                "redis_queue": "",
                "default_site": ""
            }"#,
        )
        .unwrap();

        let config = FrappeConfig::read_from_file(&path).unwrap();

        assert_eq!(config, FrappeConfig::default());
    }

    #[test]
    fn reads_developer_mode_as_a_number_or_a_boolean() {
        let read = |text: &str| {
            return serde_json::from_str::<FrappeConfig>(text)
                .unwrap()
                .developer_mode;
        };

        assert!(read(r#"{"developer_mode": 1}"#));
        assert!(read(r#"{"developer_mode": true}"#));
        assert!(!read(r#"{"developer_mode": 0}"#));
        assert!(!read(r#"{"developer_mode": false}"#));
        assert!(!read("{}"));
    }

    #[test]
    fn merges_later_values() {
        let mut config = FrappeConfig {
            socketio_port: Some(9001),
            redis_queue: Some("redis://old".to_string()),
            ..FrappeConfig::default()
        };
        config.merge_from_config(FrappeConfig {
            socketio_port: Some(9002),
            ..FrappeConfig::default()
        });

        assert_eq!(config.socketio_port, Some(9002));
        assert_eq!(config.redis_queue.as_deref(), Some("redis://old"));
    }
}
