// Copyright 2026 olivetty (https://github.com/olivetty)
// SPDX-License-Identifier: AGPL-3.0-only
//! The tool `read`: a web page as Markdown, in parts that each list their links' addresses.
use super::*;

/// A number written with thousands apart (174,000), for the notes that a model reads.
pub(crate) fn grouped(n: usize) -> String {
    let digits = format!("{}", n);
    let d = digits.as_bytes();
    let mut out = String::new();
    let mut i = 0;
    while i < d.len() {
        if i > 0 && (d.len() - i) % 3 == 0 {
            out.push(',');
        }
        out.push(d[i] as char);
        i += 1;
    }
    out
}

pub(crate) fn count_chars(s: &[u8]) -> usize {
    let mut n = 0;
    let mut i = 0;
    while i < s.len() {
        let (_, len) = utf8(s, i, s.len());
        i += len;
        n += 1;
    }
    n
}

/// The link number `n` if a reference `][n]` closes at `s[i]`, the `]` before the `[`.
pub(crate) fn reference_at(s: &[u8], i: usize) -> Option<(usize, usize)> {
    if i + 3 >= s.len() || s[i] != b']' || s[i + 1] != b'[' {
        return None;
    }
    let mut j = i + 2;
    let mut n = 0usize;
    while j < s.len() && s[j] >= b'0' && s[j] <= b'9' && n < 10_000_000 {
        n = n * 10 + (s[j] - b'0') as usize;
        j += 1;
    }
    if j == i + 2 || j >= s.len() || s[j] != b']' || n == 0 {
        return None;
    }
    Some((n, j + 1))
}

/// The part of a page that begins `start` characters into its text and holds at most `max` characters, its
/// links' addresses and the notes around it included. It ends at a line's end, or a space, when one is near.
pub(crate) fn part(page: &Fetched, start: usize, max: usize) -> Vec<u8> {
    let text = &page.text;
    let total = count_chars(text);
    // The byte where the part begins.
    let mut i = 0;
    let mut k = 0;
    while i < text.len() && k < start {
        let (_, len) = utf8(text, i, text.len());
        i += len;
        k += 1;
    }
    if i >= text.len() {
        return format!(
            "There is nothing at start={}: the text of {} has {} characters.",
            start,
            String::from_utf8_lossy(&page.url),
            grouped(total)
        )
        .into_bytes();
    }
    let begin = i;

    let mut head = Vec::new();
    if start > 0 {
        // The title, kept short, and where this part is.
        if text.starts_with(b"Title: ") {
            let mut e = 7;
            while e < text.len() && text[e] != b'\n' && e < 7 + 400 {
                e += 1;
            }
            head.extend_from_slice(&text[..e]);
            head.push(b'\n');
        }
        head.extend_from_slice(b"URL: ");
        head.extend_from_slice(&page.url);
        head.extend_from_slice(format!("\n(continued from character {})\n\n", grouped(start)).as_bytes());
    }
    // Room for the note at the end.
    let reserve = 200 + count_chars(&page.url);
    let room = if max > count_chars(&head) + reserve { max - count_chars(&head) - reserve } else { 1 };

    // Walk on while the text and the links that it uses fit; remember the last line's end and the last space.
    let mut seen: Vec<bool> = vec![false; page.urls.len() + 1];
    let mut used = 0usize;
    let mut chars = 0usize;
    let mut at_line: Option<(usize, usize, usize)> = None; // (byte, chars, links) after a newline
    let mut at_space: Option<(usize, usize, usize)> = None;
    let mut links: Vec<usize> = Vec::new();
    let mut j = begin;
    while j < text.len() {
        let mut step = 1usize;
        let mut cost = 1usize;
        let mut new_link = 0usize;
        if let Some((n, after)) = reference_at(text, j) {
            step = after - j;
            cost = step;
            if n < seen.len() && !seen[n] {
                new_link = n;
                cost += format!("[{}]: ", n).len() + count_chars(&page.urls[n - 1]) + 1;
            }
        } else if text[j] >= 0x80 {
            let (_, len) = utf8(text, j, text.len());
            step = len;
        }
        if used + cost > room && j > begin {
            break;
        }
        used += cost;
        chars += if step > 1 && text[j] >= 0x80 { 1 } else { step };
        if new_link > 0 {
            seen[new_link] = true;
            links.push(new_link);
        }
        j += step;
        if text[j - 1] == b'\n' {
            at_line = Some((j, chars, links.len()));
        } else if text[j - 1] == b' ' {
            at_space = Some((j, chars, links.len()));
        }
    }
    let mut end = j;
    let mut shown = chars;
    let mut kept = links.len();
    if end < text.len() {
        // Cut at a line's end in the last quarter of the part, else at a space in its last tenth.
        if let Some((b, c, l)) = at_line {
            if c * 4 >= chars * 3 {
                end = b;
                shown = c;
                kept = l;
            }
        }
        if end == j {
            if let Some((b, c, l)) = at_space {
                if c * 10 >= chars * 9 {
                    end = b;
                    shown = c;
                    kept = l;
                }
            }
        }
    }
    let mut chosen: Vec<usize> = links[..kept].to_vec();
    chosen.sort();

    let mut out = head;
    out.extend_from_slice(&text[begin..end]);
    if !chosen.is_empty() {
        if out.last() != Some(&b'\n') {
            out.push(b'\n');
        }
        out.push(b'\n');
        let mut m = 0;
        while m < chosen.len() {
            let n = chosen[m];
            out.push(b'[');
            push_num(&mut out, n);
            out.extend_from_slice(b"]: ");
            out.extend_from_slice(&page.urls[n - 1]);
            out.push(b'\n');
            m += 1;
        }
    }
    if end < text.len() {
        let next = start + shown;
        out.extend_from_slice(
            format!(
                "\n(lector: characters {} to {} of {}. For the rest, call read again with start={}.)",
                grouped(start),
                grouped(next),
                grouped(total),
                next
            )
            .as_bytes(),
        );
    }
    out
}

