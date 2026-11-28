//! The Redis connection used by authentication and events.

use std::path::PathBuf;

use redis::aio::{ConnectionManager, ConnectionManagerConfig, PubSub};
use redis::{AsyncCommands, Client, ConnectionAddr};

use crate::Result;

/// Redis is the connection used by the server for commands and pub/sub.
#[derive(Clone)]
#[expect(
    dead_code,
    reason = "auth and events use this layer in the next slices"
)]
pub(super) struct Redis {
    client: Client,
    commands: ConnectionManager,
}

#[expect(
    dead_code,
    reason = "auth and events use this layer in the next slices"
)]
impl Redis {
    /// Opens the client without connecting; must run inside a Tokio runtime.
    pub(super) fn new(url: &str) -> Result<Redis> {
        let client = open_client(url)?;
        let commands = ConnectionManager::new_lazy_with_config(
            client.clone(),
            ConnectionManagerConfig::new(),
        )?;

        return Ok(Redis { client, commands });
    }

    /// Reads a string key.
    pub(super) async fn get(&self, key: &str) -> Result<Option<String>> {
        let mut commands = self.commands.clone();
        let value: Option<String> = commands.get(key).await?;

        return Ok(value);
    }

    /// Publishes a message to a channel.
    pub(super) async fn publish(&self, channel: &str, message: &str) -> Result {
        let mut commands = self.commands.clone();
        let _: i64 = commands.publish(channel, message).await?;

        return Ok(());
    }

    /// Subscribes to a channel; the caller owns the returned stream.
    pub(super) async fn subscribe(&self, channel: &str) -> Result<PubSub> {
        let mut pubsub = self.client.get_async_pubsub().await?;
        pubsub.subscribe(channel).await?;

        return Ok(pubsub);
    }
}

/// Opens a client for `redis://` or `unix://`; `rediss://` needs a TLS feature.
fn open_client(url: &str) -> Result<Client> {
    if let Some(path) = url.strip_prefix("unix://") {
        if path.is_empty() {
            return Err("missing Redis Unix socket path"
                .to_string()
                .into());
        }

        return Ok(Client::open(ConnectionAddr::Unix(PathBuf::from(path)))?);
    }

    return Ok(Client::open(url)?);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn opens_redis_and_unix_urls() {
        assert!(Redis::new("redis://127.0.0.1:11311").is_ok());
        assert!(Redis::new("unix:///tmp/roomcast-redis.sock").is_ok());
        assert!(Redis::new("unix://").is_err());
    }
}
