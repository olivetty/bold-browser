// Copyright 2026 olivetty (https://github.com/olivetty)
// SPDX-License-Identifier: MIT

//! The requests that make, name, change and draw into windows, and read and write their properties and the
//! selections.

use super::*;

impl Connection {
    pub fn intern_atom(&mut self, name: &[u8]) -> Result<u32, String> {
        let mut b = Vec::new();
        b.push(16);
        b.push(0);
        put16(&mut b, 2 + (name.len() + 3) / 4);
        put16(&mut b, name.len());
        put16(&mut b, 0);
        b.extend_from_slice(name);
        pad(&mut b);
        self.send(&b)?;
        let r = self.reply()?;
        Ok(get32(&r, 8))
    }

    /// The codes of the keys that the server holds as pressed now (QueryKeymap).
    pub fn pressed_keys(&mut self) -> Result<Vec<u8>, String> {
        self.send(&[44, 0, 1, 0])?;
        let r = self.reply()?;
        let mut keys = Vec::new();
        let mut i = 0;
        while i < 32 && 8 + i < r.len() {
            let mut bit = 0;
            while bit < 8 {
                if (r[8 + i] >> bit) & 1 == 1 {
                    keys.push((i * 8 + bit) as u8);
                }
                bit += 1;
            }
            i += 1;
        }
        Ok(keys)
    }

    pub fn create_window(&mut self, width: usize, height: usize, background: u32, events: u32) -> Result<u32, String> {
        let id = self.new_id();
        let mut b = Vec::with_capacity(40);
        b.push(1);
        b.push(0);
        put16(&mut b, 10);
        put32(&mut b, id);
        put32(&mut b, self.root);
        put16(&mut b, 0);
        put16(&mut b, 0);
        put16(&mut b, width);
        put16(&mut b, height);
        put16(&mut b, 0);
        put16(&mut b, 1);
        put32(&mut b, 0);
        // The background pixel, then the events to report.
        put32(&mut b, 0x802);
        put32(&mut b, background);
        put32(&mut b, events);
        self.send(&b)?;
        Ok(id)
    }

    pub fn change_property(&mut self, window: u32, property: u32, kind: u32, format: u8, data: &[u8]) -> Result<(), String> {
        let units = if format == 32 { data.len() / 4 } else if format == 16 { data.len() / 2 } else { data.len() };
        let mut b = Vec::new();
        b.push(18);
        b.push(0);
        put16(&mut b, 6 + (data.len() + 3) / 4);
        put32(&mut b, window);
        put32(&mut b, property);
        put32(&mut b, kind);
        b.push(format);
        b.push(0);
        b.push(0);
        b.push(0);
        put32(&mut b, units as u32);
        b.extend_from_slice(data);
        pad(&mut b);
        self.send(&b)
    }

    /// Asks the window manager to send `Close` instead of ending the connection when the window's close button is
    /// pressed.
    pub fn take_close(&mut self, window: u32) -> Result<(), String> {
        self.wm_protocols = self.intern_atom(b"WM_PROTOCOLS")?;
        self.wm_delete = self.intern_atom(b"WM_DELETE_WINDOW")?;
        let atom = self.wm_delete.to_le_bytes();
        let protocols = self.wm_protocols;
        self.change_property(window, protocols, ATOM, 32, &atom)
    }

    /// A graphics context. With `exposures`, a CopyArea that cannot copy part of its source says so with
    /// GraphicsExposure events (and NoExposure when all went well).
    pub fn create_gc(&mut self, window: u32, exposures: bool) -> Result<u32, String> {
        let id = self.new_id();
        let mut b = Vec::with_capacity(20);
        b.push(55);
        b.push(0);
        put16(&mut b, 5);
        put32(&mut b, id);
        put32(&mut b, window);
        put32(&mut b, 0x10000);
        put32(&mut b, if exposures { 1 } else { 0 });
        self.send(&b)?;
        Ok(id)
    }

    /// Copies a rectangle of a window onto the same window (CopyArea, opcode 62), as scrolling does.
    pub fn copy_area(&mut self, window: u32, gc: u32, from: (usize, usize), to: (usize, usize), width: usize, height: usize) -> Result<(), String> {
        let mut b = Vec::with_capacity(28);
        b.push(62);
        b.push(0);
        put16(&mut b, 7);
        put32(&mut b, window);
        put32(&mut b, window);
        put32(&mut b, gc);
        put16(&mut b, from.0);
        put16(&mut b, from.1);
        put16(&mut b, to.0);
        put16(&mut b, to.1);
        put16(&mut b, width);
        put16(&mut b, height);
        self.send(&b)
    }

