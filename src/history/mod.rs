//! The pages a person has been to, on this computer only: which to offer for what they type, and when they were there.
//!
//! All of it is in memory, and in a file where each visit is a line. A page has one number for how much it is used, that
//! never needs to be worked out anew: the day on which its visits, each worth half after a month, are worth one.

mod icons;
mod text;

use std::collections::HashMap;
use std::fs::{self, File, OpenOptions};
use std::hash::{BuildHasher, BuildHasherDefault, DefaultHasher};
use std::io::Write;
use std::os::unix::fs::OpenOptionsExt;
use std::sync::{Mutex, MutexGuard};
use std::time::{SystemTime, UNIX_EPOCH};

use serde_json::{Value, json};
use url::Url;

use crate::{address, paths};
pub use icons::{icon, keep_icon};
pub use text::{Text, Words, bare, fold};

const DAY: u32 = 86400;
/// How long a visit is kept, and how many pages at most.
const KEPT: u32 = 365 * DAY;
const PAGES: usize = 50_000;
/// Two visits to a page within this time are one: some pages change their own address all the time.
const SAME: u32 = 600;
const LONGEST: usize = 2000;

/// What a visit is worth: the person asked for the page by its address, or followed a link.
pub const TYPED: f64 = 2.0;
pub const LINK: f64 = 1.0;
/// The most that earlier choices add to a page: after two, it is before any other.
const CHOSEN: f64 = 8.0;

/// A count that halves in 30 days, as the day on which it is one.
#[derive(Clone, Copy, PartialEq, PartialOrd)]
pub struct Decayed(f32);

impl Decayed {
    const NONE: Decayed = Decayed(f32::NEG_INFINITY);
    const HALF: f64 = 30.0;

    pub fn at(self, now: u32) -> f64 {
        ((self.0 as f64 - days(now)) / Decayed::HALF).exp2()
    }

    fn add(&mut self, more: f64, now: u32) {
        self.0 = (days(now) + Decayed::HALF * (self.at(now) + more).log2()) as f32;
    }
}

fn days(time: u32) -> f64 {
    time as f64 / DAY as f64
}

pub fn now() -> u32 {
    SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_secs() as u32)
}

pub struct Page {
    pub url: Box<str>,
    pub title: Box<str>,
    /// What was searched for, if it is a page of results: it is offered as a search.
    pub search: bool,
    pub text: text::Text,
    pub used: Decayed,
    /// The same, only of the times it was asked for by its address.
    pub typed: Decayed,
    pub last: u32,
}

/// What was chosen after typing `text`.
struct Pick {
    text: Box<str>,
    page: u32,
    count: Decayed,
}

#[derive(Default)]
pub struct Book {
    pub pages: Vec<Page>,
    /// The page of each address, by the hash of its `key`.
    at: HashMap<u64, u32>,
    /// When, which page, and whether it was asked for by its address.
    visits: Vec<(u32, u32, bool)>,
    picks: Vec<Pick>,
}

static BOOK: Mutex<Option<Book>> = Mutex::new(None);

