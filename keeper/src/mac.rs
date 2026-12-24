//! On a Mac Bold is one application among the others, which the Dock, the keychain and the default browser know by its
//! place. So versions are kept apart, as elsewhere, and the application is a copy of one of them, exchanged whole
//! while no Bold runs. One that was never seen to work is watched, and if it ends by itself the one before it comes back.

use std::ffi::{CString, OsStr};
use std::fs::{self, File};
use std::io;
use std::os::unix::ffi::OsStrExt;
use std::os::unix::fs::MetadataExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};
use std::{env, thread};

use crate::manifest::Manifest;
use crate::versions::{APP, Mark, PROGRAM, Version, Versions};

/// For the Bold that was closed to end, with all of Chromium's processes.
const ENDS: Duration = Duration::from_secs(60);
/// For a version to say its name: the system reads all of a new program first.
const ANSWERS: Duration = Duration::from_secs(30);
/// An older version that runs for this long in place of a newer one shows that the newer one was the trouble.
const LIVES: Duration = Duration::from_secs(8);

fn until(most: Duration, mut is: impl FnMut() -> bool) -> bool {
    let began = Instant::now();
    while !is() {
        if began.elapsed() > most { return false }
        thread::sleep(Duration::from_millis(50));
    }
    true
}

/// The version that an application says it is.
fn version(app: &Path) -> Option<Version> {
    let about = fs::read_to_string(app.join("Contents/Info.plist")).ok()?;
    let (_, after) = about.split_once("<key>BoldVersion</key>")?;
    Version::read(after.split_once("<string>")?.1.split_once("</string>")?.0)
}

fn c(path: &Path) -> CString {
    // A path that the system gave holds no zero.
    CString::new(path.as_os_str().as_bytes()).unwrap_or_default()
}

/// Whether this person may exchange it: who is no administrator may not change Applications.
pub fn may_change(app: &Path) -> bool {
    // SAFETY: the path lives through the call.
    app.parent().is_some_and(|folder| unsafe { libc::access(c(folder).as_ptr(), libc::W_OK) } == 0)
}

/// Whether anybody's Bold runs from there. Chromium starts more of its processes from the application for as long as it
/// runs, and they must be of one version. An agent's pipe is a single process, and may stay.
fn runs(app: &Path) -> bool {
    // As the system says where a program is: not through a link.
    let inside = fs::canonicalize(app).unwrap_or_else(|_| app.to_path_buf()).join("Contents/Frameworks");
    let mut pids = vec![0i32; 1 << 15];
    // SAFETY: it writes no more than the room it is told of.
    let count = unsafe { libc::proc_listallpids(pids.as_mut_ptr().cast(), (pids.len() * size_of::<i32>()) as i32) };
    pids.truncate(count.max(0) as usize);
    let mut path = vec![0u8; libc::PROC_PIDPATHINFO_MAXSIZE as usize];
    pids.into_iter().any(|pid| {
        // SAFETY: as above.
        let long = unsafe { libc::proc_pidpath(pid, path.as_mut_ptr().cast(), path.len() as u32) };
        long > 0 && Path::new(OsStr::from_bytes(&path[..long as usize])).starts_with(&inside)
    })
}

/// A copy that takes no room, on the same disk.
fn copy(from: &Path, to: &Path) -> Result<(), String> {
    let done = Command::new("/bin/cp").arg("-Rc").args([from, to]).stdout(Stdio::null()).status().map_err(|e| e.to_string())?;
    if done.success() { Ok(()) } else { Err(format!("{} could not be copied", from.display())) }
}

/// Keeps the version that is installed, once it is known to work: a newer one takes from it the files that are the
/// same, and it can come back.
pub fn keep(versions: &Versions, app: &Path) -> Result<(), String> {
    let Some(here) = version(app) else { return Ok(()) };
    if !versions.is(here, Mark::Good) || versions.all().iter().any(|(v, _)| *v == here) { return Ok(()) }
    let staging = versions.folder().join(format!(".{here}"));
    let kept = || -> io::Result<()> {
        let _ = fs::remove_dir_all(&staging);
        fs::create_dir_all(&staging)?;
        copy(app, &staging.join(APP)).map_err(io::Error::other)?;
        Manifest::write(&staging, &here.to_string())?;
        fs::rename(&staging, versions.folder().join(here.to_string()))
    };
    kept().map_err(|e| format!("{here} not kept: {e}"))
}

/// Whether a version can be started here at all: its program is whole, and for this system and processor.
fn answers(folder: &Path, version: Version) -> bool {
    let mut ask = Command::new(folder.join(PROGRAM));
    let Ok(mut asked) = ask.arg("--version").stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::null()).spawn() else { return false };
    if !until(ANSWERS, || !matches!(asked.try_wait(), Ok(None))) { let _ = asked.kill(); }
    asked.wait_with_output().is_ok_and(|o| o.status.success() && String::from_utf8_lossy(&o.stdout).trim() == format!("bold {version}"))
}