    /// A property's value (GetProperty, opcode 20), up to `limit` bytes; empty when the window has none.
    pub fn get_property(&mut self, window: u32, property: u32, limit: usize) -> Result<Vec<u8>, String> {
        let mut b = Vec::with_capacity(24);
        b.push(20);
        b.push(0);
        put16(&mut b, 6);
        put32(&mut b, window);
        put32(&mut b, property);
        // Any type.
        put32(&mut b, 0);
        put32(&mut b, 0);
        put32(&mut b, ((limit + 3) / 4) as u32);
        self.send(&b)?;
        let r = self.reply()?;
        let format = r[1] as usize;
        let units = get32(&r, 16) as usize;
        let n = if format == 8 { units } else if format == 16 { units * 2 } else if format == 32 { units * 4 } else { 0 };
        if 32 + n > r.len() {
            return Ok(Vec::new());
        }
        Ok(r[32..32 + n].to_vec())
    }

    /// The keyboard's mapping (GetKeyboardMapping, opcode 101): the keysyms of each key code from `min_keycode` to
    /// `max_keycode`, `per` of them for each, in order.
    pub fn keyboard_mapping(&mut self) -> Result<(usize, Vec<u32>), String> {
        let count = if self.max_keycode >= self.min_keycode { self.max_keycode - self.min_keycode + 1 } else { 0 };
        self.send(&[101, 0, 2, 0, self.min_keycode, count, 0, 0])?;
        let r = self.reply()?;
        let per = r[1] as usize;
        let words = get32(&r, 4) as usize;
        let mut syms = Vec::with_capacity(words);
        let mut k = 0;
        while k < words && 32 + 4 * k + 4 <= r.len() {
            syms.push(get32(&r, 32 + 4 * k));
            k += 1;
        }
        Ok((per, syms))
    }

    /// The server's keyboard map, ready to turn key codes and modifiers into keysyms: GetKeyboardMapping and
    /// GetModifierMapping read together. Read it again after a `Mapping` event.
    pub fn keymap(&mut self) -> Result<crate::keys::Keymap, String> {
        let (per, syms) = self.keyboard_mapping()?;
        let (mods_per, mods) = self.modifier_mapping()?;
        Ok(crate::keys::Keymap::new(self.min_keycode, per, syms, mods_per, &mods))
    }

    /// The keys of each modifier (GetModifierMapping, opcode 119): Shift, Lock, Control, Mod1 to Mod5, `per` key
    /// codes for each, 0 where there is none.
    pub fn modifier_mapping(&mut self) -> Result<(usize, Vec<u8>), String> {
        self.send(&[119, 0, 1, 0])?;
        let r = self.reply()?;
        let per = r[1] as usize;
        let n = 8 * per;
        if 32 + n > r.len() {
            return Ok((0, Vec::new()));
        }
        Ok((per, r[32..32 + n].to_vec()))
    }

    /// Asks the owner of `selection` for its value as `target`, into `property` of `window` (ConvertSelection,
    /// opcode 24). The answer comes as a Selection event. `time` is that of the event that asked for it (ICCCM 2.4).
    pub fn convert_selection(&mut self, window: u32, selection: u32, target: u32, property: u32, time: u32) -> Result<(), String> {
        let mut b = Vec::with_capacity(24);
        b.push(24);
        b.push(0);
        put16(&mut b, 6);
        put32(&mut b, window);
        put32(&mut b, selection);
        put32(&mut b, target);
        put32(&mut b, property);
        put32(&mut b, time);
        self.send(&b)
    }

    /// Makes `owner` the owner of `selection` from `time` on (SetSelectionOwner, opcode 22).
    pub fn set_selection_owner(&mut self, owner: u32, selection: u32, time: u32) -> Result<(), String> {
        let mut b = Vec::with_capacity(16);
        b.push(22);
        b.push(0);
        put16(&mut b, 4);
        put32(&mut b, owner);
        put32(&mut b, selection);
        put32(&mut b, time);
        self.send(&b)
    }

    /// Tells `requestor` that its selection is in `property`, or refused when `property` is 0: a SelectionNotify
    /// sent with SendEvent (opcode 25) and an empty event mask, so that it reaches the client that made the
    /// requestor's window (ICCCM 2.2).
    pub fn selection_notify(&mut self, requestor: u32, time: u32, selection: u32, target: u32, property: u32) -> Result<(), String> {
        let mut b = Vec::with_capacity(44);
        b.push(25);
        b.push(0);
        put16(&mut b, 11);
        put32(&mut b, requestor);
        put32(&mut b, 0);
        b.push(31);
        b.push(0);
        put16(&mut b, 0);
        put32(&mut b, time);
        put32(&mut b, requestor);
        put32(&mut b, selection);
        put32(&mut b, target);
        put32(&mut b, property);
        put32(&mut b, 0);
        put32(&mut b, 0);
        self.send(&b)
    }

