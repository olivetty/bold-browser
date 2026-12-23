//! Tabs: opening, closing, leaving and coming back.

use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant};

use cef::*;
use serde_json::{Value, json};

use super::{HISTORY, HISTORY_PAGE, READER, front, mini, ours, paint, tab, tell, tell_bar, view, with};
use crate::browser::Role;
use crate::glue::{on_ui, on_ui_after, owned, string};
use crate::agent;

#[derive(Clone, Default)]
pub struct Tab {
    pub id: u32,
    pub url: String,
    pub title: String,
    pub icon: String,
    pub loading: bool,
    /// When the page began to load, and how long it took.
    pub began: Option<Instant>,
    pub took: Option<Duration>,
    pub back: bool,
    pub forward: bool,
    /// Shown as an agent reads it.
    pub reader: bool,
    /// The person lets the agent use it.
    pub shared: bool,
    /// What an agent did in it last, and when.
    pub used: Option<(String, Instant)>,
    /// Awake although another tab is in front: it plays, or holds text that would be lost.
    pub kept: bool,
    /// It plays aloud, though left.
    pub plays: bool,
    /// The frame that has its video, `None` for the page itself, if it has one.
    pub film: Option<Option<String>>,
    pub view: Option<BrowserView>,
    pub browser: i32,
    /// Where the page was scrolled to, until it is there again.
    pub place: Option<(f64, f64)>,
    /// How its next page was asked for, if that is a visit: `true` by its address.
    pub due: Option<bool>,
    /// The page did not open.
    pub failed: bool,
    /// When it was last in front: the higher, the later.
    pub seen: u64,
    /// The pages before this one, from before the tab last slept.
    pub before: Vec<String>,
}

/// How long a tab shows that an agent is at work in it.
const BUSY: Duration = Duration::from_secs(3);

impl Tab {
    pub fn name(&self) -> String {
        if self.title.is_empty() { self.url.clone() } else { self.title.clone() }
    }

    /// The tab as the toolbar draws it.
    pub fn drawn(&self) -> Value {
        json!({
            "id": self.id, "title": self.name(), "url": self.url, "icon": self.icon, "loading": self.loading, "awake": self.view.is_some(),
            "reader": self.reader, "shared": self.shared, "used": self.used.as_ref().map(|u| u.0.as_str()), "busy": self.used.as_ref().is_some_and(|u| u.1.elapsed() < BUSY), "back": self.back || !self.before.is_empty(), "forward": self.forward,
        })
    }

    /// The same tab with nothing running.
    pub fn asleep(&self) -> Tab {
        Tab { view: None, browser: 0, loading: false, back: false, forward: false, kept: false, plays: false, film: None, shared: false, used: None, ..self.clone() }
    }
}

/// Opens `url` in a new tab after the one in front; empty for a blank one, ready to type in.
pub fn open(url: &str, in_front: bool) {
    if !super::is_open() {
        return super::show(Some(url.into()));
    }
    let at = with(|s| {
        s.next += 1;
        let new = Tab { id: s.next, url: url.into(), due: Some(false), ..Tab::default() };
        let at = if s.tabs.is_empty() { 0 } else { s.front + 1 };
        s.tabs.insert(at, new);
        at
    });
    if in_front || with(|s| s.tabs.len() == 1) {
        show(at);
    } else {
        paint();
    }
}

/// Brings tab `to` to the front, and puts the one left to sleep.
pub fn show(to: usize) {
    let (old, new) = with(|s| {
        let old = s.tabs.get(s.front).map(|t| t.id);
        s.front = to.min(s.tabs.len().saturating_sub(1));
        s.turn += 1;
        let turn = s.turn;
        (old, s.tabs.get_mut(s.front).map(|t| { t.seen = turn; t.id }))
    });
    wake_front();
    // Its page has left the window already when the tab was closed.
    if let Some(old) = old.filter(|_| old != new) {
        let view = tab(old, |t| t.view.clone()).flatten();
        if let Some(view) = view {
            View::from(&view).set_visible(0);
            leave(old);
        }
    }
}

pub fn wake_front() {
    let Some(id) = front() else { return };
    let (have, url, reader) = tab(id, |t| (t.view.clone(), t.url.clone(), t.reader)).unwrap_or_default();
    if have.is_none() && !url.is_empty() {
        let new = match (reader, url == HISTORY) {
            (_, true) => view(Role::History(id), &ours(HISTORY_PAGE)),
            (true, _) => view(Role::Reader(id), &ours(READER)),
            _ => view(Role::Page(id), &url),
        };
        if let (Some(view), Some(content)) = (new, with(|s| s.content.clone())) {
            tab(id, |t| (t.view, t.loading) = (Some(view.clone()), true));
            content.add_child_view(Some(&mut View::from(&view)));
            content.layout();
        }
    }
    if let Some(view) = tab(id, |t| { (t.kept, t.plays) = (false, false); t.view.clone() }).flatten() {
        let view = View::from(&view);
        view.set_visible(1);
        view.request_focus();
    }
    paint();
    if url.is_empty() {
        super::commands::type_address();
    }
}

