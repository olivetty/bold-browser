//! Where lector keeps things. `LECTOR_HOME` puts them all in one folder, for tests.

use std::fs::OpenOptions;
use std::io::Write;
use std::os::unix::fs::OpenOptionsExt;
use std::path::PathBuf;
use std::{env, fs};

fn base(variable: &str, fallback: &str) -> PathBuf {
    match env::var_os(variable).filter(|v| !v.is_empty()) {
        Some(folder) => folder.into(),
        None => PathBuf::from(env::var_os("HOME").unwrap_or_default()).join(fallback),
    }
}

fn folder(variable: &str, fallback: &str) -> PathBuf {
    let folder = match env::var_os("LECTOR_HOME") {
        Some(home) => home.into(),
        None => base(variable, fallback).join("lector"),
    };
    let _ = fs::create_dir_all(&folder);
    folder
}

/// Cookies, storage and cache, for the person and, apart, for the agent.
pub fn profile() -> PathBuf {
    folder("XDG_DATA_HOME", ".local/share").join("profile")
}

pub fn session() -> PathBuf {
    folder("XDG_STATE_HOME", ".local/state").join("session.json")
}

/// The pages the person was at.
pub fn history() -> PathBuf {
    folder("XDG_DATA_HOME", ".local/share").join("history")
}

/// The icons of their sites.
pub fn icons() -> PathBuf {
    folder("XDG_DATA_HOME", ".local/share").join("icons")
}

pub fn shields() -> PathBuf {
    folder("XDG_CACHE_HOME", ".cache").join("lists.dat")
}

/// Where the running lector listens. The folder is the user's own: nobody else can connect.
pub fn socket() -> PathBuf {
    match env::var_os("XDG_RUNTIME_DIR").filter(|_| env::var_os("LECTOR_HOME").is_none()) {
        Some(folder) => PathBuf::from(folder).join("lector.sock"),
        None => folder("XDG_STATE_HOME", ".local/state").join("lector.sock"),
    }
}

/// Held by the one lector that runs.
pub fn lock() -> PathBuf {
    folder("XDG_DATA_HOME", ".local/share").join("lock")
}

/// The same as `write`, for what only its owner should read.
pub fn write_own(path: &PathBuf, bytes: &[u8]) {
    let new = path.with_extension("own");
    let made = || {
        if let Some(folder) = path.parent() { fs::create_dir_all(folder)? }
        OpenOptions::new().create(true).write(true).truncate(true).mode(0o600).open(&new)?.write_all(bytes)?;
        fs::rename(&new, path)
    };
    if let Err(e) = made() { eprintln!("lector: {} not written: {e}", path.display()) }
}

/// Writes a file whole or not at all.
pub fn write(path: &PathBuf, bytes: &[u8]) {
    let new = path.with_extension("new");
    if let Err(e) = fs::write(&new, bytes).and_then(|()| fs::rename(&new, path)) {
        eprintln!("lector: {} not written: {e}", path.display());
    }
}
