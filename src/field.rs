// Copyright 2026 olivetty (https://github.com/olivetty)
// SPDX-License-Identifier: AGPL-3.0-only

//! The address bar's text and what keys do to it: UTF-8 text with a caret and a selection, moved by characters or
//! by words (as Chrome's Ctrl + Left and Ctrl + Backspace). Kept apart from the window so that the self-test can
//! check it without a screen.

pub struct Field {
    pub text: Vec<u8>,
    /// Where the caret is, a byte offset at a character's start.
    pub caret: usize,
    /// The other end of the selection: the caret itself when nothing is selected.
    pub anchor: usize,
}

/// A byte that continues a UTF-8 character.
fn continues(b: u8) -> bool {
    b & 0xc0 == 0x80
}

/// A byte of a word: letters, digits, and every byte of a character beyond ASCII. Anything else (`/`, `.`, `:`,
/// `?`, `-`, a space) separates words, as it does in an address.
fn in_word(b: u8) -> bool {
    (b >= b'a' && b <= b'z') || (b >= b'A' && b <= b'Z') || (b >= b'0' && b <= b'9') || b >= 0x80
}

impl Field {
    /// A field holding `text`, all of it selected: typing replaces it, as in a browser's address bar.
    pub fn new(text: &[u8]) -> Field {
        Field { text: text.to_vec(), caret: text.len(), anchor: 0 }
    }

    /// The selected bytes, `start..end`; empty when start == end.
    pub fn selection(&self) -> (usize, usize) {
        if self.anchor < self.caret { (self.anchor, self.caret) } else { (self.caret, self.anchor) }
    }

    fn prev(&self, i: usize) -> usize {
        let mut j = if i > self.text.len() { self.text.len() } else { i };
        if j == 0 {
            return 0;
        }
        j -= 1;
        while j > 0 && continues(self.text[j]) {
            j -= 1;
        }
        j
    }

    fn next(&self, i: usize) -> usize {
        if i >= self.text.len() {
            return self.text.len();
        }
        let mut j = i + 1;
        while j < self.text.len() && continues(self.text[j]) {
            j += 1;
        }
        j
    }

    fn word_left(&self, i: usize) -> usize {
        let mut j = i;
        while j > 0 && !in_word(self.text[j - 1]) {
            j -= 1;
        }
        while j > 0 && in_word(self.text[j - 1]) {
            j -= 1;
        }
        j
    }

    fn word_right(&self, i: usize) -> usize {
        let mut j = i;
        while j < self.text.len() && !in_word(self.text[j]) {
            j += 1;
        }
        while j < self.text.len() && in_word(self.text[j]) {
            j += 1;
        }
        j
    }

    fn cut(&mut self, a: usize, b: usize) {
        self.text.drain(a..b);
        self.caret = a;
        self.anchor = a;
    }

    /// Replaces the selection with `s`. Line ends and tabs become spaces; other control characters are dropped.
    pub fn insert(&mut self, s: &[u8]) {
        let (a, b) = self.selection();
        self.cut(a, b);
        let mut clean = Vec::with_capacity(s.len());
        let mut k = 0;
        while k < s.len() {
            let c = s[k];
            if c == b'\n' || c == b'\r' || c == b'\t' {
                clean.push(b' ');
            } else if c >= 0x20 && c != 0x7f {
                clean.push(c);
            }
            k += 1;
        }
        let at = self.caret;
        self.text.splice(at..at, clean.iter().cloned());
        self.caret = at + clean.len();
        self.anchor = self.caret;
    }

    /// Backspace: the selection, else the character (or with `word`, the word) before the caret.
    pub fn backspace(&mut self, word: bool) {
        let (a, b) = self.selection();
        if a < b {
            self.cut(a, b);
        } else {
            let from = if word { self.word_left(self.caret) } else { self.prev(self.caret) };
            let to = self.caret;
            self.cut(from, to);
        }
    }

    /// Delete: the selection, else the character (or with `word`, the word) after the caret.
    pub fn delete(&mut self, word: bool) {
        let (a, b) = self.selection();
        if a < b {
            self.cut(a, b);
        } else {
            let to = if word { self.word_right(self.caret) } else { self.next(self.caret) };
            let from = self.caret;
            self.cut(from, to);
        }
    }

    fn go(&mut self, to: usize, select: bool) {
        self.caret = to;
        if !select {
            self.anchor = to;
        }
    }

    /// Left: one character or word back; without `select`, a selection collapses to its start first.
    pub fn left(&mut self, select: bool, word: bool) {
        let (a, b) = self.selection();
        let to = if !select && a < b && !word { a } else if word { self.word_left(self.caret) } else { self.prev(self.caret) };
        self.go(to, select);
    }

    pub fn right(&mut self, select: bool, word: bool) {
        let (a, b) = self.selection();
        let to = if !select && a < b && !word { b } else if word { self.word_right(self.caret) } else { self.next(self.caret) };
        self.go(to, select);
    }

    pub fn home(&mut self, select: bool) {
        self.go(0, select);
    }

    pub fn end(&mut self, select: bool) {
        let n = self.text.len();
        self.go(n, select);
    }

    pub fn select_all(&mut self) {
        self.anchor = 0;
        self.caret = self.text.len();
    }
}

/// The address to open for what was typed, as a browser's address bar fixes it up (Chromium's `FixupURL`, read
/// 2026-12-19): spaces at the ends dropped, and `https://` put before an address that has no scheme. Text with a
/// space inside is a search, which lector cannot do yet: an error that says so.
pub fn address_of(typed: &[u8]) -> Result<Vec<u8>, String> {
    let mut a = 0;
    let mut b = typed.len();
    while a < b && typed[a] == b' ' {
        a += 1;
    }
    while b > a && typed[b - 1] == b' ' {
        b -= 1;
    }
    let t = &typed[a..b];
    if t.is_empty() {
        return Err(String::from("no address"));
    }
    if crate::html::starts_ci(t, 0, b"http://") || crate::html::starts_ci(t, 0, b"https://") {
        return Ok(t.to_vec());
    }
    let mut k = 0;
    while k < t.len() {
        if t[k] == b' ' {
            return Err(String::from("lector cannot search yet: type an address"));
        }
        k += 1;
    }
    if crate::html::find_ci(t, 0, b"://") < t.len() {
        return Err(String::from("lector opens only http and https addresses"));
    }
    let mut out = b"https://".to_vec();
    out.extend_from_slice(t);
    Ok(out)
}
