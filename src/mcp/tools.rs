//! The five tools: read, find, act, tabs, screenshot.

use std::collections::{HashMap, HashSet};

use serde_json::{Value, json};

use crate::agent::{self, Action, Live, Opened};
use crate::glue::{ask, on_ui};
use crate::page::{Kind, Page, tokens};
use crate::window;

const BUDGET: usize = 4000;
/// Claude Code warns when an answer passes 10,000 tokens.
const LARGEST: usize = 9500;
/// The tabs that keep their browser running; an older one keeps its text.
const AWAKE: usize = 4;

pub fn list() -> Value {
    let tab = json!({ "type": "string", "description": "A tab from `tabs`, such as t1; the one used last if left out." });
    let budget = json!({ "type": "integer", "minimum": 200, "maximum": LARGEST, "default": BUDGET, "description": "The most tokens to answer with, about." });
    let tool = |name: &str, title: &str, about: &str, properties: Value, required: Value, reads: bool| {
        json!({
            "name": name, "title": title, "description": about, "inputSchema": { "type": "object", "properties": properties, "required": required },
            "annotations": { "title": title, "readOnlyHint": reads, "destructiveHint": !reads, "openWorldHint": true },
        })
    };
    json!([
        tool("read", "Read a page",
            "Reads a web page as Markdown. With `url`, opens it, in a new tab with `new_tab`. A page that fits the budget comes whole; a longer one as its contents (numbered sections with their size in tokens) and its beginning. Then ask for `section`, or go on with `from`. Text that the page hides from people is left out.",
            json!({
                "url": { "type": "string", "description": "An address, starting with https:// or http://. Left out: the page that is open." },
                "section": { "type": "integer", "minimum": 1, "description": "One section, by its number in the contents." },
                "from": { "type": "integer", "minimum": 0, "description": "Where to go on from, as the part before said." },
                "all": { "type": "boolean", "description": "The menus, header and footer too." },
                "links": { "type": "boolean", "description": "List the addresses of the links in the answer." },
                "live": { "type": "boolean", "description": "Run the page's scripts even if it reads well without them." },
                "new_tab": { "type": "boolean" }, "tab": tab, "budget": budget,
            }), json!([]), true),
        tool("find", "Find in a page",
            "Finds the passages of the open page that mention some words, with the section each is in. Cheaper than reading a long page.",
            json!({ "query": { "type": "string" }, "tab": tab, "budget": budget }), json!(["query"]), true),
        tool("act", "Act on a page",
            "Clicks, types, chooses, or moves in a page, then answers with what changed, or with the new page. `target` is a label from the last reading: L4, B2, F1.",
            json!({
                "do": { "type": "string", "enum": ["click", "type", "choose", "press", "scroll_down", "back", "forward", "reload"] },
                "target": { "type": "string", "description": "For click, type and choose." },
                "text": { "type": "string", "description": "What to type (in place of what is there), the option to choose, or the key to press, such as Escape or Control+a." },
                "enter": { "type": "boolean", "description": "Press Enter after typing." },
                "tab": tab, "budget": budget,
            }), json!(["do"]), false),
        tool("tabs", "List or close tabs",
            "Your tabs, and those the person shares with you (u1, …), signed in as them. With `close`, closes one of yours.",
            json!({ "close": { "type": "string" } }), json!([]), true),
        tool("screenshot", "Look at a page", "A picture of the open page as it looks now. Costs about 1,500 tokens: for what text cannot tell.", json!({ "tab": tab }), json!([]), true),
    ])
}

struct Tab {
    name: String,
    page: Page,
    html: String,
    live: Option<Live>,
    how: &'static str,
}

impl Tab {
    fn fill(&mut self, o: Opened) {
        (self.page, self.html, self.live, self.how) = (o.page, o.html, o.live, o.how);
    }
}

/// What one agent has open.
pub struct Tools {
    allow_private: bool,
    tabs: Vec<Tab>,
    next: u32,
    /// The tab used last, by name.
    current: String,
    /// The last reading of each tab that the person shares.
    shared: HashMap<String, Page>,
}

