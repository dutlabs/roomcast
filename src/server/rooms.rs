//! Room names shared with Frappe's realtime handlers.

/// Room for every client subscribed to a document.
pub(super) fn doc_room(doctype: &str, docname: &str) -> String {
    return format!("doc:{doctype}/{docname}");
}

/// Room for every client subscribed to a doctype.
pub(super) fn doctype_room(doctype: &str) -> String {
    return format!("doctype:{doctype}");
}

/// Room for the progress events of a task.
pub(super) fn task_room(task_id: &str) -> String {
    return format!("task_progress:{task_id}");
}

#[cfg(test)]
mod tests {
    use super::{doc_room, doctype_room, task_room};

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
}
