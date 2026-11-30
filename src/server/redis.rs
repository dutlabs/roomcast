//! The Redis connection used by authentication and events.

use redis::aio::{ConnectionManager, ConnectionManagerConfig, PubSub};
use redis::{AsyncCommands, Client};

use crate::Result;

/// Redis is the connection used by the server for commands and pub/sub.
#[derive(Clone)]
pub(super) struct Redis {
    client: Client,
    #[expect(dead_code, reason = "only get and publish read it, both still unused")]
    commands: ConnectionManager,
}

impl Redis {
    /// Opens the client without connecting; must run inside a Tokio runtime.
    /// URLs are parsed by redis-rs; `unix:///path` is supported.
    pub(super) fn new(url: &str) -> Result<Redis> {
        let client = Client::open(url)?;
        let commands = ConnectionManager::new_lazy_with_config(
            client.clone(),
            ConnectionManagerConfig::new(),
        )?;

        return Ok(Redis { client, commands });
    }

    /// Reads a string key.
    #[expect(dead_code, reason = "authentication will read the socket.io secret")]
    pub(super) async fn get(&self, key: &str) -> Result<Option<String>> {
        let mut commands = self.commands.clone();
        let value: Option<String> = commands.get(key).await?;

        return Ok(value);
    }

    /// Publishes a message to a channel.
    #[expect(dead_code, reason = "open_in_editor will publish with it")]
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

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn opens_redis_and_unix_urls() {
        assert!(Redis::new("redis://127.0.0.1:11311").is_ok());
        assert!(Redis::new("unix:///tmp/roomcast-redis.sock").is_ok());
        assert!(Redis::new("unix:///tmp/roomcast-redis.sock?db=1").is_ok());
        assert!(Redis::new("unix://").is_err());
    }
}