type Said = Result<Value, String>;

fn text(text: String) -> Value {
    json!({ "type": "text", "text": text })
}

impl Tools {
    pub fn new(allow_private: bool) -> Tools {
        Tools { allow_private, tabs: Vec::new(), next: 1, current: String::new(), shared: HashMap::new() }
    }

    pub fn call(&mut self, name: &str, asked: &Value) -> Option<Said> {
        Some(match name {
            "read" => self.read(asked).map(text),
            "find" => self.find(asked).map(text),
            "act" => self.act(asked).map(text),
            "tabs" => self.list_tabs(asked).map(text),
            "screenshot" => self.screenshot(asked),
            _ => return None,
        })
    }

    // --- Tabs

    /// The tab that a call names, or the one used last, which becomes the current one.
    fn pick(&mut self, asked: &Value) -> Result<String, String> {
        let name = asked["tab"].as_str().unwrap_or(&self.current).to_string();
        if name.is_empty() {
            return Err("no page is open: call read with a url".into());
        }
        if !name.starts_with('u') && !self.tabs.iter().any(|t| t.name == name) {
            return Err(format!("there is no tab {name}: tabs lists them"));
        }
        self.current = name.clone();
        Ok(name)
    }

    fn mine(&mut self, name: &str) -> Option<&mut Tab> {
        self.tabs.iter_mut().find(|t| t.name == name)
    }

    /// The browser of a tab that the person shares, checked each time: they can stop sharing at any moment.
    fn theirs(name: &str) -> Result<i32, String> {
        let shared = ask(window::shared)?;
        let tab = shared.into_iter().find(|t| format!("u{}", t.0) == name).ok_or_else(|| format!("the person does not share a tab {name} now"))?;
        if tab.3 == 0 { Err(format!("tab {name} is asleep: ask the person to bring it to the front")) } else { Ok(tab.3) }
    }

    fn page(&mut self, name: &str) -> Result<&Page, String> {
        if name.starts_with('u') {
            if !self.shared.contains_key(name) {
                let (page, _) = agent::snapshot(Self::theirs(name)?, false)?;
                self.shared.insert(name.into(), page);
            }
            return Ok(&self.shared[name]);
        }
        self.mine(name).map(|t| &t.page).ok_or_else(|| format!("there is no tab {name}"))
    }

    fn open(&mut self, url: &str, live: bool, new: bool) -> Result<String, String> {
        let opened = agent::open(url, live, self.allow_private)?;
        let current = self.current.clone();
        let name = match self.mine(&current) {
            Some(tab) if !new => {
                tab.fill(opened);
                current
            }
            _ => {
                let name = format!("t{}", self.next);
                self.next += 1;
                let mut tab = Tab { name: name.clone(), page: Page::default(), html: String::new(), live: None, how: "" };
                tab.fill(opened);
                self.tabs.push(tab);
                name
            }
        };
        let awake: Vec<usize> = (0..self.tabs.len()).filter(|&i| self.tabs[i].live.is_some() && self.tabs[i].name != name).collect();
        for &i in awake.iter().rev().skip(AWAKE - 1) {
            self.tabs[i].live = None;
        }
        self.current = name.clone();
        Ok(name)
    }

    fn list_tabs(&mut self, asked: &Value) -> Result<String, String> {
        if let Some(name) = asked["close"].as_str() {
            let at = self.tabs.iter().position(|t| t.name == name).ok_or_else(|| format!("{name} is not a tab of yours"))?;
            self.tabs.remove(at);
            if self.current == name {
                self.current = self.tabs.last().map(|t| t.name.clone()).unwrap_or_default();
            }
        }
        let mut out = String::new();
        for t in &self.tabs {
            let mark = if t.name == self.current { " (current)" } else { "" };
            out.push_str(&format!("{}{mark}: {} — {}\n", t.name, t.page.title, t.page.url));
        }
        for (id, title, url, browser) in ask(window::shared)? {
            out.push_str(&format!("u{id} (the person's{}): {title} — {url}\n", if browser == 0 { ", asleep" } else { "" }));
        }
        Ok(if out.is_empty() { "No tabs are open.".into() } else { out })
    }

