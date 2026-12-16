//! The bridge from Redis to Socket.IO: what Frappe publishes reaches the sockets.

use std::pin::pin;
use std::time::Duration;

use futures_util::StreamExt;
use redis::aio::PubSub;
use serde::Deserialize;
use serde_json::Value;
use socketioxide::SocketIo;
use tokio::task::JoinHandle;
use tokio::time::sleep;
use tracing::{debug, info, warn};

use super::redis::Redis;

/// The channel Frappe's `publish_realtime` writes to.
const EVENTS_CHANNEL: &str = "events";

/// The wait before subscribing again.
const RETRY_DELAY: Duration = Duration::from_secs(1);

/// One message: `{ "namespace", "room", "event", "message" }`.
#[derive(Debug, Deserialize)]
struct Event {
    namespace: Option<String>,
    room: Option<String>,
    event: String,
    #[serde(default)]
    message: Value,
}

/// Runs the bridge in the background; abort the handle to stop it.
pub(super) fn run(redis: Redis, io: SocketIo) -> JoinHandle<()> {
    return tokio::spawn(async move {
        // `listen` returns only when the subscription fails or drops; then we
        // wait a moment and subscribe again, for as long as the server runs.
        loop {
            listen(&redis, &io).await;
            sleep(RETRY_DELAY).await;
        }
    });
}

/// Listens for Redis events and delivers them to Socket.IO.
async fn listen(redis: &Redis, io: &SocketIo) {
    let pubsub = match redis.subscribe(EVENTS_CHANNEL).await {
        Ok(pubsub) => pubsub,
        Err(err) => {
            warn!("cannot subscribe to Redis events: {err}");
            return;
        }
    };
    info!("subscribed to Redis events");

    pump(io, EVENTS_CHANNEL, pubsub).await;

    warn!("lost the Redis events subscription");
}

/// Listen for Flow Redis events and deliver them to Socket.IO.
pub async fn listen_flow(
    redis: &Redis,
    io: SocketIo,
    channel: String,
) -> crate::Result<tokio::task::JoinHandle<()>> {
    let pubsub = redis.subscribe(&channel).await?;
    info!("subscribed to flow channel {channel}");

    Ok(tokio::spawn(async move {
        pump(&io, &channel, pubsub).await;
    }))
}

async fn pump(io: &SocketIo, channel: &str, pubsub: PubSub) {
    let mut messages = pin!(pubsub.into_on_message());
    while let Some(message) = messages.next().await {
        match serde_json::from_slice(message.get_payload_bytes()) {
            Ok(event) => deliver(io, event).await,
            Err(err) => warn!("ignoring a malformed event: {err}"),
        }
    }
    warn!("lost the Redis subscription for {channel}");
}

/// Emits to every site when there is no room, or else to a room of one site.
async fn deliver(io: &SocketIo, event: Event) {
    debug!(
        "event {}: namespace {:?}, room {:?}",
        event.event, event.namespace, event.room
    );

    // A missing room and an empty one mean the same.
    let room = event.room.as_deref().unwrap_or_default();

    if room.is_empty() {
        emit_to_all_sites(io, &event).await;
    } else {
        emit_to_room(io, room, &event).await;
    }
}

/// Events without a room are for every site, as build events are.
async fn emit_to_all_sites(io: &SocketIo, event: &Event) {
    for namespace in io.nsps() {
        namespace
            .emit(&event.event, &event.message)
            .await
            .ok();
    }
}

