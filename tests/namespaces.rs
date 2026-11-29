//! Dynamic namespace targeting and delivery.
//!
//! The binary has no event source yet, so these tests build the same Socket.IO
//! layer `serve` builds and trigger the emits themselves. The WebSocket client
//! is `tokio-tungstenite`, which already comes in through socketioxide's
//! Engine.IO dependency; a Socket.IO client crate would add a much larger
//! dependency for one handshake and a few packets.

use std::net::SocketAddr;
use std::time::{Duration, Instant};

use axum::Router;
use futures_util::{SinkExt, StreamExt};
use serde_json::json;
use socketioxide::SocketIo;
use socketioxide::extract::SocketRef;
use tokio::net::TcpListener;
use tokio::sync::mpsc::{UnboundedReceiver, unbounded_channel};
use tokio::time::timeout;
use tokio_tungstenite::tungstenite::Message;
use tokio_tungstenite::{MaybeTlsStream, WebSocketStream, connect_async};

type Client = WebSocketStream<MaybeTlsStream<tokio::net::TcpStream>>;

/// Starts an in-process server; the connect handlers join `room` and report
/// the namespace path, so the test knows the room is populated.
async fn start() -> (SocketIo, SocketAddr, UnboundedReceiver<String>) {
    let (layer, io) = SocketIo::new_layer();
    let (sender, events) = unbounded_channel();

    let handler = {
        let sender = sender.clone();
        move |socket: SocketRef| {
            let sender = sender.clone();
            async move {
                socket.join("room");
                sender.send(socket.ns().to_string()).ok();
            }
        }
    };

    io.ns("/", handler.clone());
    io.dyn_ns("/{*site}", handler).unwrap();

    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = listener.local_addr().unwrap();
    tokio::spawn(async move {
        axum::serve(listener, Router::new().layer(layer))
            .await
            .unwrap();
    });

    return (io, address, events);
}

/// Opens a WebSocket and connects it to a Socket.IO namespace.
async fn connect(address: SocketAddr, namespace: &str) -> Client {
    let url = format!("ws://{address}/socket.io/?EIO=4&transport=websocket");
    let (mut client, _) = connect_async(url)
        .await
        .expect("websocket connects");

    // The Engine.IO open packet arrives before any Socket.IO packet.
    let open = next_text(&mut client).await;
    assert!(open.starts_with('0'), "{open}");

    let packet = match namespace {
        "/" => "40".to_string(),
        namespace => format!("40{namespace},"),
    };
    client
        .send(Message::Text(packet.into()))
        .await
        .unwrap();

    let ack = next_text(&mut client).await;
    let expected = match namespace {
        "/" => "40{".to_string(),
        namespace => format!("40{namespace},"),
    };
    assert!(ack.starts_with(&expected), "{ack}");

    return client;
}

/// Reads the next Socket.IO packet, answering Engine.IO pings.
async fn next_text(client: &mut Client) -> String {
    loop {
        let message = timeout(Duration::from_secs(5), client.next())
            .await
            .expect("a Socket.IO packet")
            .expect("an open websocket")
            .expect("a websocket message");

        if let Message::Text(text) = message {
            if text == "2" {
                client
                    .send(Message::Text("3".into()))
                    .await
                    .unwrap();
                continue;
            }

            return text.to_string();
        }
    }
}

/// Asserts that no Socket.IO packet arrives shortly, answering pings.
async fn assert_silent(client: &mut Client) {
    let deadline = Instant::now() + Duration::from_millis(200);
    loop {
        let remaining = deadline.saturating_duration_since(Instant::now());
        match timeout(remaining, client.next()).await {
            Err(_) => return,
            Ok(Some(Ok(Message::Text(text)))) if text == "2" => {
                client
                    .send(Message::Text("3".into()))
                    .await
                    .unwrap();
            }
            Ok(message) => panic!("unexpected websocket message: {message:?}"),
        }
    }
}

/// Waits until every expected namespace reached its connect handler.
async fn connected(events: &mut UnboundedReceiver<String>, expected: &[&str]) {
    let mut paths = Vec::new();
    for _ in 0..expected.len() {
        let path = timeout(Duration::from_secs(5), events.recv())
            .await
            .expect("a connect handler")
            .expect("an open channel");
        paths.push(path);
    }

    for namespace in expected {
        assert!(
            paths
                .iter()
                .any(|path| path.as_str() == *namespace),
            "{paths:?}"
        );
    }
}

#[tokio::test]
async fn dynamic_namespace_exists_only_after_a_connection() {
    let (io, address, mut events) = start().await;

    assert!(
        io.of("/a.localhost").is_none(),
        "io.of() does not create it"
    );
    assert!(
        io.nsps()
            .iter()
            .all(|ns| ns.ns_path() != "/a.localhost")
    );

    let _client = connect(address, "/a.localhost").await;
    connected(&mut events, &["/a.localhost"]).await;

    assert!(
        io.of("/a.localhost").is_some(),
        "the namespace exists after the first connection"
    );
    assert!(
        io.nsps()
            .iter()
            .any(|ns| ns.ns_path() == "/a.localhost")
    );
}

#[tokio::test]
async fn targets_a_namespace_and_a_room_inside_it() {
    let (io, address, mut events) = start().await;
    let mut a = connect(address, "/a.localhost").await;
    let mut b = connect(address, "/b.localhost").await;
    connected(&mut events, &["/a.localhost", "/b.localhost"]).await;

    let namespace = |path: &str| {
        io.nsps()
            .into_iter()
            .find(|ns| ns.ns_path() == path)
            .expect("the namespace")
    };

    // A namespace broadcast reaches only that namespace.
    namespace("/a.localhost")
        .emit("site", &json!({ "site": "a.localhost" }))
        .await
        .unwrap();
    let packet = next_text(&mut a).await;
    assert!(packet.starts_with("42/a.localhost,"), "{packet}");
    assert!(packet.contains("\"site\":\"a.localhost\""), "{packet}");
    assert_silent(&mut b).await;

    // A room is scoped to its namespace, even when both join the same name.
    namespace("/a.localhost")
        .to("room")
        .emit("room", &json!({ "room": "a" }))
        .await
        .unwrap();
    let packet = next_text(&mut a).await;
    assert!(packet.starts_with("42/a.localhost,"), "{packet}");
    assert!(packet.contains("\"room\":\"a\""), "{packet}");
    assert_silent(&mut b).await;

    // The same operators deliver to the other namespace.
    namespace("/b.localhost")
        .emit("site", &json!({ "site": "b.localhost" }))
        .await
        .unwrap();
    let packet = next_text(&mut b).await;
    assert!(packet.starts_with("42/b.localhost,"), "{packet}");
    assert_silent(&mut a).await;
}

#[tokio::test]
async fn broadcast_without_a_room_reaches_every_namespace() {
    let (io, address, mut events) = start().await;
    let mut a = connect(address, "/a.localhost").await;
    let mut b = connect(address, "/b.localhost").await;
    let mut root = connect(address, "/").await;
    connected(&mut events, &["/", "/a.localhost", "/b.localhost"]).await;

    for namespace in io.nsps() {
        namespace
            .emit("all", &json!({ "all": true }))
            .await
            .unwrap();
    }

    for client in [&mut a, &mut b, &mut root] {
        let packet = next_text(client).await;
        assert!(packet.contains("\"all\":true"), "{packet}");
    }
}
