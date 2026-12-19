// Copyright 2026 olivetty (https://github.com/olivetty)
// SPDX-License-Identifier: AGPL-3.0-only
//! The address bar's keys: typing, Enter, and the keys that edit (field.rs holds the text).
use super::*;

impl Browser {
    /// Copies the address bar's selection to the clipboard, and cuts it with `cut`.
    pub(crate) fn copy_field(&mut self, cut: bool, time: u32) -> Result<(), String> {
        let chosen = match &self.field {
            Some(f) => {
                let (a, b) = f.selection();
                f.text[a..b].to_vec()
            }
            None => Vec::new(),
        };
        if chosen.is_empty() {
            return Ok(());
        }
        let clipboard = self.clipboard;
        self.copy(clipboard, chosen, time)?;
        if cut {
            if let Some(f) = &mut self.field {
                f.insert(b"");
            }
            self.draw_top()?;
        }
        Ok(())
    }

    /// Gives the address bar the keyboard, with the address selected.
    pub(crate) fn edit(&mut self) -> Result<(), String> {
        if self.field.is_none() {
            self.field = Some(Field::new(&self.address));
        } else if let Some(f) = &mut self.field {
            f.select_all();
        }
        self.notice.clear();
        self.draw_top()
    }

    /// Types `s` into the address bar, as the keys that make it would.
    pub(crate) fn type_text(&mut self, s: &[u8]) -> Result<(), String> {
        if let Some(f) = &mut self.field {
            f.insert(s);
        }
        self.notice.clear();
        self.draw_top()
    }

    /// Enter in the address bar: the address to open, or why not (shown in the bar).
    pub(crate) fn submit(&mut self) -> Result<Option<Vec<u8>>, String> {
        let typed = match &self.field {
            Some(f) => f.text.clone(),
            None => return Ok(None),
        };
        match field::address_of(&typed) {
            Ok(a) => {
                self.field = None;
                Ok(Some(a))
            }
            Err(e) => {
                self.notice = e.into_bytes();
                self.draw_top()?;
                Ok(None)
            }
        }
    }

    /// A key that went down while the address bar has the keyboard: the address to open, if Enter opened one.
    pub(crate) fn edit_key(&mut self, sym: u32, state: u16, time: u32) -> Result<Option<Vec<u8>>, String> {
        let shift = state & keys::SHIFT != 0;
        let ctrl = state & keys::CONTROL != 0;
        let alt = state & keys::MOD1 != 0;
        if sym == keys::RETURN || sym == keys::KP_ENTER {
            return self.submit();
        }
        if sym == keys::ESCAPE {
            self.field = None;
            self.notice.clear();
            self.draw_top()?;
            return Ok(None);
        }
        let letter = if sym < 0x80 { (sym as u8).to_ascii_lowercase() } else { 0 };
        if ctrl && letter == b'v' {
            self.paste(self.clipboard, time)?;
            return Ok(None);
        }
        if ctrl && (letter == b'c' || letter == b'x') {
            let chosen = match &self.field {
                Some(f) => {
                    let (a, b) = f.selection();
                    f.text[a..b].to_vec()
                }
                None => Vec::new(),
            };
            if !chosen.is_empty() {
                let clipboard = self.clipboard;
                self.copy(clipboard, chosen, time)?;
                if letter == b'x' {
                    if let Some(f) = &mut self.field {
                        f.insert(b"");
                    }
                    self.draw_top()?;
                }
            }
            return Ok(None);
        }
        if ctrl && (letter == b'a' || letter == b'l') {
            self.edit()?;
            return Ok(None);
        }
        let f = match &mut self.field {
            Some(f) => f,
            None => return Ok(None),
        };
        if sym == keys::BACKSPACE {
            f.backspace(ctrl);
        } else if sym == keys::DELETE || sym == keys::KP_DELETE {
            f.delete(ctrl);
        } else if sym == keys::LEFT || sym == keys::KP_LEFT {
            f.left(shift, ctrl);
        } else if sym == keys::RIGHT || sym == keys::KP_RIGHT {
            f.right(shift, ctrl);
        } else if sym == keys::HOME || sym == keys::KP_HOME {
            f.home(shift);
        } else if sym == keys::END || sym == keys::KP_END {
            f.end(shift);
        } else if !ctrl && !alt {
            if let Some(cp) = keys::char_of(sym) {
                let mut s = Vec::new();
                crate::html::push_utf8(&mut s, cp);
                return self.type_text(&s).map(|_| None);
            }
            return Ok(None);
        } else {
            return Ok(None);
        }
        self.notice.clear();
        self.draw_top()?;
        Ok(None)
    }
}