async fn emit_to_room(io: &SocketIo, room: &str, event: &Event) {
    let Some(site) = &event.namespace else {
        warn!("ignoring a room event without a namespace: {}", event.event);
        return;
    };

    // A site nobody connected to has no namespace.
    if let Some(namespace) = io.of(format!("/{site}")) {
        namespace
            .to(room.to_string())
            .emit(&event.event, &event.message)
            .await
            .ok();
    }
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use axum::Router;
    use futures_util::{SinkExt, StreamExt};
    use serde_json::{Value, json};
    use socketioxide::SocketIo;
    use socketioxide::extract::SocketRef;
    use tokio::net::{TcpListener, TcpStream};
    use tokio::sync::mpsc::{UnboundedReceiver, unbounded_channel};
    use tokio::time::timeout;
    use tokio_tungstenite::tungstenite::Message;
    use tokio_tungstenite::{MaybeTlsStream, WebSocketStream, connect_async};

    use super::{Event, deliver};

    #[test]
    fn reads_a_room_event() {
        let event: Event = serde_json::from_str(
            r#"{"namespace":"a.localhost","room":"all","event":"msgprint","message":{"a":1}}"#,
        )
        .unwrap();

        assert_eq!(event.namespace.as_deref(), Some("a.localhost"));
        assert_eq!(event.room.as_deref(), Some("all"));
        assert_eq!(event.event, "msgprint");
        assert_eq!(event.message, json!({ "a": 1 }));
    }

    #[test]
    fn reads_an_event_without_room_or_message() {
        let event: Event = serde_json::from_str(r#"{"room":null,"event":"build"}"#).unwrap();

        assert_eq!(event.namespace, None);
        assert_eq!(event.room, None);
        assert_eq!(event.message, Value::Null);
    }

    #[test]
    fn rejects_a_message_without_an_event() {
        assert!(serde_json::from_str::<Event>(r#"{"room":"all"}"#).is_err());
        assert!(serde_json::from_str::<Event>("not json").is_err());
    }

    type Client = WebSocketStream<MaybeTlsStream<TcpStream>>;

    /// Connects to a site; the connect handler joins `room`.
    async fn connect(url: &str, site: &str, ready: &mut UnboundedReceiver<()>) -> Client {
        let (mut client, _) = connect_async(url)
            .await
            .expect("websocket connects");

        client
            .send(Message::Text(format!("40/{site},").into()))
            .await
            .unwrap();
        timeout(Duration::from_secs(5), ready.recv())
            .await
            .expect("a connect handler");

        return client;
    }

    /// Reads the next Socket.IO event, skipping the handshake packets.
    async fn next_event(client: &mut Client) -> String {
        loop {
            let message = timeout(Duration::from_secs(5), client.next())
                .await
                .expect("a Socket.IO event")
                .expect("an open websocket")
                .expect("a websocket message");

            if let Message::Text(text) = message
                && text.starts_with("42")
            {
                return text.to_string();
            }
        }
    }

    fn event(json: Value) -> Event {
        return serde_json::from_value(json).unwrap();
    }

    #[tokio::test]
    async fn delivers_to_one_site_room_or_to_every_site() {
        let (layer, io) = SocketIo::new_layer();
        let (sender, mut ready) = unbounded_channel();
        let handler = move |socket: SocketRef| {
            let sender = sender.clone();
            async move {
                socket.join("room");
                sender.send(()).ok();
            }
        };
        io.dyn_ns("/{*site}", handler).unwrap();

        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let address = listener.local_addr().unwrap();
        tokio::spawn(async move {
            axum::serve(listener, Router::new().layer(layer))
                .await
                .unwrap();
        });
        let url = format!("ws://{address}/socket.io/?EIO=4&transport=websocket");

        let mut a = connect(&url, "a.localhost", &mut ready).await;
        let mut b = connect(&url, "b.localhost", &mut ready).await;

        let to_room = json!({ "namespace": "a.localhost", "room": "room", "event": "one" });
        deliver(&io, event(to_room)).await;
        let without_site = json!({ "room": "room", "event": "ignored" });
        deliver(&io, event(without_site)).await;
        deliver(&io, event(json!({ "event": "all" }))).await;

        assert_eq!(next_event(&mut a).await, r#"42/a.localhost,["one",null]"#);
        assert_eq!(next_event(&mut a).await, r#"42/a.localhost,["all",null]"#);
        // The first event of the other site is already the broadcast.
        assert_eq!(next_event(&mut b).await, r#"42/b.localhost,["all",null]"#);
    }
}
