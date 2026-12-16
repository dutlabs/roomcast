//! Flow events for Socket.IO, backed by one Redis relay per channel.

use std::{
    collections::HashSet,
    sync::{Arc, LazyLock, Mutex},
};

use regex::Regex;
use socketioxide::{
    SocketIo,
    extract::{AckSender, Data, Extension, SocketRef, State},
};
use tokio::sync::watch;
use tracing::{debug, warn};

use crate::server::{ServerState, Subscription, auth::Session, bridge::listen_flow};

static SESSION_NAME_REGEX: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"^[A-Za-z0-9_.-]{1,140}$").expect("valid flow name regex"));

type FlowReceiver = watch::Receiver<FlowState>;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum FlowState {
    Pending,
    Ready,
    Failed,
}

/// Full channel names reserved by this socket, including pending subscriptions.
#[derive(Clone, Default)]
pub(super) struct FlowChannels(Arc<Mutex<HashSet<String>>>);

pub async fn on_flow_subscribe(
    socket: SocketRef,
    ack: AckSender,
    io: SocketIo,
    Data(name): Data<String>,
    State(state): State<ServerState>,
    Extension(session): Extension<Session>,
    Extension(channels): Extension<FlowChannels>,
) {
    let reply = |subscribed: bool| {
        let _ = ack.send(&serde_json::json!({ "subscribed": subscribed }));
    };

    if !SESSION_NAME_REGEX.is_match(&name) {
        debug!("Invalid flow name: {name:?}");
        return reply(false);
    }

    if let Err(err) = session
        .has_permission("Flow Session", Some(&name))
        .await
    {
        debug!("flow:subscribe denied: {err}");
        return reply(false);
    }

    let channel = flow_channel(&session.site, &name);

    let Some(receiver) = get_or_start_subscription(&channels, &state, io, &socket, &channel).await
    else {
        return reply(false);
    };

    let subscribed = wait_and_join(&channels, &state, &socket, channel, receiver).await;

    reply(subscribed);
}

async fn get_or_start_subscription(
    channels: &FlowChannels,
    state: &ServerState,
    io: SocketIo,
    socket: &SocketRef,
    channel: &str,
) -> Option<FlowReceiver> {
    if !socket.connected() {
        return None;
    }

    let receiver = {
        // Lock order: the socket's set first, then the shared map; no await inside.
        let mut channels = channels.0.lock().unwrap();

        // Reserve before waiting, so a disconnect can still release it.
        channels.insert(channel.to_owned());

        let mut subscriptions = state.subscriptions.lock().unwrap();

        if let Some(subscription) = subscriptions.get_mut(channel) {
            subscription.sockets.insert(socket.id);
            return Some(subscription.receiver.clone());
        }

        let mut subscription = Subscription::new();
        subscription.sockets.insert(socket.id);

        let receiver = subscription.receiver.clone();
        subscriptions.insert(channel.to_owned(), subscription);

        receiver
    };

    start_relay(state, io, channel, &receiver).await;
    Some(receiver)
}

async fn start_relay(state: &ServerState, io: SocketIo, channel: &str, receiver: &FlowReceiver) {
    let result = listen_flow(&state.redis, io, channel.to_owned()).await;
    let mut subscriptions = state.subscriptions.lock().unwrap();

    let Some(subscription) = subscriptions
        .get_mut(channel)
        .filter(|sub| sub.receiver.same_channel(receiver))
    else {
        // The last socket left or another relay replaced this one.
        if let Ok(handle) = result {
            handle.abort();
        }
        return;
    };

    match result {
        Ok(handle) => {
            subscription.relay = Some(handle);
            subscription.mark_ready();
        }
        Err(err) => {
            warn!("flow: cannot subscribe to {channel}: {err}");
            if let Some(failed) = subscriptions.remove(channel) {
                failed.mark_failed();
            }
        }
    }
}

async fn wait_and_join(
    channels: &FlowChannels,
    state: &ServerState,
    socket: &SocketRef,
    channel: String,
    mut receiver: FlowReceiver,
) -> bool {
    let _ = receiver
        .wait_for(|state| *state != FlowState::Pending)
        .await;

    let mut channels = channels.0.lock().unwrap();
    if !channels.contains(&channel) {
        return false;
    }

    {
        let subscriptions = state.subscriptions.lock().unwrap();
        let Some(subscription) = subscriptions
            .get(&channel)
            .filter(|sub| sub.sockets.contains(&socket.id))
        else {
            channels.remove(&channel);
            return false;
        };

        if !subscription.receiver.same_channel(&receiver) {
            return false;
        }

        if socket.connected() && *receiver.borrow() == FlowState::Ready {
            socket.join(channel);
            return true;
        }
    }

    channels.remove(&channel);
    release(state, socket, &channel);
    socket.leave(channel);
    false
}

pub fn release_all(state: &ServerState, socket: &SocketRef) {
    let Some(channels) = socket.extensions.get::<FlowChannels>() else {
        return;
    };

    let reserved = std::mem::take(&mut *channels.0.lock().unwrap());
    for channel in reserved {
        release(state, socket, &channel);
    }
}

fn release(state: &ServerState, socket: &SocketRef, channel: &str) {
    let mut subscriptions = state.subscriptions.lock().unwrap();

    let Some(subscription) = subscriptions.get_mut(channel) else {
        return;
    };

    if !subscription.sockets.remove(&socket.id) || !subscription.sockets.is_empty() {
        return;
    }

    let Some(mut subscription) = subscriptions.remove(channel) else {
        return;
    };

    if let Some(handle) = subscription.relay.take() {
        handle.abort();
    } else {
        // Wake waiters if the last socket left during startup.
        subscription.mark_failed();
    }
}

pub async fn on_flow_unsubscribe(
    socket: SocketRef,
    Data(name): Data<String>,
    State(state): State<ServerState>,
    Extension(session): Extension<Session>,
    Extension(sessions): Extension<FlowChannels>,
) {
    let channel = flow_channel(&session.site, &name);
    unsubscribe(&sessions, &state, &socket, channel);
}

fn unsubscribe(sessions: &FlowChannels, state: &ServerState, socket: &SocketRef, channel: String) {
    let mut channels = sessions.0.lock().unwrap();
    if channels.remove(&channel) {
        release(state, socket, &channel);
        socket.leave(channel);
    }
}

fn flow_channel(site: &str, name: &str) -> String {
    format!("harness:{site}:{name}")
}

#[cfg(test)]
mod tests {
    use super::{SESSION_NAME_REGEX, flow_channel};

    #[test]
    fn accepts_valid_flow_session_names() {
        let valid: Vec<String> = vec![
            "a".into(),
            "A1".into(),
            "foo.bar".into(),
            "foo-bar".into(),
            "foo_bar".into(),
            "a".repeat(140),
        ];

        for name in &valid {
            assert!(SESSION_NAME_REGEX.is_match(name), "should accept {name:?}");
        }
    }

    #[test]
    fn rejects_invalid_flow_session_names() {
        let invalid: Vec<String> = vec![
            String::new(),
            "has space".into(),
            "a/b".into(),
            "nome-acentuado-á".into(),
            "a".repeat(141),
        ];

        for name in &invalid {
            assert!(!SESSION_NAME_REGEX.is_match(name), "should reject {name:?}");
        }
    }

    #[test]
    fn names_the_flow_channel() {
        assert_eq!(
            flow_channel("a.localhost", "Session42"),
            "harness:a.localhost:Session42"
        );
    }
}
