// Copyright 2026 olivetty (https://github.com/olivetty)
// SPDX-License-Identifier: AGPL-3.0-only

//! A client of the X Window System that speaks the protocol itself over the server's Unix socket, with no Xlib
//! and no XCB: enough to open a window, name it, draw pixels into it and read the keyboard and the mouse. On a
//! desktop that runs Wayland, such as GNOME, the X server is XWayland.
//!
//! The protocol is the X Window System Protocol, X Version 11 (x.org). Every number on the wire is in the byte
//! order that the client names first; this client names little-endian.

use std::io::Read;

use crate::unix;

pub const KEY_PRESS: u32 = 1;
pub const KEY_RELEASE: u32 = 1 << 1;
pub const BUTTON_PRESS: u32 = 1 << 2;
pub const POINTER_MOTION: u32 = 1 << 6;
pub const EXPOSURE: u32 = 1 << 15;
pub const STRUCTURE_NOTIFY: u32 = 1 << 17;
pub const PROPERTY_CHANGE: u32 = 1 << 22;

pub const ATOM: u32 = 4;
pub const STRING: u32 = 31;
pub const WM_NAME: u32 = 39;
pub const WM_CLASS: u32 = 67;
pub const CARDINAL: u32 = 6;

fn put16(b: &mut Vec<u8>, v: usize) {
    b.push((v & 0xff) as u8);
    b.push(((v >> 8) & 0xff) as u8);
}

fn put32(b: &mut Vec<u8>, v: u32) {
    let bytes = v.to_le_bytes();
    b.extend_from_slice(&bytes);
}

fn get16(b: &[u8], i: usize) -> u32 {
    (b[i] as u32) | ((b[i + 1] as u32) << 8)
}

fn get32(b: &[u8], i: usize) -> u32 {
    u32::from_le_bytes([b[i], b[i + 1], b[i + 2], b[i + 3]])
}

fn signed16(b: &[u8], i: usize) -> i32 {
    let v = get16(b, i) as i32;
    if v >= 32768 { v - 65536 } else { v }
}

fn pad(b: &mut Vec<u8>) {
    while b.len() % 4 != 0 {
        b.push(0);
    }
}

fn be16(b: &[u8], i: usize) -> usize {
    ((b[i] as usize) << 8) | (b[i + 1] as usize)
}

/// One counted field of an Xauthority entry: where it is, and where the next one starts.
fn field(data: &[u8], p: usize) -> Option<(usize, usize, usize)> {
    if p + 2 > data.len() {
        return None;
    }
    let n = be16(data, p);
    if p + 2 + n > data.len() {
        return None;
    }
    Some((p + 2, p + 2 + n, p + 2 + n))
}

/// The MIT-MAGIC-COOKIE-1 for display `number` in an Xauthority file.
fn find_cookie(data: &[u8], number: &[u8]) -> Option<Vec<u8>> {
    let mut p = 0;
    while p + 2 <= data.len() {
        p += 2;
        let (_, _, next) = field(data, p)?;
        let (ns, ne, next) = field(data, next)?;
        let (ms, me, next) = field(data, next)?;
        let (ds, de, next) = field(data, next)?;
        p = next;
        let name = &data[ms..me];
        let display = &data[ns..ne];
        if name == b"MIT-MAGIC-COOKIE-1" && (display.is_empty() || display == number) {
            return Some(data[ds..de].to_vec());
        }
    }
    None
}

/// The cookie that lets this user's programs open windows, from the file that XAUTHORITY names.
fn cookie(number: &[u8]) -> Option<Vec<u8>> {
    let path = match std::env::var("XAUTHORITY") {
        Ok(p) => p,
        Err(_) => match std::env::var("HOME") {
            Ok(h) => format!("{}/.Xauthority", h),
            Err(_) => return None,
        },
    };
    let mut file = match std::fs::File::open(path.as_str()) {
        Ok(f) => f,
        Err(_) => return None,
    };
    let mut data = Vec::new();
    if file.read_to_end(&mut data).is_err() {
        return None;
    }
    find_cookie(&data, number)
}

