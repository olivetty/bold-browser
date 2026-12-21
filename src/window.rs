// Copyright 2026 olivetty (https://github.com/olivetty)
// SPDX-License-Identifier: AGPL-3.0-only

//! `lector --window [URL]`: pages as lector reads them, in a window that lector draws itself. The page is laid out
//! once (text.rs) and drawn into a frame kept in memory; scrolling copies the window onto itself and draws only the
//! strip that comes into view (docs/WINDOW.md says why). Click a link to follow it.
//!
//! A bar at the top holds back, forward and reload, and the address: click it (or Ctrl + L, Alt + D, F6) to type
//! another and Enter to open it, as in Chrome. History is the standard's session history: opening a page drops the
//! pages ahead (HTML, "clear the forward session history").
//!
//! Keys: Up, Down, Page Up, Page Down, Space, Home, End; BackSpace, Alt + Left or the mouse's back button; Alt +
//! Right or the forward button; F5 or Ctrl + R reloads; Escape stops a load; Ctrl + Q closes the window. Keys are
//! read through the server's keyboard map (keys.rs), so they follow the layout.
//!
//! Tabs, with Chrome's keys: Ctrl + T, Ctrl + W, Ctrl + Tab, Ctrl + Page Up and Down, Ctrl + 1 to 9, Ctrl + Shift
//! + T; a middle click or Ctrl + click on a link opens it in a tab behind. Pages load in the background
//! (loader.rs), so the window answers while a hundred tabs load. The right button opens a menu for the tab, the
//! address bar, the link or the page.
//!
//! Two views of a page (agent.rs): as a person reads it, laid out, and as an agent reads it, the Markdown as it is;
//! the switch at the toolbar's right or Ctrl + U changes it. F12 or Ctrl + Shift + I opens the debug panel
//! (debug.rs), as Chrome's DevTools: the measurements, then Network, Console, Tabs and Agent.
//!
//! The window keeps its tabs, the page in front and the place in it between runs (session.rs): in
//! ~/.local/state/lector, or in development in DIR. There, tools/dev.sh runs `--hold DIR`, which makes a window and
//! keeps it, and each new build as `--window --into DIR`, which draws into that window, so that each build takes
//! over the same window at the same page and place; the panel's lines show what the build loop writes to
//! DIR/status. Rattle's library cannot start a program (it has no fork or exec), so the loop that builds and starts
//! each build is that script; the window and all in it are the same program in both.

use std::io::Read;
use std::time::Instant;

use crate::field;
use crate::field::Field;
use crate::icon;
use crate::keys;
use crate::keys::Keymap;
use crate::loader::{Done, Loader};
use crate::text;
use crate::text::Page;
use crate::unix;
use crate::x11;
use crate::x11::{Connection, Event};

mod address;
mod agent;
mod bench;
mod clipboard;
mod control;
mod debug;
mod events;
mod loading;
mod menu;
mod session;
mod tabs;
mod view;
mod web;
mod web_bench;

use bench::*;
use control::Controlled;
use debug::*;
use menu::*;
use session::*;
use tabs::*;
use web::Web;
pub use events::run;
pub use tabs::read_list;

const BAR_BACK: [u8; 3] = [28, 30, 34];
const BAR_TEXT: [u8; 3] = [222, 221, 214];
const BAR_GOOD: [u8; 3] = [126, 206, 126];
const BAR_WAIT: [u8; 3] = [238, 194, 84];
const BAR_FAILED: [u8; 3] = [128, 26, 26];
const TOOL_BACK: [u8; 3] = [234, 232, 226];
const TOOL_LINE: [u8; 3] = [208, 205, 196];
const TOOL_TEXT: [u8; 3] = [40, 40, 44];
const TOOL_OFF: [u8; 3] = [184, 182, 176];
const FIELD_BACK: [u8; 3] = [255, 255, 255];
const FIELD_EDGE: [u8; 3] = [196, 193, 184];
const FIELD_FOCUS: [u8; 3] = [66, 118, 204];
const SELECTED: [u8; 3] = [184, 207, 242];
const NOTICE: [u8; 3] = [168, 52, 40];
const STRIP_BACK: [u8; 3] = [200, 197, 188];
const STRIP_TEXT: [u8; 3] = [72, 72, 78];
const TAB_BACK: [u8; 3] = [220, 218, 211];
const MENU_BACK: [u8; 3] = [252, 251, 249];
const MENU_EDGE: [u8; 3] = [150, 147, 138];
/// STRING, a predefined atom: Latin-1 text, asked for when the owner of a selection has no UTF8_STRING.
const STRING: u32 = 31;
/// PRIMARY, a predefined atom: the text selected last, pasted with the middle button.
const PRIMARY: u32 = 1;

