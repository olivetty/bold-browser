//! The socket of the running Bold: agents, and a second `bold` that hands its address over.

use std::io::{BufRead, BufReader, Read, Write};
use std::net::Shutdown;
use std::os::fd::{AsRawFd, RawFd};
use std::os::unix::fs::PermissionsExt;
use std::os::unix::net::{UnixListener, UnixStream};
use std::sync::Mutex;
use std::{fs, thread};

use serde_json::Value;

use super::tools::Tools;
use crate::agent::{self, Connected};
use crate::glue::on_ui;
use crate::{paths, window};

/// The largest message taken from an agent.
const LARGEST: u64 = 8 << 20;

/// Starts to listen. What a Bold that crashed left there is in the way.
pub fn listen() {
    let path = paths::socket();
    let _ = fs::remove_file(&path);
    let listener = match UnixListener::bind(&path) {
        Ok(listener) => listener,
        Err(e) => return eprintln!("bold: {}: {e}", path.display()),
    };
    // Only this user may talk to it, wherever the folder is.
    let _ = fs::set_permissions(&path, fs::Permissions::from_mode(0o600));
    thread::spawn(move || {
        for stream in listener.incoming().flatten() {
            thread::spawn(move || serve(stream));
        }
    });
}

/// The agents' connections, by the number of the file that each is served from.
static AGENTS: Mutex<Vec<(RawFd, UnixStream)>> = Mutex::new(Vec::new());

/// Lets the agents go, and hears no others: another Bold takes this one's place, and their pipes wait for it.
pub fn hang_up() {
    let _ = fs::remove_file(paths::socket());
    for (_, agent) in &*AGENTS.lock().unwrap_or_else(|e| e.into_inner()) { let _ = agent.shutdown(Shutdown::Both); }
}

/// The first line says who calls; the rest, for an agent, is MCP, a message a line.
fn serve(stream: UnixStream) {
    let Ok(mut out) = stream.try_clone() else { return };
    let mut lines = BufReader::new(stream);
    let mut next = move || -> Option<String> {
        let mut line = Vec::new();
        let n = lines.by_ref().take(LARGEST).read_until(b'\n', &mut line).ok()?;
        (n > 0).then(|| String::from_utf8_lossy(&line).into_owned())
    };
    let Some(hello) = next().and_then(|l| serde_json::from_str::<Value>(&l).ok()) else { return };
    // Not before: another Bold only looks whether one runs, says nothing, and must not end this one as it leaves.
    let connected = Connected::new();
    match hello["hello"].as_str() {
        Some("open") => {
            let url = hello["url"].as_str().map(str::to_string);
            on_ui(move || {
                window::show(url);
                drop(connected);
            });
        }
        Some("look") => crate::update::look(),
        Some("close") => on_ui(move || {
            window::quit();
            drop(connected);
        }),
        Some("read") => {
            let said = match agent::open(hello["url"].as_str().unwrap_or_default(), false, true) {
                Ok(o) => format!("Title: {}\nURL: {}\n\n{}", o.page.title, o.page.url, o.page.text),
                Err(why) => format!("bold: {why}\n"),
            };
            let _ = out.write_all(said.as_bytes());
        }
        Some("mcp") => {
            let file = out.as_raw_fd();
            AGENTS.lock().unwrap_or_else(|e| e.into_inner()).extend(out.try_clone().map(|s| (file, s)));
            let mut tools = Tools::new(hello["allow_private"] == true);
            while let Some(line) = next() {
                if line.trim().is_empty() { continue }
                if let Some(answer) = super::answer(&mut tools, &line)
                    && out.write_all(format!("{answer}\n").as_bytes()).is_err()
                {
                    break;
                }
            }
            AGENTS.lock().unwrap_or_else(|e| e.into_inner()).retain(|(of, _)| *of != file);
        }
        _ => {}
    }
}
