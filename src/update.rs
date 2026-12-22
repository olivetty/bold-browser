//! lector's side of its updates. What brings and starts versions is `keeper/`: here it is told that this one works, asked
//! now and then for a newer one, and asked to start that one in the place of this.

use std::cell::{Cell, RefCell};
use std::os::unix::process::CommandExt;
use std::process::{Command, Stdio};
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

thread_local! {
    static READY: RefCell<Option<String>> = const { RefCell::new(None) };
    static BEGUN: Cell<bool> = const { Cell::new(false) };
}

/// The version, as its folder is named: one built on this computer has a number more.
pub fn version() -> String {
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
    if let Some(good) = env::var_os("LECTOR_GOOD") {
        on_ui_after(WORKS, move || {
            if let Err(e) = fs::write(&good, "") { eprintln!("lector: {}: {e}", good.display()) }
        });
    }
    // Started by hand, from where it was built: it is not ours to change.
    if env::var_os("LECTOR_START").is_none() { return }
    // The one of this version, so that how updates come can itself be updated.
    let Ok(keeper) = env::current_exe().map(|p| p.with_file_name("lector-start")) else { return };
    thread::spawn(move || {
        thread::sleep(env::var("LECTOR_UPDATE_AFTER").ok().and_then(|s| s.parse().ok()).map_or(FIRST, Duration::from_secs));
        loop {
            // Behind everything else on the computer.
            let said = Command::new("nice").arg(&keeper).args(["--update", &version()]).stdin(Stdio::null()).stderr(Stdio::inherit()).output();
            let done = said.as_ref().is_ok_and(|o| o.status.success());
            let new = said.ok().map(|o| String::from_utf8_lossy(&o.stdout).trim().to_string()).filter(|v| !v.is_empty());
            if done {
                on_ui(move || {
                    READY.set(new);
                    window::repaint();
                });
            }
            thread::sleep(if done { EVERY } else { FAILED });
        }
    });
}

/// Ends this lector, and starts the newest: its tabs come back, and the agents' pipes find it by themselves.
pub fn restart() {
    let Some(start) = env::var_os("LECTOR_START") else { return };
    let after = std::process::id().to_string();
    match Command::new(start).args(["--after", &after]).stdin(Stdio::null()).process_group(0).spawn() {
        Ok(_) => {
            window::quit();
            mcp::hang_up();
        }
        Err(e) => eprintln!("lector: not started anew: {e}"),
    }
}
