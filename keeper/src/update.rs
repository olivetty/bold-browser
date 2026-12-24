//! Brings a new version, if there is one: only the files that no version here has yet, each checked, into a folder that
//! gets its name once it is whole. Cut short at any moment, it leaves nothing that would be started, and goes on from there the next time.

use std::fs::{self, File, OpenOptions};
use std::io::{self, Read, Write};
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::time::Duration;
use std::{collections::HashMap, thread};

use ureq::Agent;

use crate::manifest::{Item, Manifest, copy, is};
use crate::versions::{Mark, Version, Versions};

/// Where our releases are. The files of all versions are in one of their own, `updates`, by what is in them. Tests build with their own.
const SOURCE: &str = match option_env!("BOLD_UPDATES") { Some(url) => url, None => "https://github.com/olivetty/bold-browser/releases" };

/// The signed list of the last version, and beside it its signature. On a Mac each kind of processor has a release of its own, always the same.
fn list() -> String {
    if cfg!(target_os = "macos") { format!("{SOURCE}/download/mac-{}", std::env::consts::ARCH) } else { format!("{SOURCE}/latest/download") }
}

/// The version to start next, if it is newer than the one that `runs`.
pub fn update(versions: &Versions, runs: Option<Version>) -> Result<Option<Version>, String> {
    let folder = versions.folder();
    fs::create_dir_all(versions.own.join("state")).and_then(|()| fs::create_dir_all(&folder)).map_err(|e| format!("{}: {e}", folder.display()))?;
    let lock = File::create(versions.own.join("state/lock")).map_err(|e| e.to_string())?;
    // Another one is at it.
    if lock.try_lock().is_err() { return Ok(None) }
    let brought = bring(versions);
    // One that came before may still wait to be started.
    #[cfg(target_os = "linux")]
    let newest = versions.all().into_iter().map(|(v, _)| v).find(|v| !versions.is(*v, Mark::Bad));
    #[cfg(target_os = "macos")]
    let newest = crate::mac::best(versions, runs).map(|(v, _)| v);
    versions.prune();
    let ready = newest.filter(|n| runs.is_some_and(|r| *n > r));
    // Without a network, one that is here can be started all the same.
    if ready.is_some() { Ok(ready) } else { brought.map(|()| None) }
}

fn bring(versions: &Versions) -> Result<(), String> {
    let web = Agent::config_builder()
        .user_agent(concat!("bold/", env!("CARGO_PKG_VERSION")))
        .timeout_connect(Some(Duration::from_secs(20)))
        .timeout_recv_response(Some(Duration::from_secs(30)))
        .timeout_recv_body(Some(Duration::from_secs(3600)))
        .build()
        .new_agent();
    let text = small(&web, &format!("{}/manifest.json", list()))?;
    let signature = small(&web, &format!("{}/manifest.sig", list()))?;
    let new = Manifest::signed(&text, &String::from_utf8_lossy(&signature))?;
    let version = Version::read(&new.version).ok_or("no version")?;
    // Never back: an old release has old holes, and someone may offer it again.
    if versions.is(version, Mark::Bad) || versions.all().iter().any(|(have, _)| *have >= version) { return Ok(()) }

    let staging = versions.folder().join(format!(".{version}"));
    let old = fs::read_dir(versions.folder()).into_iter().flatten().flatten().map(|e| e.path());
    // Begun for a version that is no longer the last.
    old.filter(|p| *p != staging && p.file_name().is_some_and(|n| n.as_encoded_bytes().starts_with(b"."))).for_each(|p| { let _ = fs::remove_dir_all(p); });
    fs::create_dir_all(&staging).map_err(|e| e.to_string())?;
    room(&staging, new.files.iter().map(|f| f.size).sum())?;

    let mut have: HashMap<String, PathBuf> = HashMap::new();
    for (_, folder) in versions.all() {
        for file in Manifest::of(&folder).into_iter().flat_map(|m| m.files) { have.entry(file.sha256).or_insert_with(|| folder.join(file.path)); }
    }
    for file in &new.files {
        let to = staging.join(&file.path);
        if is(&to, file) { continue }
        let put = || -> io::Result<()> {
            if let Some(parent) = to.parent() { fs::create_dir_all(parent)? }
            match fs::remove_file(&to) { Err(e) if e.kind() != io::ErrorKind::NotFound => Err(e), _ => Ok(()) }
        };
        put().map_err(|e| format!("{}: {e}", to.display()))?;
        if have.get(&file.sha256).is_some_and(|from| take(from, &to, file)) { continue }
        download(&web, &format!("{SOURCE}/download/updates/{}.zst", file.sha256), &staging, &to, file)?;
    }
    let whole = || -> io::Result<()> {
        fs::write(staging.join("manifest.json"), &text)?;
        // On the disk before it has its name: a computer that loses power must not find half of it.
        settle(&staging, &new)?;
        fs::rename(&staging, versions.folder().join(version.to_string()))
    };
    whole().map_err(|e| format!("{version} not put in place: {e}"))
}

