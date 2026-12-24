//! Where Bold keeps things. `BOLD_HOME` puts them all in one folder, for tests.

use std::fs::OpenOptions;
use std::io::Write;
use std::os::unix::fs::OpenOptionsExt;
use std::path::PathBuf;
use std::{env, fs};

/// A kind of folder: the variable that may say where it is, and where it is otherwise, in the person's own folder.
type Kind = (&'static str, &'static str);

const MAC: bool = cfg!(target_os = "macos");
const DATA: Kind = ("XDG_DATA_HOME", if MAC { "Library/Application Support" } else { ".local/share" });
const STATE: Kind = ("XDG_STATE_HOME", if MAC { "Library/Application Support" } else { ".local/state" });
const CACHE: Kind = ("XDG_CACHE_HOME", if MAC { "Library/Caches" } else { ".cache" });

fn base((variable, fallback): Kind) -> PathBuf {
    match env::var_os(variable).filter(|v| !v.is_empty()) {
        Some(folder) => folder.into(),
        None => PathBuf::from(env::var_os("HOME").unwrap_or_default()).join(fallback),
    }
}

/// The folders of a program of this name: its data first, with the lock in it. On a Mac two of them are one.
pub fn places(name: &str) -> [PathBuf; 3] {
    [DATA, STATE, CACHE].map(|kind| base(kind).join(name))
}

fn folder(kind: Kind) -> PathBuf {
    let folder = match env::var_os("BOLD_HOME") {
        Some(home) => home.into(),
        None => base(kind).join("bold"),
    };
    let _ = fs::create_dir_all(&folder);
    // Chromium refuses a profile that is reached through a link, as all of `/tmp` is on a Mac.
    fs::canonicalize(&folder).unwrap_or(folder)
}

/// Cookies, storage and cache, for the person and, apart, for the agent.
pub fn profile() -> PathBuf {
    folder(DATA).join("profile")
}

pub fn session() -> PathBuf {
    folder(STATE).join("session.json")
}

/// The versions of Bold, and what is known of each. On Linux `bold-start` knows where.
#[cfg(target_os = "macos")]
pub fn versions() -> PathBuf {
    env::var_os("BOLD_APP").map(PathBuf::from).unwrap_or_else(|| folder(DATA).join("app"))
}

/// The pages the person was at.
pub fn history() -> PathBuf {
    folder(DATA).join("history")
}

/// The icons of their sites.
pub fn icons() -> PathBuf {
    folder(DATA).join("icons")
}

pub fn shields() -> PathBuf {
    folder(CACHE).join("lists.dat")
}

/// Where the running Bold listens. The folder is the user's own: nobody else can connect.
pub fn socket() -> PathBuf {
    match env::var_os("XDG_RUNTIME_DIR").filter(|_| env::var_os("BOLD_HOME").is_none()) {
        Some(folder) => PathBuf::from(folder).join("bold.sock"),
        None => folder(STATE).join("bold.sock"),
    }
}

/// Held by the one Bold that runs.
pub fn lock() -> PathBuf {
    folder(DATA).join("lock")
}

/// The same as `write`, for what only its owner should read.
pub fn write_own(path: &PathBuf, bytes: &[u8]) {
    let new = path.with_extension("own");
    let made = || {
        if let Some(folder) = path.parent() { fs::create_dir_all(folder)? }
        OpenOptions::new().create(true).write(true).truncate(true).mode(0o600).open(&new)?.write_all(bytes)?;
        fs::rename(&new, path)
    };
    if let Err(e) = made() { eprintln!("bold: {} not written: {e}", path.display()) }
}

/// Writes a file whole or not at all.
pub fn write(path: &PathBuf, bytes: &[u8]) {
    let new = path.with_extension("new");
    if let Err(e) = fs::write(&new, bytes).and_then(|()| fs::rename(&new, path)) {
        eprintln!("bold: {} not written: {e}", path.display());
    }
}
