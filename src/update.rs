//! Bold's side of its updates. What brings and starts versions is `keeper/`: here it is told that this one works, asked
//! now and then for a newer one, and asked to start that one in the place of this.

#[cfg(target_os = "macos")]
pub mod mac;

use std::cell::{Cell, RefCell};
#[cfg(target_os = "linux")]
use std::os::unix::process::CommandExt;
use std::process::{Command, Stdio};
use std::sync::OnceLock;
use std::sync::mpsc::{self, Sender};
use std::time::Duration;
use std::{env, fs, thread};

use crate::glue::{on_ui, on_ui_after};
use crate::{mcp, window};

/// This long after its toolbar was drawn, a version works.
const WORKS: i64 = 5000;
const FIRST: Duration = Duration::from_secs(60);
const EVERY: Duration = Duration::from_secs(6 * 3600);
/// No network, most often.
const FAILED: Duration = Duration::from_secs(600);

/// Tells the one that looks for new versions to do it now.
static LOOK: OnceLock<Sender<()>> = OnceLock::new();

thread_local! {
    static READY: RefCell<Option<String>> = const { RefCell::new(None) };
    static BEGUN: Cell<bool> = const { Cell::new(false) };
}

/// The version, as its folder is named: one built on this computer has a number more.
pub fn version() -> String {
    #[cfg(target_os = "macos")]
    if let Some(version) = mac::version() { return version }
    let folder = env::current_exe().ok().and_then(|p| p.parent().map(|f| f.to_path_buf()));
    let kept = folder.filter(|f| f.parent().is_some_and(|p| p.ends_with("versions")));
    kept.and_then(|f| f.file_name()?.to_str().map(str::to_string)).unwrap_or_else(|| env!("CARGO_PKG_VERSION").into())
}

/// The version that waits to be started.
pub fn ready() -> Option<String> {
    READY.with_borrow(Clone::clone)
}

/// The toolbar is drawn.
pub fn begin() {
    if BEGUN.replace(true) { return }
    if let Some(good) = env::var_os("BOLD_GOOD") {
        on_ui_after(WORKS, move || {
            if let Err(e) = fs::write(&good, "") { eprintln!("bold: {}: {e}", good.display()) }
        });
    }
    #[cfg(target_os = "macos")]
    on_ui_after(WORKS, || mac::say("good"));
    if asked().is_none() { return }
    let (look, looks) = mpsc::channel();
    let _ = LOOK.set(look);
    thread::spawn(move || {
        let mut wait = env::var("BOLD_UPDATE_AFTER").ok().and_then(|s| s.parse().ok()).map_or(FIRST, Duration::from_secs);
        loop {
            let _ = looks.recv_timeout(wait);
            let Some(mut ask) = asked() else { return };
            let said = ask.stdin(Stdio::null()).stderr(Stdio::inherit()).output();
            let done = said.as_ref().is_ok_and(|o| o.status.success());
            let new = said.ok().map(|o| String::from_utf8_lossy(&o.stdout).trim().to_string()).filter(|v| !v.is_empty());
            if done {
                on_ui(move || {
                    READY.set(new);
                    window::repaint();
                });
            }
            wait = if done { EVERY } else { FAILED };
        }
    });
}

/// What brings a new version, behind everything else on the computer: the one of this version, so that how updates
/// come can itself be updated. None when Bold was started by hand, from where it was built: it is not ours to change.
#[cfg(target_os = "linux")]
fn asked() -> Option<Command> {
    env::var_os("BOLD_START")?;
    let mut ask = Command::new("nice");
    ask.arg(env::current_exe().ok()?.with_file_name("bold-start")).args(["--update", &version()]);
    Some(ask)
}

#[cfg(target_os = "macos")]
fn asked() -> Option<Command> {
    let keeper = mac::keeper(&["--update", &version()])?;
    let mut ask = Command::new("nice");
    ask.arg(keeper.get_program()).args(keeper.get_args()).envs(keeper.get_envs().filter_map(|(k, v)| Some((k, v?))));
    Some(ask)
}

/// Looks for a new version now, as when one was just built here.
pub fn look() {
    if let Some(look) = LOOK.get() { let _ = look.send(()); }
}

/// Ends this Bold, and starts the newest: its tabs come back, and the agents' pipes find it by themselves.
#[cfg(target_os = "macos")]
pub fn restart() {
    mac::again();
    window::quit();
    mcp::hang_up();
}

#[cfg(target_os = "linux")]
pub fn restart() {
    let Some(start) = env::var_os("BOLD_START") else { return };
    let after = std::process::id().to_string();
    match Command::new(start).args(["--after", &after]).stdin(Stdio::null()).process_group(0).spawn() {
        Ok(_) => {
            window::quit();
            mcp::hang_up();
        }
        Err(e) => eprintln!("bold: not started anew: {e}"),
    }
}