pub enum Event {
    /// A rectangle of the window (x, y, width, height) needs drawing again; the last number is how many more such
    /// events follow at once.
    Expose(usize, usize, usize, usize, u32),
    /// Part of a CopyArea's source could not be copied (GraphicsExposure), so that rectangle of the destination
    /// needs drawing again.
    Lost(usize, usize, usize, usize, u32),
    /// The window's new width and height.
    Resized(usize, usize),
    /// A key's code, whether it went down (or up), the server's time in ms, and the modifiers and buttons held
    /// (the state: Shift 1, Lock 2, Control 4, Mod1 8 to Mod5 0x80).
    Key(u8, bool, u32, u16),
    /// A mouse button pressed: which, where in the window, the server's time, and the modifiers held.
    Button(u8, i32, i32, u32, u16),
    Motion(i32, i32),
    /// The window manager asks the window to close, as its close button does.
    Close,
    /// A window was destroyed (DestroyNotify), by its id.
    Destroyed(u32),
    /// An error from the server: its code and the request it was about.
    Error(u8, u8),
    /// The answer to ConvertSelection (SelectionNotify): the selection, the target, and the property that holds
    /// the value, 0 if the owner refused or there is none.
    Selection(u32, u32, u32),
    /// The keyboard's mapping changed (MappingNotify): read it again.
    Mapping,
    /// Another client asks for a selection this one owns (SelectionRequest): time, requestor, selection, target,
    /// property.
    SelectionRequest(u32, u32, u32, u32, u32),
    /// Another client took a selection this one owned (SelectionClear): the selection.
    SelectionClear(u32),
    /// A property changed (PropertyNotify): window, property, the server's time.
    Property(u32, u32, u32),
    Other(u8),
}

pub struct Connection {
    socket: u32,
    input: Vec<u8>,
    start: usize,
    queued: Vec<Vec<u8>>,
    id_base: u32,
    id_mask: u32,
    next_id: u32,
    max_request_bytes: usize,
    pub root: u32,
    pub depth: u8,
    /// The lowest and highest key codes the server uses.
    pub min_keycode: u8,
    pub max_keycode: u8,
    wm_protocols: u32,
    wm_delete: u32,
    /// Prints every event but pointer motion to standard error, when LECTOR_DEBUG is set.
    debug: bool,
}

