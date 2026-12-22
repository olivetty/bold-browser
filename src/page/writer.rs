//! HTML to Markdown. The writer walks the tree in document order and writes as it goes; a mark such as `**` or `[` is
//! written only once its element has something to show, so nothing empty is left behind.

use std::collections::{HashMap, HashSet};

use ego_tree::NodeId;
use scraper::node::Element;
use scraper::{Html, Node};
use url::Url;

use super::doubles::doubles;
use super::html::{Tag, clean, hidden_by_itself, invisible, never_text, tag, white};
use super::{Kind, Page, Target};

pub type Tree<'a> = ego_tree::NodeRef<'a, Node>;

/// What a line inside a quote or a list begins with.
#[derive(Clone, Copy, PartialEq)]
enum Prefix {
    Quote,
    List,
    /// A quote or a list inside a table's cell or a heading, which has no lines of its own.
    None,
}

/// An inline element that is open.
struct Inline {
    tag: Tag,
    mark: String,
    /// Its opening mark is written, not still waiting for something to show.
    written: bool,
    /// What closes it.
    close: String,
}

#[derive(Default)]
struct Table {
    /// It has header cells and no table inside: a table of data, not of layout.
    data: bool,
    rows: usize,
    cells: usize,
    in_row: bool,
    in_cell: bool,
}

#[derive(Default)]
struct Writer {
    base: Option<Url>,
    out: String,
    /// Line breaks wanted before the next visible character.
    breaks: usize,
    space: bool,
    line_start: bool,
    prefixes: Vec<Prefix>,
    /// Each open list: whether it is ordered, and its next number.
    lists: Vec<(bool, usize)>,
    marker: String,
    pending: String,
    inline: Vec<Inline>,
    tables: Vec<Table>,
    pre: usize,
    headings: usize,
    page: Page,
    numbers: HashMap<String, u32>,
    /// Links whose neighbour goes to the same place and says more: only their text is written.
    doubles: HashSet<NodeId>,
    next: u32,
}

pub fn write(html: &str, url: &str, whole: bool) -> Page {
    let document = Html::parse_document(html);
    let mut w = Writer { base: Url::parse(url).ok(), line_start: true, next: 1, ..Writer::default() };
    w.page.url = url.into();

    let (mut mains, mut articles, mut over) = (Vec::new(), Vec::new(), Vec::<Tree>::new());
    let mut has_base = false;
    for node in document.tree.root().descendants() {
        let Some(e) = node.value().as_element() else { continue };
        // Numbers of ours stay clear of those that a live page gave to its elements.
        if let Some(n) = e.attr("data-ref").and_then(|r| r.parse::<u32>().ok()) {
            w.next = w.next.max(n.saturating_add(1));
        }
        if e.attr("data-over").is_some() && !over.iter().any(|o| node.ancestors().any(|a| a.id() == o.id())) {
            over.push(node);
        }
        match e.name() {
            "title" if w.page.title.is_empty() => w.page.title = clean(&text_of(node)),
            "base" if !has_base => {
                if let Some(base) = e.attr("href").and_then(|h| w.resolve(h)) {
                    w.base = Url::parse(&base).ok();
                    has_base = true;
                }
            }
            "script" => w.page.scripted = true,
            "main" => mains.push(node),
            "article" => articles.push(node),
            _ if e.attr("role") == Some("main") => mains.push(node),
            _ => {}
        }
    }
    let everything = document.tree.root();
    let root = match (whole, mains.as_slice(), articles.as_slice()) {
        (false, [one], _) | (false, [], [one]) if is_the_page(*one, everything) => *one,
        _ => everything,
    };
    w.page.trimmed = root.id() != everything.id();
    w.doubles = doubles(root, whole, |href| w.resolve(href));
    if w.page.trimmed {
        // A dialog over the page comes first: until it is answered, nothing else can be used.
        for dialog in over.into_iter().filter(|o| !o.ancestors().any(|a| a.id() == root.id())) {
            w.walk(dialog, true);
            w.block(2);
        }
    }
    w.walk(root, whole);
    w.finish()
}