fn ms(since: &Instant) -> f64 {
    since.elapsed().as_secs_f64() * 1000.0
}

/// A line of /proc/self/status, in KB: VmRSS is the memory held now, VmHWM the most ever held. The man page warns
/// that both are approximate.
fn memory_kb(key: &[u8]) -> usize {
    let mut file = match std::fs::File::open("/proc/self/status") {
        Ok(f) => f,
        Err(_) => return 0,
    };
    let mut text = Vec::new();
    if file.read_to_end(&mut text).is_err() {
        return 0;
    }
    let mut i = 0;
    while i + key.len() <= text.len() {
        if &text[i..i + key.len()] == key {
            let mut j = i + key.len();
            while j < text.len() && (text[j] == b' ' || text[j] == b'\t') {
                j += 1;
            }
            let mut n = 0usize;
            while j < text.len() && text[j] >= b'0' && text[j] <= b'9' {
                n = n * 10 + (text[j] - b'0') as usize;
                j += 1;
            }
            return n;
        }
        i += 1;
    }
    0
}

/// How many screen pixels make one CSS pixel: `Xft.dpi` / 96 from the root window's RESOURCE_MANAGER, unless
/// LECTOR_SCALE says otherwise; 1 when neither is set.
fn screen_scale(c: &mut Connection) -> Result<f32, String> {
    if let Ok(v) = std::env::var("LECTOR_SCALE") {
        if let Ok(s) = v.parse::<f32>() {
            if s >= 0.5 && s <= 8.0 {
                return Ok(s);
            }
        }
    }
    let root = c.root;
    let resources = c.get_property(root, 23, 1 << 16)?;
    let key = b"Xft.dpi:";
    let mut i = 0;
    while i + key.len() <= resources.len() {
        if &resources[i..i + key.len()] == key && (i == 0 || resources[i - 1] == b'\n') {
            let mut j = i + key.len();
            while j < resources.len() && (resources[j] == b' ' || resources[j] == b'\t') {
                j += 1;
            }
            let mut dpi = 0usize;
            while j < resources.len() && resources[j] >= b'0' && resources[j] <= b'9' && dpi < 10000 {
                dpi = dpi * 10 + (resources[j] - b'0') as usize;
                j += 1;
            }
            if dpi >= 48 {
                return Ok(dpi as f32 / 96.0);
            }
        }
        i += 1;
    }
    Ok(1.0)
}

/// Writes a file of the development directory whole: to a new name first, then renamed over the old one, so that
/// a reader never sees half of it.
fn save(dir: &str, name: &str, data: &[u8]) {
    let fresh = format!("{}/{}.new", dir, name);
    let path = format!("{}/{}", dir, name);
    if std::fs::write(&fresh, data).is_ok() {
        let _ = std::fs::rename(&fresh, &path);
    }
}

fn number(s: &[u8]) -> i64 {
    let mut n: i64 = 0;
    let mut i = 0;
    let negative = !s.is_empty() && s[0] == b'-';
    if negative {
        i = 1;
    }
    while i < s.len() && s[i] >= b'0' && s[i] <= b'9' && n < 1_000_000_000_000 {
        n = n * 10 + (s[i] - b'0') as i64;
        i += 1;
    }
    if negative { -n } else { n }
}

