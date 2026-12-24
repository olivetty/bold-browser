//! The program behind Bold's icon and its name in a terminal.
//!
//!   bold-start [WHAT BOLD TAKES]     starts the best version there is
//!   bold-start --after PID […]         the same, once that process has ended
//!   bold-start --update RUNNING        brings a new version, and says which one waits to be started, if any
//!
//! On a Mac the icon is Bold itself, and this only looks after its versions, for the application APP:
//!
//!   bold-start --update RUNNING APP
//!   bold-start --put APP [--open]      installs the newest once Bold has ended, and opens it
//!   bold-start --watch APP             sees whether the one that has just begun works

use std::env;
use std::ffi::OsString;
use std::process::ExitCode;

use bold_keeper::update::update;
use bold_keeper::versions::{Version, Versions};

fn main() -> ExitCode {
    let args: Vec<OsString> = env::args_os().skip(1).collect();
    let versions = Versions::here();
    let first = args.first().and_then(|a| a.to_str()).unwrap_or_default();
    let second = args.get(1).and_then(|a| a.to_str()).unwrap_or_default();
    let done = if first == "--update" { bring(&versions, second, args.get(2)).map(|()| 0) } else { other(&versions, first, second, &args) };
    match done {
        Ok(code) => ExitCode::from(code.clamp(0, 255) as u8),
        Err(why) => {
            eprintln!("bold: {why}");
            ExitCode::FAILURE
        }
    }
}

fn bring(versions: &Versions, runs: &str, _app: Option<&OsString>) -> Result<(), String> {
    #[cfg(target_os = "macos")]
    if let Some(app) = _app.map(std::path::Path::new) {
        if !bold_keeper::mac::may_change(app) { return Ok(()) }
        bold_keeper::mac::keep(versions, app).map_err(|why| format!("no update: {why}"))?;
    }
    if let Some(ready) = update(versions, Version::read(runs)).map_err(|why| format!("no update: {why}"))? { println!("{ready}") }
    Ok(())
}

#[cfg(target_os = "linux")]
fn other(versions: &Versions, first: &str, second: &str, args: &[OsString]) -> Result<i32, String> {
    use bold_keeper::start::{after, start};
    if first != "--after" { return start(versions, args.to_vec()) }
    if let Ok(pid) = second.parse() { after(pid) }
    start(versions, args[args.len().min(2)..].to_vec())
}

#[cfg(target_os = "macos")]
fn other(versions: &Versions, first: &str, app: &str, args: &[OsString]) -> Result<i32, String> {
    use bold_keeper::mac::{put, watch};
    match first {
        "--put" => put(versions, app.as_ref(), args.get(2).is_some_and(|a| a == "--open")),
        "--watch" => watch(versions, app.as_ref()),
        _ => Err("bold-start --update RUNNING APP | --put APP [--open] | --watch APP".into()),
    }.map(|()| 0)
}
