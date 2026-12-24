//! The program behind Bold's icon and its name in a terminal.
//!
//!   bold-start [WHAT BOLD TAKES]     starts the best version there is
//!   bold-start --after PID […]         the same, once that process has ended
//!   bold-start --update RUNNING        brings a new version, and says which one waits to be started, if any

use std::env;
use std::ffi::OsString;
use std::process::ExitCode;

use bold_keeper::start::{after, start};
use bold_keeper::update::update;
use bold_keeper::versions::{Version, Versions};

fn main() -> ExitCode {
    let mut args: Vec<OsString> = env::args_os().skip(1).collect();
    let versions = Versions::here();
    let first = args.first().and_then(|a| a.to_str()).unwrap_or_default().to_string();
    let second = args.get(1).and_then(|a| a.to_str()).unwrap_or_default().to_string();
    if first == "--update" {
        return match update(&versions, Version::read(&second)) {
            Ok(ready) => {
                if let Some(ready) = ready { println!("{ready}") }
                ExitCode::SUCCESS
            }
            Err(why) => {
                eprintln!("bold: no update: {why}");
                ExitCode::FAILURE
            }
        };
    }
    if first == "--after" {
        if let Ok(pid) = second.parse() { after(pid) }
        args.drain(..args.len().min(2));
    }
    match start(&versions, args) {
        Ok(code) => ExitCode::from(code.clamp(0, 255) as u8),
        Err(why) => {
            eprintln!("bold: {why}");
            ExitCode::FAILURE
        }
    }
}
