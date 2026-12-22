//! Starts lector: the newest version that is not known to fail. One that was never seen to work is watched, and if it
//! ends by itself before its window was there, the one before it is started in its place, at once.

use std::ffi::OsString;
use std::os::unix::process::{CommandExt, ExitStatusExt};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, ExitStatus};
use std::time::{Duration, Instant};
use std::{env, fs, thread};

use crate::versions::{Mark, Version, Versions};

/// An older version that runs for this long in place of a newer one shows that the newer one was the trouble.
const LIVES: Duration = Duration::from_secs(8);
/// Neither seen to work nor to fail, this many times: it hangs.
const TRIES: u64 = 3;

/// What needs no window: an agent's pipe, a page to read. They get a version that works, and prove nothing.
const PLAIN: [&str; 7] = ["--mcp", "--read", "--close", "--version", "--help", "-h", "--background"];

pub fn start(versions: &Versions, args: Vec<OsString>) -> Result<i32, String> {
    let all = versions.all();
    let hopeless = |v: Version| versions.is(v, Mark::Bad) || (!versions.is(v, Mark::Good) && tries(versions, v) >= TRIES);
    let mut order: Vec<&(Version, PathBuf)> = all.iter().filter(|(v, _)| !hopeless(*v)).collect();
    // Better one that failed once than none.
    if order.is_empty() { order = all.iter().collect() }
    let plain = args.iter().any(|a| a.to_str().is_some_and(|a| PLAIN.contains(&a) || a.starts_with("--type=")));
    if plain {
        let (_, folder) = order.iter().find(|(v, _)| versions.is(*v, Mark::Good)).or(order.first()).ok_or("no version of lector is installed")?;
        return Err(format!("{}: {}", folder.display(), command(folder, &args).exec()));
    }
    let mut failed: Vec<Version> = Vec::new();
    let mut last = Err("no version of lector is installed".to_string());
    for (version, folder) in order {
        let known = versions.is(*version, Mark::Good);
        if known && failed.is_empty() {
            return Err(format!("{}: {}", folder.display(), command(folder, &args).exec()));
        }
        let mut lector = command(folder, &args);
        if !known {
            let _ = fs::create_dir_all(versions.own.join("state"));
            let _ = fs::write(versions.mark(*version, Mark::Tried), vec![b'.'; tries(versions, *version) as usize + 1]);
            lector.env("LECTOR_GOOD", versions.mark(*version, Mark::Good));
        }
        let mut child = match lector.spawn() {
            Ok(child) => child,
            Err(e) => {
                last = Err(format!("{}: {e}", folder.display()));
                failed.push(*version);
                continue;
            }
        };
        let ended = watch(&mut child, versions, *version, known);
        // It works, or it was closed: whatever failed before it is to blame for that itself.
        if ended.is_none_or(|e| !is_failure(e)) {
            for bad in &failed { let _ = fs::write(versions.mark(*bad, Mark::Bad), ""); }
            // Closed or handed on before anything could be known.
            if ended.is_some_and(|e| e.success()) || versions.is(*version, Mark::Good) { let _ = fs::remove_file(versions.mark(*version, Mark::Tried)); }
            let ended = match ended { Some(ended) => ended, None => child.wait().map_err(|e| e.to_string())? };
            return Ok(code(ended));
        }
        eprintln!("lector {version} did not start");
        last = ended.map(code).ok_or_else(String::new);
        failed.push(*version);
    }
    // All failed, so it is not the versions: no screen, no memory. None is marked.
    for version in failed { let _ = fs::remove_file(versions.mark(version, Mark::Tried)); }
    last
}

fn tries(versions: &Versions, version: Version) -> u64 {
    fs::metadata(versions.mark(version, Mark::Tried)).map_or(0, |m| m.len())
}

fn command(folder: &Path, args: &[OsString]) -> Command {
    let mut lector = Command::new(folder.join("lector"));
    lector.args(args).env_remove("LECTOR_GOOD");
    if let Ok(start) = env::current_exe() { lector.env("LECTOR_START", start); }
    lector
}

/// Waits until it is known whether it works: `None` if it does and goes on.
fn watch(child: &mut Child, versions: &Versions, version: Version, known: bool) -> Option<ExitStatus> {
    let began = Instant::now();
    loop {
        if let Ok(Some(ended)) = child.try_wait() { return Some(ended) }
        if if known { began.elapsed() > LIVES } else { versions.is(version, Mark::Good) } { return None }
        thread::sleep(Duration::from_millis(100));
    }
}

fn is_failure(ended: ExitStatus) -> bool {
    // Told to end, by the person or by the desktop at logout, is no failure of its own.
    match ended.signal() {
        Some(signal) => ![libc::SIGTERM, libc::SIGINT, libc::SIGHUP, libc::SIGKILL].contains(&signal),
        None => !ended.success(),
    }
}

fn code(ended: ExitStatus) -> i32 {
    ended.code().unwrap_or_else(|| 128 + ended.signal().unwrap_or(0))
}

/// Waits for the lector that asks to be started anew to end.
pub fn after(pid: u32) {
    let began = Instant::now();
    // One that has ended stays in /proc until its parent asks how, but its program is gone.
    while fs::read_link(format!("/proc/{pid}/exe")).is_ok() && began.elapsed() < Duration::from_secs(60) { thread::sleep(Duration::from_millis(50)) }
}
