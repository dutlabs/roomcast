//! Room names shared with Frappe's realtime handlers.

/// Room for every client subscribed to a doctype.
pub(super) fn doctype_room(doctype: &str) -> String {
    return format!("doctype:{doctype}");
}

#[cfg(test)]
mod tests {
    use super::doctype_room;

    #[test]
    fn names_the_doctype_room() {
        assert_eq!(doctype_room("Task"), "doctype:Task");
    }
}