#[cfg(target_os = "linux")]
fn settle(folder: &Path, _what: &Manifest) -> io::Result<()> {
    use std::os::fd::AsRawFd;
    // SAFETY: the folder is open for as long as the call.
    if unsafe { libc::syncfs(File::open(folder)?.as_raw_fd()) } == 0 { Ok(()) } else { Err(io::Error::last_os_error()) }
}

#[cfg(target_os = "macos")]
fn settle(folder: &Path, what: &Manifest) -> io::Result<()> {
    use std::os::fd::AsRawFd;
    for file in &what.files {
        // SAFETY: the file is open for as long as the call.
        if unsafe { libc::fsync(File::open(folder.join(&file.path))?.as_raw_fd()) } != 0 { return Err(io::Error::last_os_error()) }
    }
    // Which on a Mac also has the disk write down what it was given.
    File::open(folder.join("manifest.json"))?.sync_all()
}

/// A file that another version has: the same one again, or a copy of it where that cannot be.
fn take(from: &Path, to: &Path, file: &Item) -> bool {
    let program = |p: &Path| fs::metadata(p).is_ok_and(|m| m.permissions().mode() & 0o111 != 0);
    if program(from) == file.run && fs::hard_link(from, to).is_ok() && is(to, file) { return true }
    let _ = fs::remove_file(to);
    let copied = fs::copy(from, to).and_then(|_| permit(to, file)).is_ok() && is(to, file);
    if !copied { let _ = fs::remove_file(to); }
    copied
}

fn permit(path: &Path, file: &Item) -> io::Result<()> {
    fs::set_permissions(path, fs::Permissions::from_mode(if file.run { 0o755 } else { 0o644 }))
}

fn small(web: &Agent, url: &str) -> Result<Vec<u8>, String> {
    web.get(url).call().and_then(|mut r| r.body_mut().with_config().limit(4 << 20).read_to_vec()).map_err(|e| format!("{url}: {e}"))
}

fn download(web: &Agent, url: &str, staging: &Path, to: &Path, file: &Item) -> Result<(), String> {
    let part = staging.join(format!(".{}", file.sha256));
    let mut last = String::new();
    for pause in [0, 2, 10] {
        thread::sleep(Duration::from_secs(pause));
        match fetch(web, url, &part, file.size + (file.size >> 6) + 4096).and_then(|()| unpack(&part, to, file)) {
            Ok(()) => return fs::remove_file(&part).map_err(|e| e.to_string()),
            Err(why) => last = format!("{}: {why}", file.path),
        }
    }
    Err(last)
}

/// Goes on from where the last time stopped, if the server can.
fn fetch(web: &Agent, url: &str, part: &Path, most: u64) -> Result<(), String> {
    let had = fs::metadata(part).map_or(0, |m| m.len());
    let mut ask = web.get(url);
    if had > 0 { ask = ask.header("Range", format!("bytes={had}-")) }
    let mut answer = match ask.call() {
        Ok(answer) => answer,
        // All of it is there already.
        Err(ureq::Error::StatusCode(416)) => return Ok(()),
        Err(e) => return Err(e.to_string()),
    };
    let on = answer.status() == 206;
    let mut out = OpenOptions::new().create(true).write(true).append(on).truncate(!on).open(part).map_err(|e| e.to_string())?;
    let left = most.saturating_sub(if on { had } else { 0 });
    let got = io::copy(&mut answer.body_mut().with_config().limit(u64::MAX).reader().take(left + 1), &mut out).map_err(|e| e.to_string())?;
    if got > left { let _ = fs::remove_file(part); return Err("larger than it should be".into()) }
    out.flush().map_err(|e| e.to_string())
}

fn unpack(part: &Path, to: &Path, file: &Item) -> Result<(), String> {
    let made = || -> io::Result<(u64, String)> {
        let from = zstd::Decoder::new(File::open(part)?)?;
        // Whatever it unpacks to, no more than was signed for.
        copy(from.take(file.size + 1), File::create(to)?)
    };
    match made() {
        Ok((size, sum)) if size == file.size && sum == file.sha256 => permit(to, file).map_err(|e| e.to_string()),
        // From the start, the next time.
        wrong => {
            let _ = (fs::remove_file(part), fs::remove_file(to));
            Err(wrong.err().map_or("not the file that was signed".into(), |e| e.to_string()))
        }
    }
}

fn room(folder: &Path, needs: u64) -> Result<(), String> {
    let path = std::ffi::CString::new(folder.as_os_str().as_encoded_bytes()).map_err(|e| e.to_string())?;
    // SAFETY: zeroes are a value of it, and it lives through the call.
    let free = unsafe {
        let mut disk: libc::statvfs = std::mem::zeroed();
        if libc::statvfs(path.as_ptr(), &mut disk) != 0 { return Ok(()) }
        disk.f_bavail as u64 * disk.f_frsize as u64
    };
    // As if nothing could be shared, and something for everybody else.
    if free < needs + (500 << 20) { return Err(format!("too little room on the disk: {} MB", free >> 20)) }
    Ok(())
}
