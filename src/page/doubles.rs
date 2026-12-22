//! A picture and its title, one after the other, are often two links to one place: one label is enough.

use std::collections::HashSet;

use ego_tree::NodeId;

use super::html::{clean, hidden_by_itself};
use super::writer::{Tree, text_of};

/// The links whose neighbour goes to the same place and says more.
pub fn doubles(root: Tree, whole: bool, resolve: impl Fn(&str) -> Option<String>) -> HashSet<NodeId> {
    let unread = |a: Tree| a.value().as_element().is_some_and(|e| hidden_by_itself(e) || (!whole && matches!(e.name(), "nav" | "footer")));
    let mut doubles = HashSet::new();
    let mut last: Option<(String, NodeId, usize)> = None;
    for node in root.descendants() {
        let Some(e) = node.value().as_element().filter(|e| e.name() == "a") else { continue };
        let Some(url) = e.attr("href").filter(|h| !h.starts_with('#')).and_then(&resolve) else { continue };
        if node.ancestors().any(unread) {
            continue;
        }
        // Letters only: a picture's length, "38:45", says little beside a title.
        let words = clean(&text_of(node)).chars().filter(|c| c.is_alphabetic()).count().max(e.attr("aria-label").map_or(0, str::len));
        last = Some(match last.take() {
            Some((before, one, most)) if before == url => {
                doubles.insert(if words > most { one } else { node.id() });
                if words > most { (url, node.id(), words) } else { (url, one, most) }
            }
            _ => (url, node.id(), words),
        });
    }
    doubles
}