/// The history, read from the disk the first time.
pub fn book() -> impl std::ops::DerefMut<Target = Book> {
    struct Open(MutexGuard<'static, Option<Book>>);
    impl std::ops::Deref for Open {
        type Target = Book;
        fn deref(&self) -> &Book { self.0.as_ref().unwrap() }
    }
    impl std::ops::DerefMut for Open {
        fn deref_mut(&mut self) -> &mut Book { self.0.as_mut().unwrap() }
    }
    let mut held = BOOK.lock().unwrap_or_else(|e| e.into_inner());
    held.get_or_insert_with(Book::open);
    Open(held)
}

/// Addresses that are one page have one key.
pub fn key(url: &str) -> Box<str> {
    if let Some(words) = address::searched(url) { return format!("?{}", fold(&words)).into() }
    let (url, part) = url.split_once('#').unwrap_or((url, ""));
    let (url, query) = url.split_once('?').unwrap_or((url, ""));
    let mut key = bare(url).trim_end_matches('/').to_string();
    // What tells a site where a click came from.
    let follows = |p: &&str| ["utm_", "gclid=", "fbclid=", "msclkid=", "mc_eid=", "igshid="].iter().any(|t| p.starts_with(t));
    let kept: Vec<&str> = query.split('&').filter(|p| !p.is_empty() && !follows(p)).collect();
    if !kept.is_empty() { key += &format!("?{}", kept.join("&")) }
    // A page inside the page, as some applications have.
    if part.starts_with(['/', '!']) { key += &format!("#{part}") }
    key.into()
}

fn hash(url: &str) -> u64 {
    BuildHasherDefault::<DefaultHasher>::default().hash_one(key(url))
}

/// The address as it is kept: without a name and a password in it. `None` for what is not a page of the web.
fn kept(url: &str) -> Option<String> {
    if url.len() > LONGEST { return None }
    let mut url = Url::parse(url).ok().filter(|u| matches!(u.scheme(), "http" | "https"))?;
    let _ = (url.set_username(""), url.set_password(None));
    Some(match address::searched(url.as_str()) {
        Some(words) => address::search(&words),
        None => url.into(),
    })
}

impl Book {
    fn open() -> Book {
        let mut book = Book::default();
        let text = fs::read_to_string(paths::history()).unwrap_or_default();
        let oldest = now().saturating_sub(KEPT);
        let mut dropped = false;
        for line in text.lines() {
            match serde_json::from_str::<Value>(line) {
                Ok(line) if line["t"].as_u64().is_none_or(|t| t as u32 >= oldest) => book.read(&line),
                _ => dropped = true,
            }
        }
        if book.pages.len() > PAGES {
            let mut used: Vec<f32> = book.pages.iter().map(|p| p.used.0).collect();
            let (_, least, _) = used.select_nth_unstable_by(PAGES * 9 / 10, |a, b| b.total_cmp(a));
            let least = *least;
            book = book.without(|page, _| page.used.0 < least);
            dropped = true;
        }
        if dropped || !(text.is_empty() || text.ends_with('\n')) { book.save() }
        book
    }

    fn read(&mut self, line: &Value) {
        let Some(url) = line["u"].as_str() else { return };
        let title = line["n"].as_str().unwrap_or_default();
        if let Some(typed) = line["p"].as_str() {
            let (Some(page), Some(day)) = (self.at.get(&hash(url)).copied(), line["d"].as_f64()) else { return };
            self.set_pick(typed, page, Decayed(day as f32));
        } else if let Some(time) = line["t"].as_u64() {
            self.add(url, title, time as u32, line["a"] == true);
        } else {
            self.name(url, title);
        }
    }

    /// Whether it is a visit, and not the same one again.
    fn add(&mut self, url: &str, title: &str, time: u32, typed: bool) -> bool {
        let page = *self.at.entry(hash(url)).or_insert_with(|| {
            self.pages.push(Page { url: "".into(), title: "".into(), search: address::searched(url).is_some(), text: text::Text::new("", ""), used: Decayed::NONE, typed: Decayed::NONE, last: 0 });
            self.pages.len() as u32 - 1
        });
        let known = &mut self.pages[page as usize];
        let again = time.saturating_sub(known.last) < SAME;
        if *known.url != *url || (!title.is_empty() && *known.title != *title) {
            known.url = url.into();
            if !title.is_empty() { known.title = title.into() }
            known.text = known.found_by();
        }
        if again && !typed { return false }
        if !again { known.used.add(if typed { TYPED } else { LINK }, time) }
        if typed { known.typed.add(TYPED, time) }
        known.last = time;
        self.visits.push((time, page, typed));
        true
    }

    fn name(&mut self, url: &str, title: &str) -> bool {
        let Some(page) = self.at.get(&hash(url)).map(|p| &mut self.pages[*p as usize]) else { return false };
        if title.is_empty() || *page.title == *title { return false }
        page.title = title.into();
        page.text = page.found_by();
        true
    }

    fn set_pick(&mut self, typed: &str, page: u32, count: Decayed) {
        match self.picks.iter_mut().find(|p| p.page == page && *p.text == *typed) {
            Some(pick) => pick.count = count,
            None => self.picks.push(Pick { text: typed.into(), page, count }),
        }
    }

    pub fn page(&self, url: &str) -> Option<&Page> {
        self.at.get(&hash(url)).map(|p| &self.pages[*p as usize])
    }

    /// The person was at a page. Its visit is written at once.
    pub fn visit(&mut self, url: &str, title: &str, typed: bool) {
        let Some(url) = kept(url) else { return };
        let time = now();
        if self.add(&url, title, time, typed) {
            let mut line = json!({ "t": time, "u": url, "n": title });
            if typed { line["a"] = true.into() }
            write(&line);
        }
    }

    /// The page has said its name since.
    pub fn rename(&mut self, url: &str, title: &str) {
        let Some(url) = kept(url) else { return };
        if self.name(&url, title) { write(&json!({ "u": url, "n": title })) }
    }

    /// After typing `typed`, the person chose this page.
    pub fn pick(&mut self, typed: &str, url: &str) {
        let typed = fold(typed.trim());
        let Some(page) = self.at.get(&hash(url)).copied().filter(|_| !typed.is_empty()) else { return };
        let mut count = self.picks.iter().find(|p| p.page == page && *p.text == *typed).map_or(Decayed::NONE, |p| p.count);
        count.add(1.0, now());
        self.set_pick(&typed, page, count);
        write(&json!({ "p": typed, "u": self.pages[page as usize].url, "d": count.0 }));
    }

    /// The person typed `typed`, and did not want what they had chosen before.
    pub fn unpick(&mut self, typed: &str) {
        let typed = fold(typed.trim());
        let before = self.picks.len();
        self.picks.retain(|p| *p.text != *typed);
        if self.picks.len() != before { self.save() }
    }

    /// How often each page was chosen after typing this, or what begins with it.
    fn chosen(&self, typed: &str, now: u32) -> HashMap<u32, f64> {
        let mut chosen = HashMap::new();
        for pick in self.picks.iter().filter(|p| p.text.starts_with(typed)) {
            let worth = pick.count.at(now) * if *pick.text == *typed { 2.0 } else { 1.0 };
            let most = chosen.entry(pick.page).or_insert(0f64);
            *most = most.max(worth);
        }
        chosen
    }

    /// The page chosen at least twice after typing exactly this.
    pub fn learned(&self, typed: &str) -> Option<&Page> {
        let (typed, now) = (fold(typed.trim()), now());
        let best = self.picks.iter().filter(|p| *p.text == *typed).max_by(|a, b| a.count.0.total_cmp(&b.count.0))?;
        (best.count.at(now) >= 1.5).then(|| &self.pages[best.page as usize])
    }

    /// The pages for what was typed, the best first: how well the words fit, how much the page is used, what was chosen before.
    pub fn find(&self, typed: &str, most: usize) -> Vec<(f64, &Page)> {
        let (words, now) = (Words::new(typed), now());
        let chosen = self.chosen(&fold(typed.trim()), now);
        let score = |loose: bool| {
            let mut found: Vec<(f64, &Page)> = Vec::new();
            for (at, page) in self.pages.iter().enumerate() {
                let picks = chosen.get(&(at as u32)).copied().unwrap_or(0.0);
                let fit = page.text.fit(&words, loose);
                if fit > 0.0 || picks > 0.0 { found.push((fit * (1.0 + page.used.at(now)).log2() + CHOSEN * picks / (picks + 1.0), page)) }
            }
            found
        };
        let mut found = score(false);
        if found.len() < 4 { found = score(true) }
        let order = |a: &(f64, &Page), b: &(f64, &Page)| b.0.total_cmp(&a.0).then(a.1.url.len().cmp(&b.1.url.len()));
        if found.len() > most {
            found.select_nth_unstable_by(most, order);
            found.truncate(most);
        }
        found.sort_by(order);
        found
    }

    /// The most used pages.
    pub fn most_used(&self, most: usize) -> Vec<&Page> {
        let mut pages: Vec<&Page> = self.pages.iter().filter(|p| !p.search).collect();
        pages.sort_by(|a, b| b.used.0.total_cmp(&a.used.0));
        pages.truncate(most);
        pages
    }

    /// What a word being typed becomes: the rest of it, and where that leads. A site that is asked for by name or used a lot;
    /// past its name, a page that was asked for by its address.
    pub fn complete(&self, typed: &str) -> Option<(String, String)> {
        let folded = fold(typed);
        let word = bare(&folded);
        if word.is_empty() || word.contains(char::is_whitespace) { return None }
        let now = now();
        let worth = |p: &Page| p.typed.at(now) * 2.0 + p.used.at(now) / 4.0;
        if word.contains(['/', '?']) {
            // An address that is whole, or a page of its own, is what the person wants.
            if word.ends_with('/') || self.page(typed).is_some() { return None }
            let ends = |p: &&Page| p.text.address().starts_with(word) && p.typed.at(now) >= 0.5;
            let page = self.pages.iter().filter(|p| !p.search).filter(ends).max_by(|a, b| worth(a).total_cmp(&worth(b)))?;
            return Some((page.text.address()[word.len()..].into(), page.url.to_string()));
        }
        let of = |p: &&Page| !p.search && p.text.host().starts_with(word) && (p.typed.at(now) >= 0.5 || p.used.at(now) >= 4.0);
        let page = self.pages.iter().filter(of).max_by(|a, b| worth(a).total_cmp(&worth(b)))?;
        let site = Url::parse(&page.url).ok()?.join("/").ok()?;
        Some((page.text.host()[word.len()..].into(), site.into()))
    }

    /// The visits before `before`, the last first: `(when, page)`. Those of one page on one day are one.
    pub fn visits(&self, typed: &str, before: u32, most: usize, day: impl Fn(u32) -> i64) -> Vec<(u32, &Page)> {
        let words = Words::new(typed);
        let mut seen = std::collections::HashSet::new();
        let all = self.visits.iter().rev().filter(|(time, ..)| *time < before);
        let found = all.filter(|(_, page, _)| typed.trim().is_empty() || self.pages[*page as usize].text.fit(&words, true) > 0.0);
        found.filter(|(time, page, _)| seen.insert((*page, day(*time)))).take(most).map(|(time, page, _)| (*time, &self.pages[*page as usize])).collect()
    }

    /// The same history without the visits that `gone` names.
    fn without(&self, gone: impl Fn(&Page, u32) -> bool) -> Book {
        let mut book = Book::default();
        for (time, page, typed) in &self.visits {
            let page = &self.pages[*page as usize];
            if !gone(page, *time) { book.add(&page.url, &page.title, *time, *typed); }
        }
        for pick in &self.picks {
            let page = &self.pages[pick.page as usize];
            if let Some(at) = book.at.get(&hash(&page.url)).copied() { book.set_pick(&pick.text, at, pick.count) }
        }
        book
    }

    /// Forgets the visits that `gone` names, here and on the disk.
    pub fn forget(&mut self, gone: impl Fn(&Page, u32) -> bool) {
        *self = self.without(gone);
        self.save();
        icons::keep_only(self.pages.iter().map(|p| p.text.host()).collect());
    }

    fn save(&self) {
        let mut text = String::new();
        for (time, page, typed) in &self.visits {
            let page = &self.pages[*page as usize];
            let mut line = json!({ "t": time, "u": page.url, "n": page.title });
            if *typed { line["a"] = true.into() }
            text += &format!("{line}\n");
        }
        for pick in &self.picks {
            text += &format!("{}\n", json!({ "p": pick.text, "u": self.pages[pick.page as usize].url, "d": pick.count.0 }));
        }
        paths::write_own(&paths::history(), text.as_bytes());
    }
}

impl Page {
    fn found_by(&self) -> text::Text {
        match address::searched(&self.url) {
            Some(words) => text::Text::new("", &words),
            None => text::Text::new(&self.url, &self.title),
        }
    }
}

/// Adds a line to the file, which only its owner can read.
fn write(line: &Value) {
    let file: std::io::Result<File> = OpenOptions::new().create(true).append(true).mode(0o600).open(paths::history());
    if let Err(e) = file.and_then(|mut f| f.write_all(format!("{line}\n").as_bytes())) { eprintln!("lector: history not written: {e}") }
}

#[cfg(test)]
mod tests;
