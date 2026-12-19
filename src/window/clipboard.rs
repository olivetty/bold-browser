// Copyright 2026 olivetty (https://github.com/olivetty)
// SPDX-License-Identifier: AGPL-3.0-only
//! Copy and paste through the X server's selections (ICCCM 2): asking for one, answering for one we own.
use super::*;

impl Browser {
    /// Asks for the text of `selection` (the clipboard, or PRIMARY for the middle button), to be pasted into the
    /// address bar when it comes.
    pub(crate) fn paste(&mut self, selection: u32, time: u32) -> Result<(), String> {
        self.paste_from = (selection, time);
        let (window, utf8, property) = (self.sel_window, self.utf8, self.paste_property);
        if self.c.debugging() {
            eprintln!("lector: asking for selection {} as UTF8_STRING, time {}", selection, time);
        }
        self.c.convert_selection(window, selection, utf8, property, time)
    }

    /// Copies `text` into `selection` (the clipboard for Ctrl + C): this window owns it from `time` and gives the
    /// text to whoever asks.
    pub(crate) fn copy(&mut self, selection: u32, text: Vec<u8>, time: u32) -> Result<(), String> {
        self.owned.retain(|o| o.0 != selection);
        self.owned.push((selection, text));
        let w = self.sel_window;
        self.c.set_selection_owner(w, selection, time)
    }

    /// Another client asks for a selection this window owns: the text as UTF8_STRING or STRING, or the list of
    /// those (TARGETS), written to the requestor's property; then SelectionNotify (ICCCM 2.2).
    pub(crate) fn answer(&mut self, time: u32, requestor: u32, selection: u32, target: u32, property: u32) -> Result<(), String> {
        // A requestor that names no property is obsolete: the target's name is used instead.
        let property = if property == 0 { target } else { property };
        let mut text: Option<Vec<u8>> = None;
        let mut k = 0;
        while k < self.owned.len() {
            if self.owned[k].0 == selection {
                text = Some(self.owned[k].1.clone());
            }
            k += 1;
        }
        let mut given = 0;
        if let Some(t) = text {
            if target == self.targets {
                let mut list = Vec::new();
                let mut k = 0;
                let atoms = [self.targets, self.utf8, STRING];
                while k < atoms.len() {
                    list.extend_from_slice(&atoms[k].to_le_bytes());
                    k += 1;
                }
                self.c.change_property(requestor, property, x11::ATOM, 32, &list)?;
                given = property;
            } else if target == self.utf8 {
                self.c.change_property(requestor, property, target, 8, &t)?;
                given = property;
            } else if target == STRING {
                let mut latin = Vec::with_capacity(t.len());
                let mut i = 0;
                while i < t.len() {
                    let (cp, len) = crate::html::utf8(&t, i, t.len());
                    latin.push(if cp < 0x100 { cp as u8 } else { b'?' });
                    i += if len == 0 { 1 } else { len };
                }
                self.c.change_property(requestor, property, target, 8, &latin)?;
                given = property;
            }
        }
        if self.c.debugging() {
            eprintln!("lector: selection {} asked for as {} by 0x{:x}: {}", selection, target, requestor, if given != 0 { "given" } else { "refused" });
        }
        self.c.selection_notify(requestor, time, selection, target, given)
    }

    /// The text of a selection that came, put into the address bar.
    pub(crate) fn pasted(&mut self, target: u32, property: u32) -> Result<(), String> {
        if property == 0 {
            // No UTF8_STRING from this owner: ask for Latin-1 once.
            if target == self.utf8 {
                let (selection, time) = self.paste_from;
                let (window, p) = (self.sel_window, self.paste_property);
                self.c.convert_selection(window, selection, STRING, p, time)?;
            } else {
                self.paste_go = false;
                if self.c.debugging() {
                    eprintln!("lector: nothing to paste: the selection's owner refused, or there is none");
                }
            }
            return Ok(());
        }
        let window = self.sel_window;
        let data = self.c.take_property(window, property, 16384)?;
        let text = if target == STRING {
            let mut t = Vec::with_capacity(data.len());
            let mut k = 0;
            while k < data.len() {
                crate::html::push_utf8(&mut t, data[k] as u32);
                k += 1;
            }
            t
        } else {
            data
        };
        if self.field.is_none() {
            self.field = Some(Field::new(b""));
        }
        self.type_text(&text)?;
        if self.paste_go {
            self.paste_go = false;
            if let Some(address) = self.submit()? {
                self.open(address)?;
            }
        }
        Ok(())
    }
}
