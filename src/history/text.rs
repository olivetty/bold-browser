//! How what a person types is found in a page's address and title. Words are matched where words begin: letters scattered
//! through an address and a title would match almost every page.

use icu_normalizer::DecomposingNormalizerBorrowed;
use memchr::memmem::Finder;
use percent_encoding::percent_decode_str;

/// As compared: small letters, without accents. "București" is found by "bucuresti".
pub fn fold(text: &str) -> String {
    DecomposingNormalizerBorrowed::new_nfd().normalize_iter(text.chars()).filter(|c| !('\u{300}'..='\u{36f}').contains(c)).flat_map(char::to_lowercase).collect()
}

/// An address without what nobody types.
pub fn bare(url: &str) -> &str {
    let rest = url.split_once("://").map_or(url, |x| x.1);
    rest.strip_prefix("www.").unwrap_or(rest)
}

/// What a page is found by: `host/path?query`, and its title on the next line.
pub struct Text {
    line: Box<str>,
    path: u16,
    query: u16,
    title: u16,
}

impl Text {
    pub fn new(url: &str, title: &str) -> Text {
        let short = |s: &str, n: usize| s.chars().take(n).collect::<String>();
        let bare = bare(url).trim_end_matches('/');
        let (host, rest) = bare.split_at(bare.find(['/', '?', '#']).unwrap_or(bare.len()));
        let (path, query) = rest.split_at(rest.find(['?', '#']).unwrap_or(rest.len()));
        let part = |s: &str| fold(&short(&percent_decode_str(s).decode_utf8_lossy(), 400)).replace('\n', " ");
        let mut line = part(host);
        let path_at = line.len();
        line += &part(path);
        let query_at = line.len();
        line += &part(query);
        line.push('\n');
        let title_at = line.len();
        line += &fold(&short(title, 200));
        Text { line: line.into(), path: path_at as u16, query: query_at as u16, title: title_at as u16 }
    }

    pub fn host(&self) -> &str {
        &self.line[..self.path as usize]
    }

    pub fn address(&self) -> &str {
        &self.line[..self.title as usize - 1]
    }

    /// How well the words are found here, from 0 to 1: every one must be. `loose` takes them inside words too.
    pub fn fit(&self, words: &Words, loose: bool) -> f64 {
        let mut sum = 0.0;
        for word in &words.0 {
            let fit = self.fit_one(word, loose);
            if fit == 0.0 { return 0.0 }
            sum += fit;
        }
        sum / words.0.len().max(1) as f64
    }

    fn fit_one(&self, word: &Finder, loose: bool) -> f64 {
        let line = self.line.as_bytes();
        let inside = if loose { 0.15 } else { 0.0 };
        let (mut host, mut path, mut query, mut title) = (0f64, 0f64, 0f64, 0f64);
        for at in word.find_iter(line) {
            let begins = begins(line, at);
            let (best, whole, part) = match at {
                at if at < self.path as usize => (&mut host, 0.9, 0.25),
                at if at < self.query as usize => (&mut path, 0.6, inside),
                at if at < self.title as usize => (&mut query, 0.35, inside),
                _ => (&mut title, 0.75, inside),
            };
            *best = best.max(if begins { whole } else { part });
        }
        1.0 - (1.0 - host) * (1.0 - path) * (1.0 - query) * (1.0 - title)
    }
}

/// Whether a word begins at `at`: after what is neither a letter nor a digit, or between the two.
fn begins(line: &[u8], at: usize) -> bool {
    let word = |b: u8| b.is_ascii_alphanumeric() || b >= 128;
    match at.checked_sub(1).map(|before| line[before]) {
        Some(before) => !word(line[at]) || !word(before) || before.is_ascii_digit() != line[at].is_ascii_digit(),
        None => true,
    }
}

/// The words that were typed.
pub struct Words(Vec<Finder<'static>>);

impl Words {
    pub fn new(text: &str) -> Words {
        Words(fold(text).split_whitespace().map(bare).filter(|w| !w.is_empty()).map(|w| Finder::new(w).into_owned()).collect())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fit(url: &str, title: &str, typed: &str) -> f64 {
        Text::new(url, title).fit(&Words::new(typed), false)
    }

    #[test]
    fn words_are_found_where_they_begin() {
        let wiki = ("https://ro.wikipedia.org/wiki/Bucure%C8%99ti", "București – Wikipedia");
        for typed in ["bucuresti", "București", "wiki buc", "https://ro.wiki", "www.ro.wikipedia.org/wiki/buc"] {
            assert!(fit(wiki.0, wiki.1, typed) > 0.5, "{typed}");
        }
        assert_eq!(fit(wiki.0, wiki.1, "curesti"), 0.0);
        assert_eq!(fit(wiki.0, wiki.1, "bucuresti harta"), 0.0);
        assert!(Text::new(wiki.0, wiki.1).fit(&Words::new("curesti"), true) > 0.0);
        assert!(fit("https://rust-lang.org/", "Rust", "rust") > fit("https://trust.example/", "Trust", "rust"));
    }
}