    // --- Reading

    fn read(&mut self, asked: &Value) -> Result<String, String> {
        let budget = budget(asked);
        let whole = asked["all"] == true;
        let mut fresh = false;
        let name = match asked["url"].as_str() {
            Some(url) => {
                fresh = true;
                if asked["tab"].is_string() {
                    self.pick(asked)?;
                }
                self.open(url, asked["live"] == true, asked["new_tab"] == true)?
            }
            None => self.pick(asked)?,
        };
        let goes_on = asked["from"].is_u64() || asked["section"].is_u64();
        if name.starts_with('u') {
            if !goes_on || !self.shared.contains_key(&name) {
                let (page, _) = agent::snapshot(Self::theirs(&name)?, whole)?;
                self.shared.insert(name.clone(), page);
                tell_person(&name, "read the page".into());
            }
        } else if let Some(tab) = self.mine(&name) {
            if asked["live"] == true && tab.live.is_none() {
                let url = tab.page.url.clone();
                self.open(&url, true, false)?;
            } else if let Some(live) = &tab.live && (whole || (!fresh && !goes_on)) {
                (tab.page, tab.html) = agent::snapshot(live.browser, whole)?;
            } else if whole && !tab.html.is_empty() {
                tab.page = Page::from_html(&tab.html, &tab.page.url, true);
            }
        }
        let how = self.mine(&name).map_or("the person's own tab", |t| t.how);
        let page = self.page(&name)?;
        let links = asked["links"] == true;
        match (asked["section"].as_u64(), asked["from"].as_u64()) {
            (Some(n), from) => {
                let section = (n as usize).checked_sub(1).and_then(|i| page.sections.get(i));
                let section = section.ok_or_else(|| format!("there is no section {n}: the page has {}", page.sections.len()))?;
                let from = from.map_or(section.start, |f| (f as usize).clamp(section.start, section.end));
                Ok(part(page, from, section.end, budget, links, Some(n)))
            }
            (None, Some(from)) => Ok(part(page, from as usize, usize::MAX, budget, links, None)),
            (None, None) => Ok(beginning(page, &name, how, budget, links)),
        }
    }

    fn find(&mut self, asked: &Value) -> Result<String, String> {
        let query = asked["query"].as_str().ok_or("say what to find in `query`")?;
        let name = self.pick(asked)?;
        Ok(self.page(&name)?.find(query, budget(asked)))
    }

    fn screenshot(&mut self, asked: &Value) -> Said {
        let name = self.pick(asked)?;
        let browser = self.awake(&name)?;
        tell_person(&name, "took a picture of the page".into());
        Ok(json!({ "type": "image", "mimeType": "image/jpeg", "data": agent::screenshot(browser)? }))
    }

    /// The browser of a tab, started if the page was only read.
    fn awake(&mut self, name: &str) -> Result<i32, String> {
        if name.starts_with('u') {
            return Self::theirs(name);
        }
        let tab = self.mine(name).ok_or("that tab is closed")?;
        if let Some(live) = &tab.live {
            return Ok(live.browser);
        }
        let url = tab.page.url.clone();
        self.open(&url, true, false)?;
        self.mine(name).and_then(|t| t.live.as_ref()).map(|l| l.browser).ok_or("the page could not be run".into())
    }

    // --- Acting