/// Whether what a site marks as its main part is that: Reddit marks only the bar above its posts.
fn is_the_page(part: Tree, everything: Tree) -> bool {
    let size = |root: Tree| -> usize {
        let (mut n, mut todo) = (0, vec![root]);
        while let Some(node) = todo.pop() {
            match node.value() {
                Node::Text(text) => n += text.split_whitespace().map(str::len).sum::<usize>(),
                Node::Element(e) if never_text(e.name()) || matches!(e.name(), "nav" | "footer" | "title") || hidden_by_itself(e) => {}
                _ => todo.extend(node.children()),
            }
        }
        n
    };
    let part = size(part);
    part > 2000 || part * 5 > size(everything)
}

pub fn text_of(node: Tree) -> String {
    node.descendants().filter_map(|n| n.value().as_text().map(|t| t.to_string())).collect()
}

impl Writer {
    /// Enters an element, then its children, then leaves it. A stack of its own, because a page can nest very deep.
    fn walk(&mut self, root: Tree, whole: bool) {
        let mut todo = vec![(root, false)];
        while let Some((node, leave)) = todo.pop() {
            match node.value() {
                Node::Text(text) => {
                    text.chars().for_each(|c| self.put(c));
                    continue;
                }
                Node::Element(e) if leave => {
                    self.leave(e);
                    continue;
                }
                Node::Element(e) => {
                    if hidden_by_itself(e) {
                        self.page.hidden += 1;
                        continue;
                    }
                    if !whole && matches!(e.name(), "nav" | "footer") {
                        self.page.trimmed = true;
                        continue;
                    }
                    // A link to the page in another language: Wikipedia lists 300.
                    let other_language = e.name() == "a" && e.attr("hreflang").is_some();
                    if never_text(e.name()) || other_language || !self.enter(e, node) {
                        continue;
                    }
                    todo.push((node, true));
                }
                Node::Document | Node::Fragment => {}
                _ => continue,
            }
            todo.extend(node.children().rev().map(|child| (child, false)));
        }
    }

    fn finish(mut self) -> Page {
        while let Some(open) = self.inline.first().map(|i| i.tag) {
            self.close(open);
        }
        if self.pre > 0 {
            self.pre = 1;
            self.end_pre();
        }
        self.out.truncate(self.out.trim_end().len());
        self.out.push('\n');
        self.page.text = self.out;
        self.page
    }

    // --- Characters

    fn in_cell(&self) -> bool {
        self.tables.last().is_some_and(|t| t.data && t.in_cell)
    }

    /// Asks for `n` line breaks before what comes next.
    fn block(&mut self, n: usize) {
        if self.pre > 0 {
            return;
        }
        if self.headings > 0 || self.in_cell() {
            self.space = true;
            return;
        }
        let n = if self.prefixes.last() == Some(&Prefix::List) { n.min(1) } else { n };
        self.breaks = self.breaks.max(n);
    }

    /// Writes all that has to come before a visible character: breaks, the line's prefix, a space, opening marks.
    fn begin(&mut self) {
        if self.breaks > 0 {
            if !self.out.is_empty() {
                let have = self.out.bytes().rev().take(2).take_while(|&b| b == b'\n').count();
                self.out.extend(std::iter::repeat_n('\n', self.breaks.saturating_sub(have)));
            }
            self.breaks = 0;
            self.line_start = true;
        }
        if self.line_start {
            let last = self.prefixes.iter().rposition(|p| *p == Prefix::List);
            for (i, prefix) in self.prefixes.iter().enumerate() {
                match prefix {
                    Prefix::Quote => self.out.push_str("> "),
                    Prefix::List if Some(i) == last && !self.marker.is_empty() => self.out.push_str(&self.marker),
                    Prefix::List => self.out.push_str("  "),
                    Prefix::None => {}
                }
            }
            self.marker.clear();
            self.line_start = false;
            self.space = false;
        }
        if std::mem::take(&mut self.space) {
            self.out.push(' ');
        }
        if !self.pending.is_empty() {
            self.out.push_str(&std::mem::take(&mut self.pending));
            self.inline.iter_mut().for_each(|i| i.written = true);
        }
    }

