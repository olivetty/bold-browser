//! The window: a toolbar, which is a page of ours, over the page of the tab in front.
//!
//! Only the tab in front has a browser. A tab left goes to sleep: its browser is closed, and what is kept is its
//! address, its place and the pages before it. It wakes when it comes back.
//!
//! All of it lives on CEF's UI thread. CEF calls back in the middle of a call, so nothing here calls CEF while it
//! holds the state: take what is needed out of `with`, then call.

mod commands;
mod events;
mod mini;
#[cfg(target_os = "macos")]
mod now;
mod past;
mod player;
mod popup;
mod processes;
mod session;
mod stats;
mod suggest;
mod tabs;

#[cfg(target_os = "macos")]
pub use commands::asked;
pub use commands::command;
pub use events::*;
pub use mini::{is_on as mini_is_on, quit};
pub use popup::popup_titled;
pub use tabs::{open, shared, used};

use std::cell::RefCell;

use cef::*;
use serde_json::{Value, json};

use crate::browser::{Role, client};
use crate::glue::{lent, string};
use crate::{agent, app, shields, theme, update};
use tabs::Tab;

const BAR_HEIGHT: i32 = 84;
/// Of it, the strip of tabs.
const STRIP_HEIGHT: f32 = 40.0;
const BAR: &str = include_str!("../ui/bar.html");
const READER: &str = include_str!("../ui/reader.html");
const HISTORY_PAGE: &str = include_str!("../ui/history.html");
/// The address of the page with the history.
const HISTORY: &str = "lector:history";
const HISTORY_ICON: &str = "data:image/svg+xml,%3Csvg xmlns='http://www.w3.org/2000/svg' viewBox='0 0 16 16' fill='none' stroke='%237a88a8' stroke-width='1.8' stroke-linecap='round'%3E%3Ccircle cx='8' cy='8' r='6'/%3E%3Cpath d='M8 4.500V8l2.500 1.500'/%3E%3C/svg%3E";
const ICON: &[u8] = include_bytes!("../../data/icon/lector-128.png");

#[derive(Default)]
struct Shell {
    window: Option<Window>,
    bar: Option<BrowserView>,
    content: Option<Panel>,
    /// How far the toolbar's page reaches over the tab's, for the list under the address.
    list: i32,
    tabs: Vec<Tab>,
    front: usize,
    next: u32,
    /// Goes up each time a tab comes to the front.
    turn: u64,
    /// The person wants no history kept; and wants the search engine asked while they type.
    no_history: bool,
    online: bool,
    /// What is in the address field, as it was typed.
    typed: String,
    /// Closed tabs, the last one last, for Ctrl + Shift + T.
    closed: Vec<Tab>,
    /// Views taken out of the window, freed once the event that took them is over.
    leaving: Vec<BrowserView>,
    fullscreen: bool,
    saving: bool,
    size: WindowSize,
    /// What plays ends with the window, as the person chose.
    no_mini: bool,
    /// The card is only a small square.
    small: bool,
    /// Closed by the person, while something still plays; and how many times that was.
    hidden: bool,
    hides: u32,
    /// Which of lector's windows the person is in: 0 for this one, or the browser of a popup.
    active: Option<i32>,
    /// The tabs asked, as the window closes, whether they play.
    asked: Vec<u32>,
    /// It closes now, whatever plays.
    closing: bool,
}

/// The window's own size, kept from one run to the next. Its place is the desktop's to choose.
#[derive(Clone, Copy)]
struct WindowSize {
    width: i32,
    height: i32,
    maximized: bool,
}

impl Default for WindowSize {
    fn default() -> WindowSize {
        WindowSize { width: 1200, height: 860, maximized: false }
    }
}

thread_local!(static SHELL: RefCell<Shell> = RefCell::default());

fn with<T>(work: impl FnOnce(&mut Shell) -> T) -> T {
    SHELL.with_borrow_mut(work)
}

fn front() -> Option<u32> {
    with(|s| s.tabs.get(s.front).map(|t| t.id))
}

/// Something of tab `id`, if it is still open.
fn tab<T>(id: u32, work: impl FnOnce(&mut Tab) -> T) -> Option<T> {
    with(|s| s.tabs.iter_mut().find(|t| t.id == id).map(work))
}

pub fn is_open() -> bool {
    with(|s| s.window.is_some())
}

/// Whether the person is in a window that a page opened, or in DevTools.
#[cfg(target_os = "macos")]
pub fn in_popup() -> bool {
    with(|s| s.active.is_some_and(|a| a != 0))
}