    /// Appends nothing to a property of `window`: the server answers with a PropertyNotify that carries its time,
    /// the way ICCCM 2.1 gives a client a timestamp when no event brought one. `window` must select
    /// PropertyChange.
    pub fn touch_property(&mut self, window: u32, property: u32) -> Result<(), String> {
        let mut b = Vec::with_capacity(24);
        b.push(18);
        b.push(2);
        put16(&mut b, 6);
        put32(&mut b, window);
        put32(&mut b, property);
        put32(&mut b, STRING);
        b.push(8);
        b.push(0);
        b.push(0);
        b.push(0);
        put32(&mut b, 0);
        self.send(&b)
    }

    /// A property's value, deleted from the window once read: what a selection's requestor does (ICCCM 2.4).
    pub fn take_property(&mut self, window: u32, property: u32, limit: usize) -> Result<Vec<u8>, String> {
        let mut b = Vec::with_capacity(24);
        b.push(20);
        b.push(1);
        put16(&mut b, 6);
        put32(&mut b, window);
        put32(&mut b, property);
        put32(&mut b, 0);
        put32(&mut b, 0);
        put32(&mut b, ((limit + 3) / 4) as u32);
        self.send(&b)?;
        let r = self.reply()?;
        let format = r[1] as usize;
        let units = get32(&r, 16) as usize;
        let n = if format == 8 { units } else { 0 };
        if 32 + n > r.len() {
            return Ok(Vec::new());
        }
        Ok(r[32..32 + n].to_vec())
    }

    /// A window's width and height (GetGeometry, opcode 14).
    pub fn size(&mut self, window: u32) -> Result<(usize, usize), String> {
        let mut b = Vec::with_capacity(8);
        b.push(14);
        b.push(0);
        put16(&mut b, 2);
        put32(&mut b, window);
        self.send(&b)?;
        let r = self.reply()?;
        Ok((get16(&r, 16) as usize, get16(&r, 18) as usize))
    }

    /// Asks for a window's events, also on a window another client made (ChangeWindowAttributes, opcode 2, with
    /// the event-mask bit 0x800).
    pub fn select_input(&mut self, window: u32, events: u32) -> Result<(), String> {
        let mut b = Vec::with_capacity(16);
        b.push(2);
        b.push(0);
        put16(&mut b, 4);
        put32(&mut b, window);
        put32(&mut b, 0x800);
        put32(&mut b, events);
        self.send(&b)
    }

    /// DestroyWindow, opcode 4.
    pub fn destroy_window(&mut self, window: u32) -> Result<(), String> {
        let mut b = Vec::with_capacity(8);
        b.push(4);
        b.push(0);
        put16(&mut b, 2);
        put32(&mut b, window);
        self.send(&b)
    }

    pub fn map_window(&mut self, window: u32) -> Result<(), String> {
        let mut b = Vec::with_capacity(8);
        b.push(8);
        b.push(0);
        put16(&mut b, 2);
        put32(&mut b, window);
        self.send(&b)
    }

    /// Draws `pixels`, `width` by `height` pixels of 4 bytes (blue, green, red, unused), at `x`, `y` in the window.
    /// A request may not exceed the server's maximum, so a large image goes in bands of rows.
    pub fn put_image(&mut self, window: u32, gc: u32, x: usize, y: usize, width: usize, height: usize, pixels: &[u8]) -> Result<(), String> {
        let row = width * 4;
        if row == 0 || height == 0 {
            return Ok(());
        }
        let room = if self.max_request_bytes > 24 { self.max_request_bytes - 24 } else { 0 };
        let rows = room / row;
        if rows == 0 {
            return Err(String::from("the window is wider than one request to the X server can carry"));
        }
        let mut done = 0;
        while done < height {
            let n = if height - done < rows { height - done } else { rows };
            let mut b = Vec::with_capacity(24);
            b.push(72);
            // ZPixmap.
            b.push(2);
            put16(&mut b, 6 + n * width);
            put32(&mut b, window);
            put32(&mut b, gc);
            put16(&mut b, width);
            put16(&mut b, n);
            put16(&mut b, x);
            put16(&mut b, y + done);
            b.push(0);
            b.push(self.depth);
            put16(&mut b, 0);
            self.send(&b)?;
            self.send(&pixels[done * row..(done + n) * row])?;
            done += n;
        }
        Ok(())
    }
}
