// Copyright 2026 olivetty (https://github.com/olivetty)
// SPDX-License-Identifier: AGPL-3.0-only

//! Holding another program's window inside one of ours, by the XEmbed protocol (freedesktop.org, version 0.5): a
//! child window that the other program's window goes into, moving and sizing them, the protocol's messages, and the
//! keys that this side, which keeps the X focus, sends on to the other.

use super::*;

/// XEmbed's messages, in a ClientMessage of type _XEMBED: data[1] is one of these.
pub const XEMBED_EMBEDDED_NOTIFY: u32 = 0;
pub const XEMBED_WINDOW_ACTIVATE: u32 = 1;
pub const XEMBED_REQUEST_FOCUS: u32 = 3;
pub const XEMBED_FOCUS_IN: u32 = 4;
pub const XEMBED_FOCUS_OUT: u32 = 5;
pub const XEMBED_FOCUS_NEXT: u32 = 6;
pub const XEMBED_FOCUS_PREV: u32 = 7;
/// The detail of FOCUS_IN: keep the focus where it was in the client, or give it to its first or last widget.
pub const XEMBED_FOCUS_CURRENT: u32 = 0;
pub const XEMBED_FOCUS_FIRST: u32 = 1;
pub const XEMBED_FOCUS_LAST: u32 = 2;

impl Connection {
    /// A window inside `parent` at `x`, `y`, not yet mapped, with `background` behind what its children leave, and
    /// reporting `events` (CreateWindow, opcode 1, with the background pixel and the event mask).
    pub fn create_child(&mut self, parent: u32, x: usize, y: usize, width: usize, height: usize, background: u32, events: u32) -> Result<u32, String> {
        let id = self.new_id();
        let mut b = Vec::with_capacity(40);
        b.push(1);
        b.push(0);
        put16(&mut b, 10);
        put32(&mut b, id);
        put32(&mut b, parent);
        put16(&mut b, x);
        put16(&mut b, y);
        put16(&mut b, if width > 0 { width } else { 1 });
        put16(&mut b, if height > 0 { height } else { 1 });
        put16(&mut b, 0);
        // InputOutput, the parent's visual.
        put16(&mut b, 1);
        put32(&mut b, 0);
        put32(&mut b, 0x802);
        put32(&mut b, background);
        put32(&mut b, events);
        self.send(&b)?;
        Ok(id)
    }

    /// An invisible window inside `parent`, at -1, -1 and 1 pixel wide, that takes no drawing and reports `events`
    /// (CreateWindow of class InputOnly): GTK's focus window, which keeps the keys of a window that holds another
    /// program's, wherever the pointer is.
    pub fn create_input_only(&mut self, parent: u32, events: u32) -> Result<u32, String> {
        let id = self.new_id();
        let mut b = Vec::with_capacity(36);
        b.push(1);
        b.push(0);
        put16(&mut b, 9);
        put32(&mut b, id);
        put32(&mut b, parent);
        // x and y as -1, then 1 by 1, no border, InputOnly, the parent's visual.
        put16(&mut b, 0xffff);
        put16(&mut b, 0xffff);
        put16(&mut b, 1);
        put16(&mut b, 1);
        put16(&mut b, 0);
        put16(&mut b, 2);
        put32(&mut b, 0);
        put32(&mut b, 0x800);
        put32(&mut b, events);
        self.send(&b)?;
        Ok(id)
    }

    /// Gives `window` the keyboard, which goes back to its parent if it is unmapped (SetInputFocus, opcode 42).
    pub fn set_input_focus(&mut self, window: u32, time: u32) -> Result<(), String> {
        let mut b = Vec::with_capacity(12);
        b.push(42);
        // RevertToParent.
        b.push(2);
        put16(&mut b, 3);
        put32(&mut b, window);
        put32(&mut b, time);
        self.send(&b)
    }

    /// The window that has the keyboard now (GetInputFocus, opcode 43).
    pub fn input_focus(&mut self) -> Result<u32, String> {
        self.send(&[43, 0, 1, 0])?;
        let r = self.reply()?;
        Ok(get32(&r, 8))
    }