/// Shows the window, with the tabs it had, and opens `url` in it if there is one.
pub fn show(url: Option<String>) {
    let window = with(|s| s.window.clone());
    match (window, url) {
        (Some(window), url) => {
            let back = mini::unhide(&window);
            // On Wayland a window may not come forward by itself, and a new one may: it is taken away and shown again.
            if cfg!(target_os = "linux") && !back && window.is_active() == 0 { window.hide(); window.show(); }
            window.restore();
            window.activate();
            match url {
                Some(url) => open(&url, true),
                None if back => tabs::wake_front(),
                None => {}
            }
        }
        (None, url) => {
            theme::start();
            #[cfg(target_os = "macos")]
            crate::mac::in_dock(true);
            window_create_top_level(Some(&mut Frame_::new(url, session::size())));
        }
    }
}

/// A page of ours, as an address that loads nothing from outside.
fn ours(html: &str) -> String {
    let encoded = CefString::from(&base64_encode(Some(html.as_bytes())));
    format!("data:text/html;charset=utf-8;base64,{encoded}")
}

fn view(role: Role, url: &str) -> Option<BrowserView> {
    let settings = BrowserSettings::default();
    let mut context = app::context(crate::fetch::Who::Person);
    browser_view_create(Some(&mut client(role)), Some(&string(url)), Some(&settings), None, context.as_mut(), Some(&mut Pane::new(false)))
}

/// Runs a script in a page of ours.
fn tell(view: &BrowserView, code: &str) {
    if let Some(frame) = view.browser().and_then(|b| b.main_frame()) {
        frame.execute_java_script(Some(&string(code)), None, 0);
    }
}

fn tell_bar(function: &str, value: Value) {
    if let Some(bar) = with(|s| s.bar.clone()) {
        tell(&bar, &format!("{function}({value})"));
    }
}

/// Draws the toolbar anew, and keeps the session.
fn paint() {
    let (window, title, state) = with(|s| {
        let tabs: Vec<Value> = s.tabs.iter().map(Tab::drawn).collect();
        let front = s.tabs.get(s.front);
        let url = front.map(|t| t.url.clone()).unwrap_or_default();
        let title = front.map(|t| t.name()).unwrap_or_default();
        let shields = !shields::is_off(&url);
        (s.window.clone(), title, json!({ "tabs": tabs, "front": s.front, "shields": shields, "site": shields::site(&url), "stats": stats::is_open(), "update": update::ready() }))
    });
    tell_bar("draw", state);
    if let Some(window) = window {
        window.set_title(Some(&string(&if title.is_empty() { "lector".into() } else { format!("{title} – lector") })));
        session::save_soon();
        player::tell();
    }
}

/// Draws the toolbar anew, if there is one.
pub fn repaint() {
    if is_open() { paint() }
}

/// Chromium makes DevTools only in Chrome's style, and on a Mac ends if asked for another. All else is ours to draw.
fn style(tools: bool) -> RuntimeStyle {
    if tools { RuntimeStyle::CHROME } else { RuntimeStyle::ALLOY }
}

wrap_browser_view_delegate! {
    struct Pane {
        tools: bool,
    }
    impl ViewDelegate {}
    impl BrowserViewDelegate {
        fn browser_runtime_style(&self) -> RuntimeStyle {
            style(self.tools)
        }
        fn delegate_for_popup_browser_view(&self, _view: Option<&mut BrowserView>, _settings: Option<&BrowserSettings>, _client: Option<&mut Client>, tools: i32) -> Option<BrowserViewDelegate> {
            Some(Pane::new(tools != 0))
        }
        fn on_popup_browser_view_created(&self, _view: Option<&mut BrowserView>, new: Option<&mut BrowserView>, tools: i32) -> i32 {
            new.map(|v| popup::show(v, tools != 0)).is_some() as i32
        }
    }
}

wrap_panel_delegate! {
    struct Content {}
    impl ViewDelegate {
        // CEF paints its own color again at each change of theme.
        fn on_theme_changed(&self, view: Option<&mut View>) {
            if let Some(view) = view { view.set_background_color(theme::background()) }
        }
    }
    impl PanelDelegate {}
}

/// Puts the toolbar over the page. Its list lies on the page, which stays as it is; around the list one sees through.
fn place() {
    let (Some(window), Some(bar), Some(content), list, full) = with(|s| (s.window.clone(), s.bar.clone(), s.content.clone(), s.list, s.fullscreen)) else { return };
    let Rect { width, height, .. } = window.bounds();
    let top = if full { 0 } else { BAR_HEIGHT + stats::height() };
    View::from(&content).set_bounds(Some(&Rect { x: 0, y: top, width, height: height - top }));
    View::from(&bar).set_bounds(Some(&Rect { x: 0, y: 0, width, height: (top + list).min(height) }));
}

/// The person has come to one of lector's windows, or left it.
fn activated(which: i32, on: bool) {
    with(|s| {
        // From one to another, the news of the first may come last.
        if on { s.active = Some(which) } else if s.active == Some(which) { s.active = None }
    });
    player::tell();
}