    fn act(&mut self, asked: &Value) -> Result<String, String> {
        let budget = budget(asked);
        let name = self.pick(asked)?;
        let what = asked["do"].as_str().unwrap_or_default();
        let words = asked["text"].as_str().map(str::to_string);
        let target = match (what, asked["target"].as_str()) {
            ("click" | "type" | "choose", None) => return Err(format!("say in `target` what to {what}: a label such as F1")),
            ("click" | "type" | "choose", Some(label)) => {
                let page = self.page(&name)?;
                Some(page.target(label).map(|(n, t)| (n, t.clone())).ok_or_else(|| format!("the last reading of {name} has no {label}"))?)
            }
            _ => None,
        };
        let live = name.starts_with('u') || self.mine(&name).is_some_and(|t| t.live.is_some());
        if !live {
            // A page that was only read: a link needs no browser, the rest does, and then has other labels.
            if let Some((_, t)) = target.as_ref().filter(|(_, t)| what == "click" && t.kind == Kind::Link) {
                let url = t.url.clone();
                let name = self.open(&url, false, false)?;
                let how = self.mine(&name).map_or("", |t| t.how);
                return Ok(beginning(self.page(&name)?, &name, how, budget, false));
            }
            if target.is_some() {
                self.awake(&name)?;
                let page = self.page(&name)?;
                return Ok(format!("Nothing was done yet: the page had only been read. Now it runs, and its labels are these; act again.\n\n{}", beginning(page, &name, "after its scripts ran", budget, false)));
            }
        }
        let need = |name: &str| words.clone().ok_or_else(|| format!("say in `text` {name}"));
        let element = target.map(|t| t.0).unwrap_or(0);
        let action = match what {
            "click" => Action::Click(element),
            "type" => Action::Type { field: element, text: need("what to type")?, enter: asked["enter"] == true },
            "choose" => Action::Choose { field: element, option: need("which option")? },
            "press" => Action::Press(need("which key")?),
            "scroll_down" => Action::ScrollDown,
            "back" => Action::Back,
            "forward" => Action::Forward,
            "reload" => Action::Reload,
            _ => return Err("`do` is one of click, type, choose, press, scroll_down, back, forward, reload".into()),
        };
        let browser = self.awake(&name)?;
        let before = self.page(&name)?.clone();
        let on = before.name_of(asked["target"].as_str().unwrap_or_default());
        tell_person(&name, match what {
            "click" => format!("clicked “{on}”"),
            // Not what: it may be a password.
            "type" => format!("typed in {on}"),
            "choose" => format!("chose in {on}"),
            "press" => format!("pressed {}", asked["text"].as_str().unwrap_or_default()),
            "scroll_down" => "scrolled down".into(),
            "reload" => "loaded the page again".into(),
            _ => format!("went {what}"),
        });
        let outcome = agent::act(browser, action)?;
        let (page, html) = agent::snapshot(browser, !before.trimmed)?;
        let mut out = String::new();
        for said in outcome.said {
            out.push_str(&format!("The page said in a dialog, which was dismissed: \"{}\"\n", said.chars().take(300).collect::<String>()));
        }
        let moved = page.url.split('#').next() != before.url.split('#').next();
        out.push_str(&if moved { beginning(&page, &name, "after its scripts ran", budget, false) } else { changes(&before, &page, budget) });
        if name.starts_with('u') {
            self.shared.insert(name, page);
        } else if let Some(tab) = self.mine(&name) {
            (tab.page, tab.html, tab.how) = (page, html, "after its scripts ran");
        }
        for url in outcome.popups.into_iter().take(1) {
            match self.open(&url, true, true) {
                Ok(new) => out.push_str(&format!("\nIt opened a new tab, now the current one.\n\n{}", beginning(self.page(&new)?, &new, "after its scripts ran", budget / 2, false))),
                Err(why) => out.push_str(&format!("\nIt opened {url} in a new tab, which failed: {why}\n")),
            }
        }
        Ok(out)
    }
}

/// What an agent does in a tab of the person's is said in their window.
fn tell_person(tab: &str, what: String) {
    if let Some(id) = tab.strip_prefix('u').and_then(|n| n.parse().ok()) {
        on_ui(move || window::used(id, what));
    }
}

fn budget(asked: &Value) -> usize {
    asked["budget"].as_u64().map_or(BUDGET, |b| (b as usize).clamp(200, LARGEST))
}