    fn raw(&mut self, text: &str) {
        self.begin();
        self.out.push_str(text);
    }

    fn put(&mut self, c: char) {
        if self.pre > 0 {
            match c {
                '\r' => {}
                '\n' => self.newline(),
                c if invisible(c) => {}
                c => {
                    self.begin();
                    self.out.push(c);
                }
            }
            return;
        }
        if white(c) {
            self.space = true;
            return;
        }
        if invisible(c) {
            return;
        }
        let first = self.line_start || self.breaks > 0;
        self.begin();
        // What would read as a mark of ours: a cell's end, or a heading.
        if (c == '|' && self.in_cell()) || (c == '#' && first && self.headings == 0) {
            self.out.push('\\');
        }
        self.out.push(c);
    }

    fn newline(&mut self) {
        self.out.push('\n');
        self.line_start = true;
    }

    // --- Inline elements and labels

    fn open(&mut self, tag: Tag, mark: &str, close: String) {
        self.pending.push_str(mark);
        self.inline.push(Inline { tag, mark: mark.into(), written: false, close });
    }

    fn close(&mut self, tag: Tag) {
        let Some(at) = self.inline.iter().rposition(|i| i.tag == tag) else { return };
        for inline in self.inline.drain(at..).rev().collect::<Vec<_>>() {
            if inline.written {
                self.out.push_str(&inline.close);
            } else {
                self.pending.truncate(self.pending.len() - inline.mark.len());
            }
        }
    }

    fn resolve(&self, href: &str) -> Option<String> {
        let href = clean(href);
        match &self.base {
            Some(base) => base.join(&href).ok().map(String::from),
            None => Url::parse(&href).ok().map(String::from),
        }
    }

    /// A label for something to act on: the number the live page gave it, or the next one. One address, one number.
    fn label(&mut self, e: &Element, kind: Kind, url: String) -> String {
        let live: Option<u32> = e.attr("data-ref").and_then(|r| r.parse().ok());
        let known = if live.is_none() && !url.is_empty() { self.numbers.get(&url).copied() } else { None };
        let number = live.or(known).unwrap_or(self.next);
        self.next = self.next.max(number.saturating_add(1));
        if !url.is_empty() {
            self.numbers.entry(url.clone()).or_insert(number);
        }
        self.page.targets.insert(number, Target { kind, url });
        format!("{}{number}", kind.letter())
    }

    fn field(&mut self, e: &Element, node: Tree) {
        let name = ["aria-label", "data-label", "placeholder", "title", "name"].iter().filter_map(|a| e.attr(a)).map(clean).find(|n| !n.is_empty());
        let kind = match e.name() {
            "textarea" => "text".into(),
            "select" => "choice".into(),
            _ => e.attr("type").map(clean).unwrap_or("text".into()).to_ascii_lowercase(),
        };
        let mut line = format!("[{kind} \"{}\"", name.unwrap_or_default());
        if e.name() == "select" {
            let options: Vec<(bool, String)> = node
                .descendants()
                .filter_map(|n| n.value().as_element().filter(|o| o.name() == "option").map(|o| (o.attr("selected").is_some(), clean(&text_of(n)))))
                .collect();
            let chosen = options.iter().find(|o| o.0).or(options.first()).map(|o| o.1.clone()).unwrap_or_default();
            line.push_str(&format!(" = \"{chosen}\" of {}", options.len()));
            let some: Vec<&str> = options.iter().take(12).map(|o| o.1.as_str()).collect();
            line.push_str(&format!(": {}{}", some.join(" / "), if options.len() > 12 { " / …" } else { "" }));
        } else if matches!(kind.as_str(), "checkbox" | "radio") {
            line.push_str(if e.attr("checked").is_some() { " (on)" } else { " (off)" });
        } else if let Some(value) = e.attr("value").map(clean).filter(|v| !v.is_empty()) {
            line.push_str(&format!(" = \"{value}\""));
        }
        if e.attr("disabled").is_some() {
            line.push_str(" (disabled)");
        }
        let label = self.label(e, Kind::Field, String::new());
        self.space = true;
        self.raw(&format!("{line}][{label}]"));
        self.space = true;
    }

