//! Room names shared with Frappe's realtime handlers.

use socketioxide::extract::SocketRef;
use tracing::debug;

/// Returns true when the socket is already in the room.
///
/// Subscription handlers check this before asking for permission, so a repeat
/// subscription neither re-checks access nor joins twice.
pub(super) fn joined(socket: &SocketRef, room: &str) -> bool {
    return socket
        .rooms()
        .iter()
        .any(|joined| joined.as_ref() == room);
}

/// Joins a room and logs the event that requested it.
pub(super) fn join(socket: &SocketRef, room: String, event: &str) {
    debug!("{event}: joining {room}");
    socket.join(room);
}

/// Leaves a room and logs the event that requested it.
pub(super) fn leave(socket: &SocketRef, room: String, event: &str) {
    debug!("{event}: leaving {room}");
    socket.leave(room);
}

/// Room shared by every client of a site.
pub(super) const WEBSITE_ROOM: &str = "website";

/// Room for the System Users of a site.
pub(super) const SITE_ROOM: &str = "all";

/// Private room of a user.
pub(super) fn user_room(user: &str) -> String {
    return format!("user:{user}");
}

/// Room for every client subscribed to a doctype.
pub(super) fn doctype_room(doctype: &str) -> String {
    return format!("doctype:{doctype}");
}

/// Room for every client subscribed to a document.
pub(super) fn doc_room(doctype: &str, docname: &str) -> String {
    return format!("doc:{doctype}/{docname}");
}

/// Room for the progress events of a task.
pub(super) fn task_room(task_id: &str) -> String {
    return format!("task_progress:{task_id}");
}

/// Room for clients currently viewing a document.
pub(super) fn open_doc_room(doctype: &str, docname: &str) -> String {
    return format!("open_doc:{doctype}/{docname}");
}

#[cfg(test)]
mod tests {
    use super::{doc_room, doctype_room, open_doc_room, task_room, user_room};

    #[test]
    fn names_the_user_room() {
        assert_eq!(user_room("Guest"), "user:Guest");
    }

    #[test]
    fn names_the_doctype_room() {
        assert_eq!(doctype_room("Task"), "doctype:Task");
    }

    #[test]
    fn names_the_doc_room() {
        assert_eq!(doc_room("Task", "abc"), "doc:Task/abc");
    }

    #[test]
    fn names_the_task_room() {
        assert_eq!(task_room("abc"), "task_progress:abc");
    }

    #[test]
    fn names_the_open_doc_room() {
        assert_eq!(open_doc_room("Task", "abc"), "open_doc:Task/abc");
    }
}