/// The name of data/lector.desktop, which ties a window to its icon.
fn named(properties: Option<&mut LinuxWindowProperties>) -> i32 {
    if let Some(p) = properties {
        (p.wayland_app_id, p.wm_class_class, p.wm_class_name) = (lent("lector"), lent("lector"), lent("lector"));
    }
    1
}

wrap_window_delegate! {
    struct Frame_ {
        url: Option<String>,
        size: WindowSize,
    }
    impl ViewDelegate {
        fn preferred_size(&self, _view: Option<&mut View>) -> Size {
            Size { width: self.size.width, height: self.size.height }
        }
        fn minimum_size(&self, _view: Option<&mut View>) -> Size {
            Size { width: 420, height: 240 }
        }
        fn on_layout_changed(&self, _view: Option<&mut View>, _bounds: Option<&Rect>) {
            place();
        }
    }
    impl PanelDelegate {}
    impl WindowDelegate {
        fn on_window_created(&self, window: Option<&mut Window>) {
            let Some(window) = window else { return };
            let Some(bar) = view(Role::Bar, &ours(BAR)) else { return };
            let Some(content) = panel_create(Some(&mut Content::new())) else { return };
            content.set_to_fill_layout();
            // The later one is above.
            window.add_child_view(Some(&mut View::from(&content)));
            window.add_child_view(Some(&mut View::from(&bar)));
            if let Some(icon) = image_create() {
                icon.add_png(1.0, Some(ICON));
                window.set_window_icon(Some(&mut icon.clone()));
                window.set_window_app_icon(Some(&mut icon.clone()));
            }
            commands::set_keys(window);
            player::start();
            with(|s| (s.window, s.bar, s.content, s.size) = (Some(window.clone()), Some(bar), Some(content), self.size));
            window.show();
            place();
            session::restore();
            match &self.url {
                Some(url) => open(url, true),
                None if with(|s| s.tabs.is_empty()) => open("", true),
                None => tabs::wake_front(),
            }
        }
        fn on_accelerator(&self, _window: Option<&mut Window>, id: i32) -> i32 {
            commands::key(id)
        }
        fn on_window_activation_changed(&self, _window: Option<&mut Window>, active: i32) {
            if active != 0 {
                theme::follow();
            }
            activated(0, active != 0);
        }
        fn initial_show_state(&self, _window: Option<&mut Window>) -> ShowState {
            if self.size.maximized { ShowState::MAXIMIZED } else { ShowState::NORMAL }
        }
        fn on_window_bounds_changed(&self, window: Option<&mut Window>, bounds: Option<&Rect>) {
            let (Some(window), Some(bounds)) = (window, bounds) else { return };
            let maximized = window.is_maximized() != 0;
            let own = !maximized && window.is_fullscreen() == 0 && window.is_minimized() == 0;
            with(|s| {
                s.size.maximized = maximized;
                if own { (s.size.width, s.size.height) = (bounds.width, bounds.height) }
            });
            session::save_soon();
        }
        /// The strip of tabs is the title bar, with the window's buttons in it.
        fn is_frameless(&self, _window: Option<&mut Window>) -> i32 {
            1
        }
        /// On a Mac its own three buttons are drawn over the strip, which leaves them room.
        fn with_standard_window_buttons(&self, _window: Option<&mut Window>) -> i32 {
            1
        }
        fn titlebar_height(&self, _window: Option<&mut Window>, height: Option<&mut f32>) -> i32 {
            height.map(|h| *h = STRIP_HEIGHT).is_some() as i32
        }
        // CEF's own answer to these is yes; the binding's is no.
        fn can_resize(&self, _window: Option<&mut Window>) -> i32 {
            1
        }
        fn can_maximize(&self, _window: Option<&mut Window>) -> i32 {
            1
        }
        fn can_minimize(&self, _window: Option<&mut Window>) -> i32 {
            1
        }
        fn can_close(&self, _window: Option<&mut Window>) -> i32 {
            mini::may_close() as i32
        }
        fn on_window_destroyed(&self, _window: Option<&mut Window>) {
            session::save();
            if stats::is_open() { stats::toggle() }
            player::stop();
            let old = with(std::mem::take);
            drop(old);
            // An agent may still be reading: then lector stays, without a window.
            #[cfg(target_os = "macos")]
            crate::mac::in_dock(false);
            agent::quit_if_idle();
        }
        fn window_runtime_style(&self) -> RuntimeStyle {
            RuntimeStyle::ALLOY
        }
        fn linux_window_properties(&self, _window: Option<&mut Window>, properties: Option<&mut LinuxWindowProperties>) -> i32 {
            named(properties)
        }
    }
}