/// The newest version that may work, if it is newer than this one.
pub fn best(versions: &Versions, than: Option<Version>) -> Option<(Version, PathBuf)> {
    versions.all().into_iter().filter(|(v, _)| than.is_none_or(|t| *v > t) && !versions.hopeless(*v)).find(|(v, folder)| {
        let fine = versions.is(*v, Mark::Good) || answers(folder, *v);
        if !fine { let _ = versions.set(*v, Mark::Bad, ""); }
        fine
    })
}

fn rename(from: &Path, to: &Path, how: u32) -> io::Result<()> {
    // SAFETY: both paths live through the call.
    if unsafe { libc::renamex_np(c(from).as_ptr(), c(to).as_ptr(), how) } == 0 { Ok(()) } else { Err(io::Error::last_os_error()) }
}

/// Puts a version in the place of the application, once no Bold runs. Whoever looks sees the one or the other, whole.
fn exchange(versions: &Versions, app: &Path, version: Version, folder: &Path) -> Result<(), String> {
    let place = app.parent().ok_or("no folder to install in")?;
    // Bold holds it for as long as it runs, and one that is started now waits for it.
    let lock = File::create(versions.own.with_file_name("lock")).map_err(|e| format!("lock: {e}"))?;
    if !until(ENDS, || lock.try_lock().is_ok() && !runs(app)) { return Err("Bold still runs".into()) }
    // SAFETY: it only answers.
    let me = unsafe { libc::geteuid() };
    // Cut short the last time. Another person's may be at work.
    for left in fs::read_dir(place).into_iter().flatten().flatten() {
        if left.file_name().as_bytes().starts_with(b".bold-") && left.metadata().is_ok_and(|m| m.uid() == me) { let _ = fs::remove_dir_all(left.path()); }
    }
    let new = place.join(format!(".bold-{version}-{me}"));
    copy(&folder.join(APP), &new)?;
    let there = app.exists();
    let put = || rename(&new, app, if there { libc::RENAME_SWAP } else { libc::RENAME_EXCL }).map_err(|e| format!("{}: {e}", app.display()));
    let done = put().and_then(|()| {
        // Another person's Bold began in this very moment: it gets its files back.
        if there && runs(&new) { put().and(Err("Bold still runs".into())) } else { Ok(()) }
    });
    let _ = fs::remove_dir_all(&new);
    done
}

fn open(app: &Path) {
    // Through the desktop, as from the Dock. Tests have an opener of their own.
    let opener = env::var_os("BOLD_OPEN").unwrap_or_else(|| "/usr/bin/open".into());
    if let Err(e) = Command::new(opener).arg(app).stdin(Stdio::null()).stdout(Stdio::null()).status() { eprintln!("bold: not started: {e}") }
}

/// Installs the newest version, if one is newer than what is there, and starts Bold `again` whatever came of it.
pub fn put(versions: &Versions, app: &Path, again: bool) -> Result<(), String> {
    let done = best(versions, version(app)).map_or(Ok(()), |(v, folder)| exchange(versions, app, v, &folder));
    if again { open(app) }
    done
}

/// Sees whether the Bold that has just begun works. It is told `go`, or `leave` when an older one takes its place; and
/// it says `good` or `closed`. When it says nothing, and is gone, it failed.
pub fn watch(versions: &Versions, app: &Path) -> Result<(), String> {
    let Some(here) = version(app).filter(|v| !versions.is(*v, Mark::Good)) else {
        println!("go");
        return Ok(());
    };
    let older = versions.all().into_iter().find(|(v, _)| *v < here && versions.is(*v, Mark::Good));
    let give_up = older.is_some() && versions.hopeless(here);
    if !give_up { versions.set(here, Mark::Tried, &".".repeat(versions.tries(here) as usize + 1))? }
    println!("{}", if give_up { "leave" } else { "go" });
    let mut said = String::new();
    let _ = io::stdin().read_line(&mut said);
    match said.trim() {
        "good" => versions.set(here, Mark::Good, "")?,
        // Before anything could be known.
        "closed" if !give_up => {}
        _ => return match older {
            Some((v, folder)) => back(versions, app, here, v, &folder),
            None => Ok(()),
        },
    }
    let _ = fs::remove_file(versions.mark(here, Mark::Tried));
    Ok(())
}

fn back(versions: &Versions, app: &Path, failed: Version, older: Version, folder: &Path) -> Result<(), String> {
    eprintln!("bold: {failed} did not start: {older} comes back");
    exchange(versions, app, older, folder)?;
    open(app);
    thread::sleep(LIVES);
    // If that one fails too, it is not the versions: no room, no memory. The new one is tried again.
    if runs(app) { versions.set(failed, Mark::Bad, "")? }
    let _ = fs::remove_file(versions.mark(failed, Mark::Tried));
    Ok(())
}
