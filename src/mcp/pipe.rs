//! The other end: what `lector --mcp` and `lector --read` are, a pipe to the lector that runs, started if none does.

use std::io::{self, BufRead, BufReader, Read, Write};
use std::net::Shutdown;
use std::os::unix::net::UnixStream;
use std::os::unix::process::CommandExt;
use std::process::{Command, Stdio};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::Duration;
use std::{env, thread};

use serde_json::{Value, json};

use crate::paths;

/// Says one line to the running lector, if one runs.
pub fn say(hello: &Value) -> Option<UnixStream> {
    let mut stream = UnixStream::connect(paths::socket()).ok()?;
    stream.write_all(format!("{hello}\n").as_bytes()).ok()?;
    Some(stream)
}

fn start() -> Result<(), String> {
    // Through what knows the versions, if it was: this one may be old by now.
    let program = env::var_os("LECTOR_START").map(Ok).unwrap_or_else(|| env::current_exe().map(Into::into)).map_err(|e| e.to_string())?;
    // Apart from this terminal, so that it can outlive the agent that started it if the person opens its window.
    Command::new(program).arg("--background").stdin(Stdio::null()).stdout(Stdio::null()).process_group(0).spawn().map(|_| ()).map_err(|e| format!("could not start: {e}"))
}

fn wait(hello: &Value, tenths: u32) -> Option<UnixStream> {
    for i in 0..tenths {
        if i > 0 { thread::sleep(Duration::from_millis(100)) }
        if let Some(stream) = say(hello) { return Some(stream) }
    }
    None
}

fn connect(hello: &Value) -> Result<UnixStream, String> {
    if let Some(stream) = say(hello) { return Ok(stream) }
    start()?;
    wait(hello, 200).ok_or("lector did not start".into())
}

/// Prints what the running lector answers.
pub fn read(hello: &Value) -> Result<(), String> {
    io::copy(&mut connect(hello)?, &mut io::stdout()).map(|_| ()).map_err(|e| e.to_string())
}

#[derive(Default)]
struct Talk {
    to: Option<UnixStream>,
    /// How the agent introduced itself: said again to a lector that has just started.
    first: Option<String>,
    /// Asked, and not yet answered: the number, and the line itself.
    waits: Vec<(Value, String)>,
    /// Said while there was nobody to hear.
    kept: Vec<String>,
    ended: bool,
}

impl Talk {
    /// Passes on a line of the agent's, or keeps it for the next lector.
    fn say(&mut self, line: String) {
        let Some(to) = self.to.as_mut() else { return self.kept.push(line) };
        let _ = to.write_all(line.as_bytes());
        let said: Value = serde_json::from_str(&line).unwrap_or_default();
        if said["method"].is_string() && !said["id"].is_null() { self.waits.push((said["id"].clone(), line)) }
    }
}

/// Connects an agent on standard input and output to the running lector, and to the next one when that is started anew.
pub fn pipe(hello: &Value) -> Result<(), String> {
    let mut stream = connect(hello)?;
    let talk = Arc::new(Mutex::new(Talk { to: stream.try_clone().ok(), ..Talk::default() }));
    let agent = talk.clone();
    thread::spawn(move || listen(&agent));
    let mut again = false;
    loop {
        for line in BufReader::new(stream).split(b'\n').map_while(Result::ok) {
            // The answer to what we said again, which the agent has had.
            if std::mem::take(&mut again) { continue }
            if let Ok(said) = serde_json::from_slice::<Value>(&line) { lock(&talk).waits.retain(|(id, _)| *id != said["id"]) }
            if !print(&line) { return Ok(()) }
        }
        let lost = {
            let mut talk = lock(&talk);
            if talk.ended { return Ok(()) }
            talk.to = None;
            let lost = std::mem::take(&mut talk.waits);
            // One that ended before it answered to the introduction did nothing of what came after: a lector that was
            // killed can still be reached for a moment. The next one is asked instead.
            if again {
                talk.kept.splice(0..0, lost.into_iter().map(|(_, line)| line));
                Vec::new()
            } else {
                lost
            }
        };
        for (id, _) in lost {
            let why = json!({ "jsonrpc": "2.0", "id": id, "error": { "code": -32000, "message": "lector was started anew: read the page again" } });
            print(why.to_string().as_bytes());
        }
        // The one that comes in its place takes a moment. If none does, it did not end by its own will.
        stream = match wait(hello, 100) { Some(stream) => stream, None => connect(hello)? };
        let mut talk = lock(&talk);
        if talk.ended { return Ok(()) }
        if let Some(first) = &talk.first {
            again = true;
            let _ = stream.write_all(first.as_bytes());
        }
        talk.to = stream.try_clone().ok();
        for line in std::mem::take(&mut talk.kept) { talk.say(line) }
    }
}

fn lock(talk: &Mutex<Talk>) -> MutexGuard<'_, Talk> {
    talk.lock().unwrap_or_else(|e| e.into_inner())
}

/// Passes on what the agent says.
fn listen(talk: &Mutex<Talk>) {
    let mut lines = BufReader::new(io::stdin());
    let mut bytes = Vec::new();
    while { bytes.clear(); lines.by_ref().read_until(b'\n', &mut bytes).is_ok_and(|n| n > 0) } {
        let line = format!("{}\n", String::from_utf8_lossy(&bytes).trim_end());
        let said: Value = serde_json::from_str(&line).unwrap_or_default();
        let mut talk = lock(talk);
        if said["method"] == "initialize" { talk.first = Some(line.clone()) }
        talk.say(line);
    }
    let mut talk = lock(talk);
    talk.ended = true;
    if let Some(to) = &talk.to { let _ = to.shutdown(Shutdown::Write); }
}

fn print(line: &[u8]) -> bool {
    let mut out = io::stdout().lock();
    out.write_all(line).and_then(|()| out.write_all(b"\n")).and_then(|()| out.flush()).is_ok()
}
