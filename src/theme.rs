//! Light or dark, as the desktop is: for our own pages, and for the sites that ask. CEF does not follow the desktop by
//! itself, so lector asks it (on Linux, its portal) when the window opens and each time the person comes back to it.

use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::thread;

use cef::*;

use crate::app;
use crate::fetch::Who;
use crate::glue::on_ui;

static DARK: AtomicBool = AtomicBool::new(false);

/// Before the window shows, so that it does not start light and turn dark.
pub fn start() {
    apply(desktop_is_dark());
}

pub fn follow() {
    thread::spawn(|| {
        let dark = desktop_is_dark();
        if dark != DARK.load(Ordering::Relaxed) {
            on_ui(move || apply(dark));
        }
    });
}

fn apply(dark: bool) {
    DARK.store(dark, Ordering::Relaxed);
    if let Some(context) = app::context(Who::Person) {
        context.set_chrome_color_scheme(if dark { ColorVariant::DARK } else { ColorVariant::LIGHT }, 0);
    }
}

/// What is behind a tab with no page: the toolbar's color.
pub fn background() -> u32 {
    if DARK.load(Ordering::Relaxed) { 0xFF2A2D34 } else { 0xFFFFFFFF }
}

#[cfg(target_os = "macos")]
fn desktop_is_dark() -> bool {
    // There is no such setting while it is light.
    let asked = Command::new("defaults").args(["read", "-g", "AppleInterfaceStyle"]).stderr(Stdio::null()).output();
    asked.is_ok_and(|answer| answer.stdout.starts_with(b"Dark"))
}

#[cfg(not(target_os = "macos"))]
fn desktop_is_dark() -> bool {
    let asked = Command::new("gdbus")
        .args(["call", "--session", "--timeout", "1", "--dest", "org.freedesktop.portal.Desktop", "--object-path", "/org/freedesktop/portal/desktop"])
        .args(["--method", "org.freedesktop.portal.Settings.Read", "org.freedesktop.appearance", "color-scheme"])
        .stderr(Stdio::null())
        .output();
    // `(<<uint32 1>>,)`: 0 is no preference, 1 dark, 2 light.
    asked.is_ok_and(|answer| String::from_utf8_lossy(&answer.stdout).contains("uint32 1"))
}