/// The pages before the one shown, asked for while the browser still knows them.
fn pages_before(view: &BrowserView) -> Vec<String> {
    wrap_navigation_entry_visitor! {
        struct Past { pages: Arc<Mutex<Vec<String>>> }
        impl NavigationEntryVisitor {
            fn visit(&self, entry: Option<&mut NavigationEntry>, current: i32, _index: i32, _total: i32) -> i32 {
                if current != 0 { return 0 }
                if let Some(entry) = entry { self.pages.lock().unwrap().push(owned(entry.url())) }
                1
            }
        }
    }
    let pages = Arc::new(Mutex::new(Vec::new()));
    if let Some(host) = view.browser().and_then(|b| b.host()) {
        host.navigation_entries(Some(&mut Past::new(pages.clone())), 0);
    }
    std::mem::take(&mut *pages.lock().unwrap())
}

/// Puts a tab to sleep once its page has said where it was, or why it should stay awake: it plays something aloud,
/// or holds text typed and not sent.
pub fn leave(id: u32) {
    if tab(id, |t| t.reader) == Some(true) {
        return sleep(id);
    }
    mini::ask(id, move |said| {
        // Back already, before the page had answered.
        if front() == Some(id) { return }
        tab(id, |t| mini::keep(t, &said, true));
        sleep(id);
        paint();
    });
    // A page that hangs does not get to stay.
    on_ui_after(2000, move || sleep(id));
}

pub fn sleep(id: u32) {
    if front() == Some(id) && !with(|s| s.hidden) {
        return;
    }
    let view = tab(id, |t| if t.kept { None } else { t.view.clone() }).flatten();
    let Some(view) = view else { return };
    let before = pages_before(&view);
    tab(id, |t| {
        t.before.extend(before);
        *t = Tab { shared: t.shared, ..t.asleep() };
    });
    retire(view);
    paint();
}

/// Takes a view out of the window. Its browser ends with it.
pub fn retire(view: BrowserView) {
    View::from(&view).set_visible(0);
    with(|s| s.leaving.push(view));
    on_ui(|| {
        let (content, views) = with(|s| (s.content.clone(), std::mem::take(&mut s.leaving)));
        if let Some(content) = content {
            views.iter().for_each(|v| content.remove_child_view(Some(&mut View::from(v))));
        }
    });
}

pub fn close(id: u32) {
    let Some(at) = with(|s| s.tabs.iter().position(|t| t.id == id)) else { return };
    let was_front = front() == Some(id);
    let (old, left) = with(|s| {
        let old = s.tabs.remove(at);
        if at < s.front {
            s.front -= 1;
        }
        if !old.url.is_empty() {
            s.closed.push(old.asleep());
        }
        (old, s.tabs.len())
    });
    if let Some(view) = old.view {
        retire(view);
    }
    if left == 0 {
        mini::quit();
    } else if was_front {
        show(at.min(left - 1));
    } else {
        paint();
    }
}

pub fn reopen() {
    let at = with(|s| {
        let mut old = s.closed.pop()?;
        s.next += 1;
        old.id = s.next;
        let at = (s.front + 1).min(s.tabs.len());
        s.tabs.insert(at, old);
        Some(at)
    });
    if let Some(at) = at {
        show(at);
    }
}

pub fn drag(id: u32, to: usize) {
    with(|s| {
        let Some(from) = s.tabs.iter().position(|t| t.id == id) else { return };
        let front = s.tabs[s.front].id;
        let moved = s.tabs.remove(from);
        s.tabs.insert(to.min(s.tabs.len()), moved);
        s.front = s.tabs.iter().position(|t| t.id == front).unwrap_or(0);
    });
    paint();
}