    // --- Elements

    /// Writes what an element begins with. False if its children are not to be read.
    fn enter(&mut self, e: &Element, node: Tree) -> bool {
        match tag(e) {
            Tag::Paragraph => self.block(2),
            Tag::Block => self.block(1),
            Tag::Break if self.pre > 0 => self.newline(),
            Tag::Break => self.block(1),
            Tag::Rule => {
                self.block(2);
                self.raw("---");
                self.block(2);
            }
            Tag::Heading(level) => {
                self.block(2);
                if self.headings == 0 && !self.in_cell() && self.pre == 0 {
                    self.open(Tag::Heading(level), &format!("{} ", "#".repeat(level as usize)), String::new());
                }
                self.headings += 1;
            }
            Tag::List { ordered } => {
                self.block(1);
                let flat = self.in_cell() || self.headings > 0;
                self.prefixes.push(if flat { Prefix::None } else { Prefix::List });
                let first = e.attr("start").and_then(|s| s.trim().parse().ok()).unwrap_or(1);
                self.lists.push((ordered, first));
            }
            Tag::Item => self.item(),
            Tag::Quote => {
                self.block(2);
                self.prefixes.push(if self.in_cell() { Prefix::None } else { Prefix::Quote });
            }
            Tag::Pre => {
                self.block(2);
                if self.pre == 0 {
                    self.raw("```");
                    self.newline();
                }
                self.pre += 1;
            }
            t @ (Tag::Code | Tag::Strong | Tag::Em) => {
                let mark = match t {
                    Tag::Code => "`",
                    Tag::Strong => "**",
                    _ => "*",
                };
                if self.pre == 0 && (t == Tag::Code || self.headings == 0) {
                    self.open(t, mark, mark.into());
                }
            }
            Tag::Link => return self.link(e, node),
            Tag::Button => return self.button(e),
            Tag::Field if e.name() == "input" || e.name() == "textarea" => {
                self.field(e, node);
                return false;
            }
            Tag::Field => self.field(e, node),
            Tag::Select => {
                self.field(e, node);
                return false;
            }
            Tag::Image => {
                if let Some(alt) = e.attr("alt").map(clean).filter(|a| !a.is_empty()) {
                    self.raw(&format!("[image: {alt}]"));
                }
            }
            Tag::Table => self.table(node),
            Tag::Row => self.row(),
            Tag::Cell => self.cell(),
            Tag::Other => {}
        }
        true
    }

    fn leave(&mut self, e: &Element) {
        match tag(e) {
            Tag::Paragraph => self.block(2),
            Tag::Block | Tag::Item => self.block(1),
            t @ Tag::Heading(_) => {
                self.headings = self.headings.saturating_sub(1);
                if self.headings == 0 {
                    self.close(t);
                }
                self.block(2);
            }
            Tag::List { .. } => {
                self.prefixes.pop();
                self.lists.pop();
                self.marker.clear();
                self.block(2);
            }
            Tag::Quote => {
                self.prefixes.pop();
                self.block(2);
            }
            Tag::Pre if self.pre == 1 => self.end_pre(),
            Tag::Pre => self.pre = self.pre.saturating_sub(1),
            t @ (Tag::Code | Tag::Strong | Tag::Em | Tag::Link) => self.close(t),
            Tag::Button => {
                self.close(Tag::Button);
                self.space = true;
            }
            Tag::Table => {
                self.end_row();
                self.tables.pop();
                self.block(2);
            }
            Tag::Row => self.end_row(),
            Tag::Cell => {
                if let Some(table) = self.tables.last_mut() {
                    table.in_cell = false;
                }
            }
            _ => {}
        }
    }

    fn item(&mut self) {
        self.block(1);
        if self.in_cell() || self.headings > 0 {
            return;
        }
        let marker = match self.lists.last_mut() {
            Some((true, n)) => {
                *n = n.saturating_add(1);
                format!("{}. ", *n - 1)
            }
            _ => "- ".into(),
        };
        if self.prefixes.last() == Some(&Prefix::List) {
            self.marker = marker;
        } else {
            self.raw(&marker);
        }
    }

