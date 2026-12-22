//! The other end: what `lector --mcp` and `lector --read` are, a pipe to the lector that runs, started if none does.

use std::io::{self, Read, Write};
use std::net::Shutdown;
use std::os::unix::net::UnixStream;
use std::os::unix::process::CommandExt;
use std::process::{Command, Stdio};
use std::time::Duration;
use std::{env, thread};

use serde_json::Value;

use crate::paths;

/// Says one line to the running lector, if one runs.
pub fn say(hello: &Value) -> Option<UnixStream> {
    let mut stream = UnixStream::connect(paths::socket()).ok()?;
    stream.write_all(format!("{hello}\n").as_bytes()).ok()?;
    Some(stream)
}

fn start() -> io::Result<()> {
    // Apart from this terminal, so that it can outlive the agent that started it if the person opens its window.
    Command::new(env::current_exe()?).arg("--background").stdin(Stdio::null()).stdout(Stdio::null()).process_group(0).spawn().map(|_| ())
}

/// Connects standard input and output to the running lector until either ends.
pub fn pipe(hello: &Value) -> Result<(), String> {
    let mut stream = say(hello);
    if stream.is_none() {
        start().map_err(|e| format!("could not start: {e}"))?;
        for _ in 0..200 {
            thread::sleep(Duration::from_millis(100));
            stream = say(hello);
            if stream.is_some() { break }
        }
    }
    let mut stream = stream.ok_or("lector did not start")?;
    let mut to = stream.try_clone().map_err(|e| e.to_string())?;
    thread::spawn(move || {
        let _ = io::copy(&mut io::stdin(), &mut to);
        let _ = to.shutdown(Shutdown::Write);
    });
    let mut out = io::stdout().lock();
    let mut bytes = [0; 1 << 16];
    while let Ok(n @ 1..) = stream.read(&mut bytes) {
        if out.write_all(&bytes[..n]).and_then(|()| out.flush()).is_err() { break }
    }
    Ok(())
}