impl Connection {
    /// Connects to the X server that DISPLAY names, which must be on this computer.
    pub fn open() -> Result<Connection, String> {
        let display = match std::env::var("DISPLAY") {
            Ok(d) => d,
            Err(_) => return Err(String::from("DISPLAY is not set, so there is no X server to open a window on")),
        };
        let d = display.as_bytes();
        if d.is_empty() || d[0] != b':' {
            return Err(format!("only a display on this computer (such as :0) is supported, not {}", display));
        }
        let mut end = 1;
        while end < d.len() && d[end] >= b'0' && d[end] <= b'9' {
            end += 1;
        }
        let number = &d[1..end];
        if number.is_empty() {
            return Err(format!("cannot read the display number in {}", display));
        }
        let path = format!("/tmp/.X11-unix/X{}", String::from_utf8_lossy(number));
        let socket = match unix::connect(path.as_bytes()) {
            Ok(s) => s,
            Err(e) => return Err(format!("cannot connect to {}: {}", path, unix::error_name(e))),
        };
        let mut c = Connection {
            socket,
            input: Vec::new(),
            start: 0,
            queued: Vec::new(),
            id_base: 0,
            id_mask: 0,
            next_id: 1,
            max_request_bytes: 16384,
            root: 0,
            depth: 0,
            min_keycode: 8,
            max_keycode: 255,
            wm_protocols: 0,
            wm_delete: 0,
            debug: std::env::var("LECTOR_DEBUG").is_ok(),
        };

        let (name, data): (&[u8], Vec<u8>) = match cookie(number) {
            Some(k) => (b"MIT-MAGIC-COOKIE-1", k),
            None => (b"", Vec::new()),
        };
        let mut hello = Vec::new();
        hello.push(b'l');
        hello.push(0);
        put16(&mut hello, 11);
        put16(&mut hello, 0);
        put16(&mut hello, name.len());
        put16(&mut hello, data.len());
        put16(&mut hello, 0);
        hello.extend_from_slice(name);
        pad(&mut hello);
        hello.extend_from_slice(&data);
        pad(&mut hello);
        c.send(&hello)?;

        let head = c.take(8)?;
        let body = c.take(get16(&head, 6) as usize * 4)?;
        if head[0] == 0 {
            let n = head[1] as usize;
            let reason = if n <= body.len() { String::from_utf8_lossy(&body[..n]).into_owned() } else { String::new() };
            return Err(format!("the X server refused the connection: {}", reason));
        }
        if head[0] != 1 {
            return Err(String::from("the X server asks for a kind of authentication that lector does not know"));
        }
        if body.len() < 32 {
            return Err(String::from("the X server's greeting is cut short"));
        }
        c.id_base = get32(&body, 4);
        c.id_mask = get32(&body, 8);
        let vendor = get16(&body, 16) as usize;
        c.max_request_bytes = get16(&body, 18) as usize * 4;
        c.min_keycode = body[26];
        c.max_keycode = body[27];
        let formats = body[21] as usize;
        if body[22] != 0 {
            return Err(String::from("the X server wants pixels in big-endian order, which lector does not draw yet"));
        }
        let mut p = 32 + vendor;
        while p % 4 != 0 {
            p += 1;
        }
        let formats_at = p;
        p += 8 * formats;
        if body.len() < p + 40 {
            return Err(String::from("the X server's greeting is cut short"));
        }
        c.root = get32(&body, p);
        c.depth = body[p + 38];
        let mut bits = 0;
        let mut k = 0;
        while k < formats {
            let f = formats_at + 8 * k;
            if body[f] == c.depth {
                bits = body[f + 1];
            }
            k += 1;
        }
        if c.depth != 24 || bits != 32 {
            return Err(format!("the screen has {} bits of colour in {} bits a pixel; lector draws 24 in 32", c.depth, bits));
        }
        Ok(c)
    }

    fn send(&mut self, data: &[u8]) -> Result<(), String> {
        match unix::write_all(self.socket, data) {
            Ok(()) => Ok(()),
            Err(e) => Err(format!("writing to the X server failed: {}", unix::error_name(e))),
        }
    }

    fn fill(&mut self, need: usize) -> Result<(), String> {
        while self.input.len() - self.start < need {
            if self.start > 0 {
                self.input = self.input[self.start..].to_vec();
                self.start = 0;
            }
            let mut chunk = [0u8; 16384];
            let n = unix::read(self.socket, &mut chunk);
            if n == 0 {
                return Err(String::from("the X server closed the connection"));
            }
            if n < 0 {
                return Err(format!("reading from the X server failed: {}", unix::error_name(n)));
            }
            self.input.extend_from_slice(&chunk[..n as usize]);
        }
        Ok(())
    }

    fn take(&mut self, n: usize) -> Result<Vec<u8>, String> {
        self.fill(n)?;
        let v = self.input[self.start..self.start + n].to_vec();
        self.start += n;
        if self.start == self.input.len() {
            self.input.clear();
            self.start = 0;
        }
        Ok(v)
    }

    /// The next event, reply or error: 32 bytes, and a reply's extra words.
    fn message(&mut self) -> Result<Vec<u8>, String> {
        let mut m = self.take(32)?;
        if m[0] == 1 {
            let extra = get32(&m, 4) as usize * 4;
            if extra > 0 {
                let more = self.take(extra)?;
                m.extend_from_slice(&more);
            }
        }
        Ok(m)
    }

