use super::*;

const MONTH: u32 = 30 * DAY;

fn book(visits: &[(&str, &str, u32, bool)]) -> Book {
    let (mut book, now) = (Book::default(), now());
    let mut visits = visits.to_vec();
    visits.sort_by_key(|v| std::cmp::Reverse(v.2));
    for (url, title, ago, typed) in visits { book.add(url, title, now - ago, typed); }
    book
}

fn found(book: &Book, typed: &str) -> Vec<String> {
    book.find(typed, 5).iter().map(|(_, p)| p.url.to_string()).collect()
}

#[test]
fn a_count_halves_in_a_month() {
    let mut count = Decayed::NONE;
    count.add(2.0, 100 * DAY);
    count.add(1.0, 100 * DAY + MONTH);
    assert!((count.at(100 * DAY + MONTH) - 2.0).abs() < 0.01 && (count.at(100 * DAY + 2 * MONTH) - 1.0).abs() < 0.01);
}

#[test]
fn one_page_has_one_key() {
    let same = ["https://www.a.ro/x/", "http://a.ro/x", "https://a.ro/x?utm_source=b&fbclid=3", "https://a.ro/x#part"];
    assert!(same.iter().all(|u| key(u) == key(same[0])));
    assert!(key("https://a.ro/x?id=1") != key("https://a.ro/x?id=2") && key("https://a.ro/#/one") != key("https://a.ro/#/two"));
    assert_eq!(key("https://www.google.com/search?q=Mere&sa=X"), key(&address::search("mere")));
    assert_eq!(kept("https://me:secret@a.ro/").as_deref(), Some("https://a.ro/"));
    assert!(kept("file:///home/a").is_none() && kept("about:blank").is_none());
}

#[test]
fn the_page_used_most_comes_first_and_old_ones_sink() {
    let mut visits = vec![("https://rust-lang.org/", "Rust", 9 * MONTH, false), ("https://trust.example/", "Trust", DAY, false)];
    visits.extend((1..9).map(|d| ("https://doc.rust-lang.org/std/", "std - Rust", d * DAY, false)));
    let book = book(&visits);
    assert_eq!(found(&book, "rust")[0], "https://doc.rust-lang.org/std/");
    assert!(found(&book, "rust").contains(&"https://rust-lang.org/".to_string()));
    assert_eq!(found(&book, "rust std"), ["https://doc.rust-lang.org/std/"]);
}

#[test]
fn a_page_chosen_twice_is_learned() {
    let mut visits: Vec<_> = (1..60).map(|d| ("https://mail.example/", "Mail", d * DAY, true)).collect();
    visits.push(("https://maps.example/m", "Maps", 40 * DAY, false));
    let mut book = book(&visits);
    let page = book.at[&hash("https://maps.example/m")];
    let mut count = Decayed::NONE;
    count.add(1.0, now());
    book.set_pick("m", page, count);
    assert!(book.learned("m").is_none());
    count.add(1.0, now());
    book.set_pick("m", page, count);
    assert_eq!(found(&book, "m")[0], "https://maps.example/m");
    assert_eq!(book.learned("M ").map(|p| &*p.url), Some("https://maps.example/m"));
}

#[test]
fn a_site_completes_its_name() {
    let book = book(&[("https://www.github.com/a/b", "a/b", DAY, true), ("https://gitlab.com/", "GitLab", DAY, false), ("https://gist.example/x", "Gist", 5 * MONTH, true)]);
    assert_eq!(book.complete("Gi"), Some(("thub.com".into(), "https://www.github.com/".into())));
    assert_eq!(book.complete("github.com/a"), Some(("/b".into(), "https://www.github.com/a/b".into())));
    for whole in ["github.com/", "github.com/a/b", "github.com/a/"] { assert_eq!(book.complete(whole), None, "{whole}") }
    assert_eq!(book.complete("gitl"), None);
    assert_eq!(book.complete("gi t"), None);
}

#[test]
fn what_is_forgotten_is_gone() {
    let book = book(&[("https://a.ro/1", "One", 3 * DAY, false), ("https://a.ro/1", "One", 60, false), ("https://b.ro/", "Two", 2 * DAY, false)]);
    let left = book.without(|_, time| time > now() - DAY);
    assert_eq!((left.visits.len(), left.pages.len()), (2, 2));
    let left = book.without(|page, _| page.text.host() == "a.ro");
    assert_eq!(left.pages.iter().map(|p| &*p.url).collect::<Vec<_>>(), ["https://b.ro/"]);
}
