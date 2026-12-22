//! A page as text: HTML in, Markdown out, with a short label on everything an agent can act on.
//!
//! The HTML is either what the server sent, or what a live page shows (`snapshot.js`). Both go through the same
//! converter, so the Agent view, `read` and `find` always agree.

mod doubles;
mod html;
mod outline;
mod writer;

pub use html::invisible;
pub use outline::{Section, tokens};

use std::collections::BTreeMap;

/// The script that writes out what a live page shows.
pub const SNAPSHOT: &str = include_str!("snapshot.js");

/// What a label stands for: a link (`L`), a button (`B`) or a field (`F`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Link,
    Button,
    Field,
}

impl Kind {
    pub fn letter(self) -> char {
        match self {
            Kind::Link => 'L',
            Kind::Button => 'B',
            Kind::Field => 'F',
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Target {
    pub kind: Kind,
    /// Where a link goes; empty for the rest.
    pub url: String,
}

#[derive(Clone, Debug, Default)]
pub struct Page {
    pub title: String,
    pub url: String,
    pub text: String,
    /// By the number in the label, which in a live page names the element until it goes.
    pub targets: BTreeMap<u32, Target>,
    pub sections: Vec<Section>,
    /// Elements left out because a person would not see them.
    pub hidden: usize,
    /// The menus, header and footer were left out.
    pub trimmed: bool,
    /// The page has scripts, so what the server sent may not be all of it.
    pub scripted: bool,
}

impl Page {
    /// Reads HTML. `whole` keeps the menus, the header and the footer.
    pub fn from_html(html: &str, url: &str, whole: bool) -> Page {
        let mut page = writer::write(html, url, whole);
        page.sections = outline::sections(&page.text);
        page
    }

    /// A page that is text already.
    pub fn from_text(text: &str, url: &str) -> Page {
        let text: String = text.chars().filter(|&c| !invisible(c)).collect();
        let sections = outline::sections(&text);
        Page { url: url.into(), text, sections, ..Page::default() }
    }

    /// The target that a label such as `L12` names.
    pub fn target(&self, label: &str) -> Option<(u32, &Target)> {
        let label = label.trim().trim_matches(['[', ']']);
        let letter = label.chars().next()?.to_ascii_uppercase();
        let number: u32 = label.get(1..)?.parse().ok()?;
        let target = self.targets.get(&number)?;
        (target.kind.letter() == letter).then_some((number, target))
    }
}

impl Page {
    /// What the page calls the target of a label, for a person to read.
    pub fn name_of(&self, label: &str) -> String {
        let end = format!("][{}]", label.trim().trim_matches(['[', ']']).to_ascii_uppercase());
        let line = self.text.split_once(&end).and_then(|(before, _)| before.lines().last()).unwrap_or_default();
        let name = line.rsplit("][").next().and_then(|l| l.split_once('[')).map_or(line, |(_, name)| name);
        name.trim_start_matches('[').chars().take(60).collect()
    }
}

#[cfg(test)]
mod tests;
