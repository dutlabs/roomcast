//! Flow events, the counterpart of Frappe's `flow_handlers.py`.
//!
//! Stubs: the Redis-backed relay is not implemented yet.

use socketioxide::extract::{AckSender, Data, SocketRef};
use tracing::debug;

pub(super) async fn on_flow_subscribe(Data(data): Data<serde_json::Value>, _ack: AckSender) {
    debug!("TODO flow:subscribe: {data:?}");
}

pub(super) async fn on_flow_unsubscribe(Data(session): Data<String>) {
    debug!("TODO flow:unsubscribe: {session}");
}

/// Releases every flow session of a disconnecting socket.
pub(super) fn release_all(socket: &SocketRef) {
    debug!("TODO flow release_all: {}", socket.id);
}
