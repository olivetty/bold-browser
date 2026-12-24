//! On a Mac: whether this is the installed Bold, whose versions are looked after, and what is said to the one that does
//! (`keeper/src/mac.rs`) while it begins and when it ends.

use std::cell::Cell;
use std::io::{BufRead, BufReader, Write};
use std::os::unix::fs::MetadataExt;
use std::os::unix::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{ChildStdin, Command, Stdio};
use std::sync::Mutex;
use std::time::{Duration, Instant};
use std::{env, fs};

use objc2_foundation::{NSBundle, NSString, ns_string};

use crate::paths;

/// Who watches whether this version works, until that is known.
static WATCH: Mutex<Option<ChildStdin>> = Mutex::new(None);

thread_local! {
    static AGAIN: Cell<Option<Instant>> = const { Cell::new(None) };
}

/// The version, as `tools/mac.sh` wrote it in the application: one built on this computer has a number more.
pub fn version() -> Option<String> {
    let said = NSBundle::mainBundle().objectForInfoDictionaryKey(ns_string!("BoldVersion"))?;
    said.downcast::<NSString>().ok().map(|v| v.to_string())
}

/// The application, if it is installed. One that is started from where it was built, or from a disk image, is not ours to change.
fn app() -> Option<PathBuf> {
    let program = env::current_exe().ok()?;
    let app = program.ancestors().nth(3).filter(|a| a.extension().is_some_and(|e| e == "app"))?;
    let own = PathBuf::from(env::var_os("HOME").unwrap_or_default()).join("Applications");
    let installed = env::var_os("BOLD_HOME").is_none() && app.parent().is_some_and(|f| f == Path::new("/Applications") || f == own);
    (installed || env::var_os("BOLD_APP").is_some()).then(|| app.to_path_buf())
}

/// What looks after the versions, told what to do and with which application.
pub fn keeper(what: &[&str]) -> Option<Command> {
    let app = app()?;
    let mut keeper = Command::new(app.join("Contents/MacOS/bold-start"));
    keeper.args(what).arg(app).env("BOLD_APP", paths::versions()).stdin(Stdio::null()).process_group(0);
    Some(keeper)
}

/// Which file this program is: another one, once a new version was put in its place.
pub fn program() -> Option<u64> {
    env::current_exe().and_then(fs::metadata).ok().map(|m| m.ino())
}

/// Has it watched whether this version works. False when it did not three times, and an older one is about to take its place.
pub fn watched() -> bool {
    let Some(mut keeper) = keeper(&["--watch"]) else { return true };
    let Ok(mut child) = keeper.stdin(Stdio::piped()).stdout(Stdio::piped()).spawn() else { return true };
    let mut said = String::new();
    if let Some(out) = child.stdout.take() { let _ = BufReader::new(out).read_line(&mut said); }
    *WATCH.lock().unwrap_or_else(|e| e.into_inner()) = child.stdin.take();
    said.trim() != "leave"
}

/// Says how it went, once. What is not said, because Bold is gone, is a failure.
pub fn say(word: &str) {
    if let Some(mut to) = WATCH.lock().unwrap_or_else(|e| e.into_inner()).take() { let _ = writeln!(to, "{word}"); }
}

/// To be started anew, once it has ended. A page may still keep the window open, and then it was not meant for later.
pub fn again() {
    AGAIN.set(Some(Instant::now()));
}

/// Bold ends: if a new version waits, it takes its place, seen by nobody.
pub fn end() {
    say("closed");
    let again = AGAIN.get().is_some_and(|since| since.elapsed() < Duration::from_secs(60));
    let Some(mut keeper) = keeper(&["--put"]) else { return };
    if again { keeper.arg("--open"); }
    if let Err(e) = keeper.stdout(Stdio::null()).spawn() { eprintln!("bold: no new version put in place: {e}") }
}