/// A page's first answer: what it is, and all of it, or its contents and its beginning.
fn beginning(page: &Page, name: &str, how: &str, budget: usize, links: bool) -> String {
    let size = tokens(&page.text);
    let mut out = format!("Title: {}\nURL: {}\nTab {name}, {how}, about {size} tokens", page.title, page.url);
    if page.trimmed {
        out.push_str("; menus and footer left out (all=true shows them)");
    }
    out.push_str("\n\n");
    if page.text.trim().is_empty() {
        return out + "(The page shows no text. It may refuse visitors that are not people; screenshot shows what is there.)\n";
    }
    let left = budget.saturating_sub(tokens(&out));
    if size > left && page.sections.len() > 1 {
        out.push_str(&format!("Contents (read section=N):\n{}\n---\n", page.contents(left * 2 / 5)));
    }
    let left = budget.saturating_sub(tokens(&out)).max(100);
    out + &part(page, 0, usize::MAX, left, links, None)
}

fn part(page: &Page, from: usize, end: usize, budget: usize, links: bool, section: Option<u64>) -> String {
    let (text, next) = page.part(from, end, budget);
    let mut out = text.to_string();
    if let Some(next) = next {
        let section = section.map(|n| format!("section={n} ")).unwrap_or_default();
        out.push_str(&format!("\n[There is more: read {section}from={next}]\n"));
    }
    if links {
        out.push('\n');
        let mut told = HashSet::new();
        for label in text.split("][").skip(1).filter_map(|r| r.split(']').next()) {
            if let Some((_, target)) = page.target(label).filter(|(n, t)| !t.url.is_empty() && told.insert(*n)) {
                out.push_str(&format!("[{label}]: {}\n", target.url));
            }
        }
    }
    out
}

/// The lines that a page did not have before.
fn changes(before: &Page, page: &Page, budget: usize) -> String {
    let old: HashSet<&str> = before.text.lines().collect();
    let new: Vec<&str> = page.text.lines().filter(|l| !l.trim().is_empty() && !old.contains(l)).collect();
    let now: HashSet<&str> = page.text.lines().collect();
    let gone = before.text.lines().filter(|l| !l.trim().is_empty() && !now.contains(l)).count();
    if new.is_empty() {
        return format!("Done. The page is the same{}.\n", if gone > 0 { format!(", but {gone} lines are gone") } else { String::new() });
    }
    let mut out = format!("Done. {} lines are new, {gone} are gone:\n\n", new.len());
    for (i, line) in new.iter().enumerate() {
        if tokens(&out) + tokens(line) > budget {
            out.push_str(&format!("\n[{} more new lines: read the page]\n", new.len() - i));
            break;
        }
        out.push_str(line);
        out.push('\n');
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn answers_keep_to_their_budget() {
        let html: String = (0..400).map(|i| format!("<h2>Part {i}</h2><p>{}</p>", "words and more words ".repeat(20))).collect();
        let page = Page::from_html(&html, "https://s.example/", false);
        for budget in [200, 1000, 4000, 9500] {
            let said = tokens(&beginning(&page, "t1", "read", budget, false));
            assert!(said <= budget + 150, "{said} for {budget}");
        }
        assert!(beginning(&page, "t1", "read", 4000, false).contains("Contents (read section=N)"));
    }

    #[test]
    fn a_part_lists_only_its_own_links() {
        let page = Page::from_html("<p><a href=/a>A</a><p><a href=/b>B</a> <a href=/a>A</a>", "https://s.example/", false);
        let said = part(&page, 0, 8, 100, true, None);
        assert!(said.ends_with("[L1]: https://s.example/a\n") && !said.contains("/b"), "{said}");
    }

    #[test]
    fn only_what_changed_is_told() {
        let read = |h: &str| Page::from_html(h, "https://s.example/", false);
        let said = changes(&read("<p>One<p>Two"), &read("<p>One<p>Three"), 500);
        assert_eq!(said, "Done. 1 lines are new, 1 are gone:\n\nThree\n");
        assert!(changes(&read("<p>One"), &read("<p>One"), 500).contains("the same"));
    }

    #[test]
    fn every_tool_listed_is_there() {
        let mut tools = Tools::new(false);
        for tool in list().as_array().unwrap().iter().filter(|t| t["name"] != "tabs") {
            assert!(tools.call(tool["name"].as_str().unwrap(), &json!({})).is_some());
        }
        assert!(tools.call("nothing", &json!({})).is_none());
    }
}