fn lines(s: &[u8]) -> Vec<Vec<u8>> {
    let mut out = Vec::new();
    let mut start = 0;
    let mut i = 0;
    while i <= s.len() {
        if i == s.len() || s[i] == b'\n' {
            if i > start || i < s.len() {
                out.push(s[start..i].to_vec());
            }
            start = i + 1;
        }
        i += 1;
    }
    out
}

const WELCOME: &str = "# lector

A reader for AI agents, written in Rattle. It shows a page in two ways: as a person reads it, and as an agent gets
it, Markdown with nothing else. The switch at the top right, or Ctrl + U, changes the view.

Type an address above, or start it with one: `lector --window https://en.wikipedia.org/wiki/Romania`

- Scroll with the wheel, the arrow keys, Page Up, Page Down, Space, Home and End.
- Click a blue link to follow it. Back and forward: the arrows at the top, Alt + Left and Alt + Right, BackSpace, or
  the mouse's side buttons. F5 or Ctrl + R reloads.
- Click the address, or press Ctrl + L, to type another; Enter opens it, Escape gives up. Ctrl + V pastes.
- Tabs: Ctrl + T, Ctrl + W, Ctrl + Tab, Ctrl + 1 to 9, Ctrl + Shift + T; a middle click opens a link behind. The
  right button opens a menu.
- F12 opens the debug panel: network, console, tabs, and what an agent gets.
- Ctrl + Q closes the window; its tabs come back the next time.
";

/// A page left for another: its address, its Markdown and where it was scrolled to.
struct Visit {
    address: Vec<u8>,
    source: Vec<u8>,
    scroll: i32,
}

struct Browser {
    c: Connection,
    window: u32,
    gc: u32,
    net_name: u32,
    utf8: u32,
    width: usize,
    height: usize,
    scale: f32,
    frame: Vec<u8>,
    page: Page,
    address: Vec<u8>,
    scroll: i32,
    history: Vec<Visit>,
    /// The pages ahead, after going back: the last is the next.
    forward: Vec<Visit>,
    keymap: Keymap,
    /// The address being typed, while the address bar has the keyboard.
    field: Option<Field>,
    /// Why the typed address was not opened, shown in the address bar until the next key.
    notice: Vec<u8>,
    clipboard: u32,
    paste_property: u32,
    targets: u32,
    /// A window of this process's own, never shown, for selections: a selection's answer goes to the client that
    /// made the requestor's window, and in the development loop the page's window is the holder's.
    sel_window: u32,
    /// The selections this window owns and their text (copy).
    owned: Vec<(u32, Vec<u8>)>,
    /// The selection asked for and the time of the event that asked, to ask again for STRING if need be.
    paste_from: (u32, u32),
    /// The tabs, the one in front, the first that the strip shows, how many were opened from the one in front (the
    /// next goes after them), and the tabs closed, for Ctrl + Shift + T.
    tabs: Vec<Tab>,
    current: usize,
    first_tab: usize,
    opened: usize,
    closed: Vec<Tab>,
    loader: Loader,
    /// The tab in front has not loaded yet: it shows a placeholder, which goes into no history.
    blank: bool,
    menu: Option<Menu>,
    /// lector-web's view of the page, when the helper runs (web.rs).
    web: Web,
    /// The socket through which an agent drives this window, and its requests waiting (control.rs).
    control: Controlled,
    /// "Paste and go": open what comes from the clipboard.
    paste_go: bool,
    /// Each page that came: how long it took, whether it failed, the address, why (for the bench).
    loads_log: Vec<(f64, bool, Vec<u8>, String)>,
    /// Each page that came, for the debug panel's Network section (debug.rs).
    net: Vec<Net>,
    /// The Console section's lines: seconds since the window opened, and what happened.
    console: Vec<(f64, Vec<u8>)>,
    /// The debug panel's section, and its first row shown.
    panel: usize,
    panel_scroll: usize,
    /// When the window opened.
    born: Instant,
    /// Where the window keeps its tabs, page and place between runs (session.rs); none in a bench.
    keep: Option<String>,
    /// What DIR/tabs holds, in development, and whether the last build's tabs are open again (until then
    /// DIR/tabs is left as it is).
    saved_tabs: Vec<u8>,
    tabs_back: bool,
    /// Whether the bar of measurements shows, at the bottom.
    bar: bool,
    /// The development directory, when a build loop runs this window.
    dev: Option<String>,
    /// What DIR/status said last: its first line, and the lines after it.
    status: Vec<u8>,
    message: Vec<Vec<u8>>,
    saved: (i32, Vec<u8>),
    // What the event loop measured.
    started_ms: f64,
    fetch_ms: f64,
    layout_ms: f64,
    full_frames: usize,
    full_ms: f64,
    last_full_ms: f64,
    scrolls: usize,
    scroll_ms: f64,
    last_step_ms: f64,
    /// The scroll steps since the last tick: their sum, count and longest, for the bar.
    steps: (f64, usize, f64),
    shown_steps: (f64, f64),
    scroll_bytes: usize,
    lost: usize,
    shown: usize,
    shown_rate: f64,
    tick: Instant,
}