/// Goes to `url` in the tab in front.
pub fn go(url: &str) {
    let Some(id) = front() else { return open(url, true) };
    // Between a page of ours and one of the web: another browser, that listens to it or does not.
    let from = tab(id, |t| t.url.clone()).unwrap_or_default();
    if (from == HISTORY) != (url == HISTORY) && !from.is_empty() {
        let view = tab(id, |t| t.view.take()).flatten();
        let before = view.as_ref().map(pages_before).unwrap_or_default();
        tab(id, |t| {
            t.before.extend(before);
            if t.before.last() != Some(&from) { t.before.push(from) }
            *t = Tab { url: url.into(), title: String::new(), icon: String::new(), place: None, reader: false, shared: false, ..t.asleep() };
        });
        if let Some(view) = view { retire(view) }
        return wake_front();
    }
    let (view, reader) = tab(id, |t| {
        if t.reader && t.url != url && !t.url.is_empty() {
            t.before.push(t.url.clone());
        }
        t.place = None;
        (t.view.clone(), t.reader)
    })
    .unwrap_or_default();
    match view {
        Some(view) if !reader => {
            if let Some(frame) = view.browser().and_then(|b| b.main_frame()) {
                frame.load_url(Some(&string(url)));
            }
            View::from(&view).request_focus();
        }
        Some(_) => {
            tab(id, |t| (t.url, t.title, t.icon) = (url.into(), String::new(), String::new()));
            read(id);
        }
        None => {
            tab(id, |t| t.url = url.into());
            wake_front();
        }
    }
}

/// The same, asked for by the person: such a visit counts more.
pub fn go_typed(url: &str) {
    if let Some(id) = front() { tab(id, |t| t.due = Some(true)); }
    go(url);
}

pub fn open_typed(url: &str, in_front: bool) {
    open(url, in_front);
    let id = with(|s| s.next);
    tab(id, |t| t.due = Some(true));
}

pub fn back() {
    let Some(id) = front() else { return };
    let (view, can, reader) = tab(id, |t| (t.view.clone(), t.back, t.reader)).unwrap_or_default();
    match view.and_then(|v| v.browser()) {
        Some(browser) if can && !reader => browser.go_back(),
        _ => {
            if let Some(url) = tab(id, |t| t.before.pop()).flatten() {
                let depth = tab(id, |t| t.before.len()).unwrap_or(0);
                go(&url);
                tab(id, |t| t.before.truncate(depth));
            }
        }
    }
}

/// Between the page and what an agent reads of it.
pub fn switch_view() {
    let Some(id) = front().filter(|id| tab(*id, |t| t.url == HISTORY) != Some(true)) else { return };
    let view = tab(id, |t| {
        t.reader = !t.reader;
        (t.back, t.forward, t.loading, t.kept) = (false, false, false, false);
        t.view.take()
    })
    .flatten();
    if let Some(view) = view {
        let before = pages_before(&view);
        tab(id, |t| t.before.extend(before));
        retire(view);
    }
    wake_front();
}

/// Reads the page of an Agent view as an agent would, apart from the person's own cookies, and shows it.
pub fn read(id: u32) {
    let Some(url) = tab(id, |t| { t.loading = true; t.url.clone() }) else { return };
    paint();
    thread::spawn(move || {
        let read = agent::look(&url);
        on_ui(move || {
            // The person may have gone elsewhere since.
            let Some(Some(view)) = tab(id, |t| (t.url == url && t.reader).then(|| { t.loading = false; t.view.clone() }).flatten()) else { return };
            let shown = match read {
                Ok((page, how)) => {
                    tab(id, |t| t.title = page.title.clone());
                    let links: serde_json::Map<String, Value> = page.targets.iter().filter(|(_, t)| !t.url.is_empty()).map(|(n, t)| (n.to_string(), t.url.clone().into())).collect();
                    json!({ "title": page.title, "text": page.text, "links": links, "tokens": crate::page::tokens(&page.text), "how": how, "hidden": page.hidden, "trimmed": page.trimmed })
                }
                Err(error) => json!({ "error": error }),
            };
            tell(&view, &format!("draw({shown})"));
            paint();
        });
    });
}

pub fn share() {
    if let Some(id) = front().filter(|id| tab(*id, |t| t.url == HISTORY) != Some(true)) {
        let shared = tab(id, |t| { t.shared = !t.shared; t.used = None; t.shared });
        tell_bar("say", json!(if shared == Some(true) { "Agents can now read and use this tab, as you" } else { "Agents can no longer use this tab" }));
        paint();
    }
}

/// An agent did something in a tab of the person's: they see where, and what.
pub fn used(id: u32, what: String) {
    if tab(id, |t| t.used = Some((what.clone(), Instant::now()))).is_some() {
        tell_bar("say", json!(format!("Agent {what}")));
        paint();
        on_ui_after(BUSY.as_millis() as i64 + 50, paint);
    }
}

/// The tabs that the person lets agents use: number, title, address, and the browser if it is awake.
pub fn shared() -> Vec<(u32, String, String, i32)> {
    with(|s| s.tabs.iter().filter(|t| t.shared).map(|t| (t.id, t.name(), t.url.clone(), if t.reader { 0 } else { t.browser })).collect())
}