impl Server {
    pub(crate) fn read(&mut self, line: &[u8], arguments: Option<(usize, usize)>) -> (Vec<u8>, bool) {
        if let Some((a, _)) = arguments {
            if line[a] != b'{' {
                return (b"The arguments must be an object, such as {\"url\": \"https://example.com/\"}.".to_vec(), true);
            }
        }
        let url = match arg(line, arguments, b"url") {
            Arg::Text(t) => t,
            Arg::Missing => return (b"Missing url: give the page's address, such as https://example.com/.".to_vec(), true),
            _ => return (b"url must be a string, such as \"https://example.com/\".".to_vec(), true),
        };
        let start = match arg(line, arguments, b"start") {
            Arg::Number(n) => n as usize,
            Arg::Missing => 0,
            _ => return (b"start must be a whole number of characters, 0 or more.".to_vec(), true),
        };
        let max = match arg(line, arguments, b"max_length") {
            Arg::Number(n) if n as usize >= MIN_LENGTH && n as usize <= MAX_LENGTH => n as usize,
            Arg::Missing => DEFAULT_LENGTH,
            _ => {
                return (format!("max_length must be a whole number from {} to {}.", MIN_LENGTH, MAX_LENGTH).into_bytes(), true);
            }
        };
        if !(url.starts_with(b"http://") || url.starts_with(b"https://")) {
            let mut m = b"lector reads only http:// and https:// addresses, not ".to_vec();
            m.extend_from_slice(&url);
            return (m, true);
        }

        let t = Instant::now();
        // A later part comes from the page kept, so that it matches the parts before it.
        let mut found: Option<usize> = None;
        if start > 0 {
            let mut k = 0;
            while k < self.kept.len() {
                if self.kept[k].0 == url || self.kept[k].1.url == url {
                    found = Some(k);
                }
                k += 1;
            }
        }
        let fetched_now = found.is_none();
        let k = match found {
            Some(k) => k,
            None => {
                let page = match fetch(&url, self.public_only) {
                    Ok(p) => p,
                    Err(e) => {
                        eprintln!("lector: read {} failed: {}", String::from_utf8_lossy(&url), e);
                        return (format!("Could not read {}: {}", String::from_utf8_lossy(&url), e).into_bytes(), true);
                    }
                };
                if self.kept.len() >= KEPT {
                    self.kept.remove(0);
                }
                self.kept.push((url.clone(), page));
                self.kept.len() - 1
            }
        };
        let text = part(&self.kept[k].1, start, max);
        let page = &self.kept[k].1;
        eprintln!(
            "lector: read {} from character {}: {} characters back, {} in {:.0} ms",
            String::from_utf8_lossy(&page.url),
            start,
            count_chars(&text),
            if fetched_now { format!("status {}, {} bytes fetched", page.status, page.bytes) } else { String::from("kept from before") },
            t.elapsed().as_secs_f64() * 1000.0
        );
        (text, false)
    }
}