/// The server's keyboard map, read once at the start and again when it changes.
fn read_keymap(c: &mut Connection) -> Result<Keymap, String> {
    let (per, syms) = c.keyboard_mapping()?;
    let (mods_per, mods) = c.modifier_mapping()?;
    Ok(Keymap::new(c.min_keycode, per, syms, mods_per, &mods))
}

/// Fills the rectangle from (`x0`, `y0`) to (`x1`, `y1`) of the frame with one color, within its bounds.
fn rect(frame: &mut [u8], width: usize, x0: usize, x1: usize, y0: usize, y1: usize, color: [u8; 3]) {
    let height = if width > 0 { frame.len() / (width * 4) } else { 0 };
    let x1 = if x1 > width { width } else { x1 };
    let y1 = if y1 > height { height } else { y1 };
    let mut y = y0;
    while y < y1 {
        let mut x = x0;
        while x < x1 {
            let o = (y * width + x) * 4;
            frame[o] = color[2];
            frame[o + 1] = color[1];
            frame[o + 2] = color[0];
            frame[o + 3] = 0;
            x += 1;
        }
        y += 1;
    }
}

/// What a new window tells the window manager: its class, which the launcher's StartupWMClass names, its icon
/// (icon.rs), and that it takes the close button's message.
fn name_window(c: &mut Connection, window: u32) -> Result<(), String> {
    c.change_property(window, x11::WM_CLASS, x11::STRING, 8, b"lector\0lector\0")?;
    let net_icon = c.intern_atom(b"_NET_WM_ICON")?;
    c.change_property(window, net_icon, x11::CARDINAL, 32, &icon::property())?;
    c.take_close(window)
}

/// `lector --hold DIR`: makes the window that the development builds draw into, writes its id to DIR/window and
/// keeps it until its close button is pressed or a build destroys it (Escape or Q).
pub fn hold(dir: &str) -> Result<(), String> {
    let mut c = Connection::open()?;
    let scale = screen_scale(&mut c)?;
    let width = (720.0 * scale) as usize;
    let height = (900.0 * scale) as usize;
    let paper = ((text::PAPER[0] as u32) << 16) | ((text::PAPER[1] as u32) << 8) | (text::PAPER[2] as u32);
    let window = c.create_window(width, height, paper, x11::STRUCTURE_NOTIFY)?;
    let utf8 = c.intern_atom(b"UTF8_STRING")?;
    let net_name = c.intern_atom(b"_NET_WM_NAME")?;
    c.change_property(window, net_name, utf8, 8, "lector (development)".as_bytes())?;
    c.change_property(window, x11::WM_NAME, x11::STRING, 8, b"lector (development)")?;
    name_window(&mut c, window)?;
    c.map_window(window)?;
    c.sync()?;
    save(dir, "window", format!("{}\n", window).as_bytes());
    loop {
        match c.next_event()? {
            Event::Close => {
                c.destroy_window(window)?;
                c.sync()?;
                break;
            }
            Event::Destroyed(w) => {
                if w == window {
                    break;
                }
            }
            _ => {}
        }
    }
    let _ = std::fs::remove_file(format!("{}/window", dir));
    Ok(())
}