    /// The reply to the request just sent, keeping any event that comes before it.
    fn reply(&mut self) -> Result<Vec<u8>, String> {
        loop {
            let m = self.message()?;
            if m[0] == 1 {
                return Ok(m);
            }
            if m[0] == 0 {
                return Err(format!("the X server refused request {} with error {}", m[10], m[1]));
            }
            self.queued.push(m);
        }
    }

    /// Waits up to `ms` milliseconds for a message from the server: whether one is here.
    pub fn wait(&mut self, ms: u32) -> bool {
        self.has_pending() || unix::readable(self.socket, ms)
    }

    /// Waits up to `ms` milliseconds for a message from the server or for `other` to have something to read:
    /// whether each has.
    pub fn wait_either(&mut self, other: u32, ms: u32) -> (bool, bool) {
        if self.has_pending() {
            return (true, unix::readable(other, 0));
        }
        unix::readable_either(self.socket, other, ms)
    }

    /// Whether another message is already here, so that drawing can wait until the queue is empty.
    pub fn has_pending(&self) -> bool {
        !self.queued.is_empty() || self.input.len() - self.start >= 32
    }

    pub fn new_id(&mut self) -> u32 {
        let id = self.id_base | (self.next_id & self.id_mask);
        self.next_id += 1;
        id
    }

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

    pub fn debugging(&self) -> bool {
        self.debug
    }

    /// Waits until the server has handled every request sent so far.
    pub fn sync(&mut self) -> Result<(), String> {
        // GetInputFocus, which has a short reply.
        self.send(&[43, 0, 1, 0])?;
        self.reply()?;
        Ok(())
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

    pub fn next_event(&mut self) -> Result<Event, String> {
        let m = if self.queued.is_empty() { self.message()? } else { self.queued.remove(0) };
        let code = m[0] & 0x7f;
        if self.debug && code != 6 {
            let synthetic = if m[0] & 0x80 != 0 { " (sent by another client)" } else { "" };
            eprintln!("lector: X event {} detail {} state {}{}", code, m[1], get16(&m, 28), synthetic);
        }
        let event = match code {
            0 => Event::Error(m[1], m[10]),
            2 => Event::Key(m[1], true, get32(&m, 4), get16(&m, 28) as u16),
            3 => Event::Key(m[1], false, get32(&m, 4), get16(&m, 28) as u16),
            4 => Event::Button(m[1], signed16(&m, 24), signed16(&m, 26), get32(&m, 4), get16(&m, 28) as u16),
            6 => Event::Motion(signed16(&m, 24), signed16(&m, 26)),
            12 => Event::Expose(get16(&m, 8) as usize, get16(&m, 10) as usize, get16(&m, 12) as usize, get16(&m, 14) as usize, get16(&m, 16)),
            13 => Event::Lost(get16(&m, 8) as usize, get16(&m, 10) as usize, get16(&m, 12) as usize, get16(&m, 14) as usize, get16(&m, 18)),
            17 => Event::Destroyed(get32(&m, 8)),
            22 => Event::Resized(get16(&m, 20) as usize, get16(&m, 22) as usize),
            31 => Event::Selection(get32(&m, 12), get32(&m, 16), get32(&m, 20)),
            34 => Event::Mapping,
            30 => Event::SelectionRequest(get32(&m, 4), get32(&m, 12), get32(&m, 16), get32(&m, 20), get32(&m, 24)),
            29 => Event::SelectionClear(get32(&m, 12)),
            28 => Event::Property(get32(&m, 4), get32(&m, 8), get32(&m, 12)),
            33 => {
                if self.wm_delete != 0 && get32(&m, 8) == self.wm_protocols && get32(&m, 12) == self.wm_delete {
                    Event::Close
                } else {
                    Event::Other(code)
                }
            }
            _ => Event::Other(code),
        };
        Ok(event)
    }
}