    /// Moves and sizes a window (ConfigureWindow, opcode 12, with x, y, width and height).
    pub fn configure(&mut self, window: u32, x: usize, y: usize, width: usize, height: usize) -> Result<(), String> {
        let mut b = Vec::with_capacity(28);
        b.push(12);
        b.push(0);
        put16(&mut b, 7);
        put32(&mut b, window);
        put16(&mut b, 0xf);
        put16(&mut b, 0);
        put32(&mut b, x as u32);
        put32(&mut b, y as u32);
        put32(&mut b, if width > 0 { width as u32 } else { 1 });
        put32(&mut b, if height > 0 { height as u32 } else { 1 });
        self.send(&b)
    }

    /// UnmapWindow, opcode 10.
    pub fn unmap_window(&mut self, window: u32) -> Result<(), String> {
        let mut b = Vec::with_capacity(8);
        b.push(10);
        b.push(0);
        put16(&mut b, 2);
        put32(&mut b, window);
        self.send(&b)
    }

    /// Sends a 32-byte event to the client that made `window`, with no event mask and no propagation (SendEvent,
    /// opcode 25), as XEmbed asks.
    fn send_event(&mut self, window: u32, event: &[u8]) -> Result<(), String> {
        let mut b = Vec::with_capacity(44);
        b.push(25);
        b.push(0);
        put16(&mut b, 11);
        put32(&mut b, window);
        put32(&mut b, 0);
        let mut k = 0;
        while k < 32 {
            b.push(if k < event.len() { event[k] } else { 0 });
            k += 1;
        }
        self.send(&b)
    }

    /// Tells `window` that it is where it is, at `x`, `y` and of this size, without moving it: a ConfigureNotify sent
    /// to its client, as GtkSocket answers a plug that asked for another size.
    pub fn send_configure(&mut self, window: u32, x: usize, y: usize, width: usize, height: usize) -> Result<(), String> {
        let mut e = Vec::with_capacity(32);
        e.push(22);
        e.push(0);
        put16(&mut e, 0);
        // The event's window and the window, no sibling above.
        put32(&mut e, window);
        put32(&mut e, window);
        put32(&mut e, 0);
        put16(&mut e, x);
        put16(&mut e, y);
        put16(&mut e, width);
        put16(&mut e, height);
        // No border, not override-redirect.
        put16(&mut e, 0);
        e.push(0);
        e.push(0);
        self.send_event(window, &e)
    }

    /// An XEmbed message to `window`: a ClientMessage of type `xembed` (the atom _XEMBED), format 32, whose data
    /// are the time, the message, its detail and two more words.
    pub fn xembed(&mut self, window: u32, xembed: u32, time: u32, message: u32, detail: u32, data1: u32, data2: u32) -> Result<(), String> {
        let mut e = Vec::with_capacity(32);
        e.push(33);
        e.push(32);
        put16(&mut e, 0);
        put32(&mut e, window);
        put32(&mut e, xembed);
        put32(&mut e, time);
        put32(&mut e, message);
        put32(&mut e, detail);
        put32(&mut e, data1);
        put32(&mut e, data2);
        self.send_event(window, &e)
    }

    /// Sends a key on to the embedded `window`, as XEmbed's embedder does: a KeyPress or KeyRelease event whose
    /// window is the client's, with the key's code, the server's time and the modifiers held.
    pub fn forward_key(&mut self, window: u32, code: u8, down: bool, time: u32, state: u16) -> Result<(), String> {
        let mut e = Vec::with_capacity(32);
        e.push(if down { 2 } else { 3 });
        e.push(code);
        put16(&mut e, 0);
        put32(&mut e, time);
        put32(&mut e, self.root);
        put32(&mut e, window);
        // No child, the pointer's places as 0, the state, and same-screen.
        put32(&mut e, 0);
        put32(&mut e, 0);
        put32(&mut e, 0);
        put16(&mut e, state as usize);
        e.push(1);
        e.push(0);
        self.send_event(window, &e)
    }
}
