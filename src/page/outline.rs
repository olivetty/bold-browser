//! A long page the way a person reads one: its contents, one section, the passages that mention a word.

use super::Page;

/// About how many tokens a text costs: four characters each, a rule of thumb for English.
pub fn tokens(text: &str) -> usize {
    text.chars().count().div_ceil(4)
}

/// A heading, and the text from it to the next heading of its level or above.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Section {
    pub level: usize,
    pub title: String,
    pub start: usize,
    pub end: usize,
}

pub fn sections(text: &str) -> Vec<Section> {
    let mut found: Vec<Section> = Vec::new();
    let (mut at, mut fenced) = (0, false);
    for line in text.split_inclusive('\n') {
        if line.trim_end() == "```" {
            fenced = !fenced;
        }
        let level = line.bytes().take_while(|&b| b == b'#').count();
        if !fenced && (1..=6).contains(&level) && line[level..].starts_with(' ') {
            found.push(Section { level, title: plain(line[level..].trim()), start: at, end: text.len() });
        }
        at += line.len();
    }
    for i in 0..found.len() {
        if let Some(next) = found[i + 1..].iter().find(|s| s.level <= found[i].level) {
            found[i].end = next.start;
        }
    }
    found
}

/// A heading without its links' labels: `[History][L4]` is `History`.
fn plain(text: &str) -> String {
    let mut out = String::new();
    let mut rest = text;
    while let Some(i) = rest.find("][") {
        let label = rest[i + 2..].split(']').next().unwrap_or("");
        let is_label = label.starts_with('L') && label[1..].bytes().all(|b| b.is_ascii_digit()) && label.len() > 1;
        if !is_label {
            out.push_str(&rest[..i + 2]);
            rest = &rest[i + 2..];
            continue;
        }
        let head = &rest[..i];
        match head.rfind('[') {
            Some(open) => {
                out.push_str(&head[..open]);
                out.push_str(&head[open + 1..]);
            }
            None => out.push_str(head),
        }
        rest = &rest[i + 2 + label.len() + 1..];
    }
    out + rest
}

impl Page {
    /// The contents, one line a section with its size, in at most `budget` tokens: the deepest levels go first.
    pub fn contents(&self, budget: usize) -> String {
        let deepest = self.sections.iter().map(|s| s.level).max().unwrap_or(0);
        let top = self.sections.iter().map(|s| s.level).min().unwrap_or(1);
        for depth in (top..=deepest).rev() {
            let mut out = String::new();
            for (i, s) in self.sections.iter().enumerate().filter(|(_, s)| s.level <= depth) {
                let indent = "  ".repeat(s.level - top);
                out.push_str(&format!("{indent}{}. {} (~{})\n", i + 1, s.title, tokens(&self.text[s.start..s.end])));
            }
            if tokens(&out) <= budget || depth == top {
                return cut(&out, 0, out.len(), budget).0.to_string();
            }
        }
        String::new()
    }

    /// The text from byte `from` on, at most `budget` tokens of it, and where the next part begins if there is one.
    pub fn part(&self, from: usize, end: usize, budget: usize) -> (&str, Option<usize>) {
        cut(&self.text, from, end.min(self.text.len()), budget)
    }

    /// The passages that hold every word of `query`, or else any, with the section each is in.
    pub fn find(&self, query: &str, budget: usize) -> String {
        let words: Vec<String> = query.split_whitespace().map(str::to_lowercase).collect();
        if words.is_empty() {
            return "Nothing to look for: the query is empty.".into();
        }
        let mut passages = Vec::new();
        let mut at = 0;
        for block in self.text.split_inclusive("\n\n") {
            let low = block.to_lowercase();
            let hits = words.iter().filter(|w| low.contains(w.as_str())).count();
            if hits > 0 && !block.trim().is_empty() {
                passages.push((hits, at, block.trim()));
            }
            at += block.len();
        }
        let best = passages.iter().map(|p| p.0).max().unwrap_or(0);
        passages.retain(|p| p.0 == best);
        if passages.is_empty() {
            return format!("No passage mentions \"{query}\".");
        }
        let note = if best < words.len() { ", none with every word" } else { "" };
        let mut out = format!("{} passages{note}.\n", passages.len());
        for (i, (_, at, block)) in passages.iter().enumerate() {
            let left = budget.saturating_sub(tokens(&out));
            if left < 40 {
                out.push_str(&format!("\n({} more passages: ask for a narrower query or a larger budget.)\n", passages.len() - i));
                break;
            }
            let section = self.sections.iter().enumerate().rfind(|(_, s)| s.start <= *at && *at < s.end);
            let place = section.map(|(n, s)| format!("section {} \"{}\"", n + 1, s.title)).unwrap_or("the beginning".into());
            out.push_str(&format!("\n— {place}, from={at}\n{}\n", around(block, &words, left.min(300))));
        }
        out
    }
}

/// `text[from..end]` cut to `budget` tokens, at a line's end or a space when one is near.
fn cut(text: &str, from: usize, end: usize, budget: usize) -> (&str, Option<usize>) {
    let from = floor(text, from.min(end));
    let body = &text[from..floor(text, end)];
    let Some((limit, _)) = body.char_indices().nth(budget.max(1) * 4) else { return (body, None) };
    let head = &body[..limit];
    let near = limit - limit / 4;
    let stop = head.rfind('\n').filter(|&i| i >= near).or_else(|| head.rfind(' ').filter(|&i| i >= near)).map_or(limit, |i| i + 1);
    (&body[..stop], Some(from + stop))
}

/// The part of a long passage around its first word found.
fn around<'a>(block: &'a str, words: &[String], budget: usize) -> &'a str {
    if tokens(block) <= budget {
        return block;
    }
    // Lowercase can change a letter's length, so the place is looked for letter by letter.
    let first = block.char_indices().map(|(i, _)| i).find(|&i| {
        words.iter().any(|w| {
            let mut have = block[i..].chars().flat_map(char::to_lowercase);
            w.chars().all(|c| have.next() == Some(c))
        })
    });
    let start = floor(block, first.unwrap_or(0).saturating_sub(budget));
    let start = if start == 0 { 0 } else { block[start..].find(' ').map_or(start, |i| start + i + 1) };
    cut(block, start, block.len(), budget).0.trim()
}

fn floor(text: &str, mut i: usize) -> usize {
    i = i.min(text.len());
    while !text.is_char_boundary(i) {
        i -= 1;
    }
    i
}