    fn link(&mut self, e: &Element, node: Tree) -> bool {
        if self.inline.iter().any(|i| i.tag == Tag::Link) || self.doubles.contains(&node.id()) {
            return true;
        }
        let href = e.attr("href").map(clean).unwrap_or_default();
        let script = href.get(..11).is_some_and(|h| h.eq_ignore_ascii_case("javascript:"));
        let label = if !href.is_empty() && !href.starts_with('#') && !script {
            let Some(url) = self.resolve(&href) else { return true };
            self.label(e, Kind::Link, url)
        } else if e.attr("data-ref").is_some() && (script || href.is_empty() || href == "#") {
            self.label(e, Kind::Button, String::new())
        } else {
            return true; // To a place in this page.
        };
        self.open(Tag::Link, "[", format!("][{label}]"));
        // A link that shows only a picture still says where it goes. Of a name and a text that repeat each other, the longer.
        let Some(name) = e.attr("aria-label").map(clean).filter(|n| !n.is_empty()) else { return true };
        let shown = clean(&text_of(node)).to_lowercase();
        if shown.contains(&name.to_lowercase()) {
            return true;
        }
        self.raw(&name);
        self.space = true;
        if name.to_lowercase().contains(&shown) {
            self.close(Tag::Link);
            return false;
        }
        true
    }

    fn button(&mut self, e: &Element) -> bool {
        let name = ["aria-label", "value", "title", "alt"].iter().filter_map(|a| e.attr(a)).map(clean).find(|n| !n.is_empty());
        let label = self.label(e, Kind::Button, String::new());
        self.space = true;
        let on = if e.attr("data-on").is_some() || e.attr("checked").is_some() { " (on)" } else { "" };
        let off = if e.attr("disabled").is_some() { " (disabled)" } else { "" };
        if let Some(name) = name {
            self.raw(&format!("[{name}{on}{off}][{label}]"));
            self.space = true;
            return false;
        }
        self.open(Tag::Button, "[", format!("{on}{off}][{label}]"));
        true
    }

    fn end_pre(&mut self) {
        if !self.out.ends_with('\n') {
            self.out.push('\n');
        }
        self.line_start = true;
        self.pre = 0;
        self.raw("```");
        self.block(2);
    }

    // --- Tables

    fn table(&mut self, node: Tree) {
        let mut data = false;
        for inner in node.descendants().skip(1).filter_map(|n| n.value().as_element()) {
            match inner.name() {
                // Stopping here keeps nested tables linear: each node is looked at for its nearest table only.
                "table" => {
                    data = false;
                    break;
                }
                "th" => data = true,
                _ => {}
            }
        }
        self.block(2);
        self.tables.push(Table { data, ..Table::default() });
    }

    fn row(&mut self) {
        self.end_row();
        if let Some(table) = self.tables.last_mut() {
            (table.in_row, table.in_cell, table.cells) = (true, false, 0);
        }
        self.block(1);
    }

    fn cell(&mut self) {
        let Some(table) = self.tables.last_mut() else { return };
        if !table.in_row {
            (table.in_row, table.cells) = (true, 0);
        }
        table.cells += 1;
        table.in_cell = false;
        if !table.data {
            self.space = true;
            return;
        }
        let mark = if table.cells == 1 { "| " } else { " | " };
        self.space = false;
        self.raw(mark);
        if let Some(table) = self.tables.last_mut() {
            table.in_cell = true;
        }
    }

    fn end_row(&mut self) {
        let Some(table) = self.tables.last_mut().filter(|t| t.in_row) else { return };
        (table.in_row, table.in_cell) = (false, false);
        if table.data && table.cells > 0 {
            table.rows += 1;
            let header = (table.rows == 1).then_some(table.cells);
            self.space = false;
            self.out.push_str(" |");
            if let Some(cells) = header {
                self.block(1);
                self.raw(&format!("|{}", "---|".repeat(cells)));
            }
        }
        self.block(1);
    }
}
