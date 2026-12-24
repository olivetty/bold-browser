//! Bold: a light browser on Chromium. Tabs that sleep for people, pages as Markdown for agents.

mod address;
mod agent;
mod app;
mod browser;
mod devtools;
mod fetch;
mod glue;
mod history;
mod legacy;
#[cfg(target_os = "macos")]
mod mac;
mod mcp;
mod memory;
#[cfg(target_os = "macos")]
mod menu;
mod page;
mod paths;
mod quiet;
mod shields;
mod theme;
mod update;
mod window;

use std::os::unix::net::UnixStream;
use std::process::{Command, ExitCode};
use std::{env, fs};

use serde_json::json;

const HELP: &str = "bold [ADDRESS]              open the window, or a tab in the one that is open
bold --close                close the window, and what plays without it
bold --mcp                  serve an agent over MCP, on standard input and output
        --allow-private     and let it open addresses on this computer and its network
bold --read ADDRESS         print a page as Markdown
bold --look                 look for a new version now, and not in some hours
bold --version

BOLD_HOME=FOLDER keeps everything in FOLDER; BOLD_SHIELDS=off blocks no ads.
Other options go to Chromium.";

fn main() -> ExitCode {
    memory::share();
    let args: Vec<String> = env::args().skip(1).collect();
    // The desktop keeps a volume for each program, and Chromium calls itself "Chromium": Bold would be as loud, or as
    // silent, as the last program that did.
    if env::var_os("PULSE_PROP").is_none() {
        // SAFETY: nothing else runs yet.
        unsafe { env::set_var("PULSE_PROP", "application.id=bold application.name=Bold application.icon_name=bold") };
    }
    let has = |name: &str| args.iter().any(|a| a == name);
    let word = args.iter().find(|a| !a.starts_with('-')).cloned();
    let done = if args.iter().any(|a| a.starts_with("--type=")) || has("--background") {
        app::run(app::Start::Background, || UnixStream::connect(paths::socket()).is_ok())
    } else if has("--help") || has("-h") {
        println!("{HELP}");
        Ok(())
    } else if has("--version") {
        println!("bold {}", update::version());
        Ok(())
    } else if let Err(why) = legacy::take() {
        notify(&why);
        Err(why)
    } else if has("--close") {
        mcp::say(&json!({ "hello": "close" }));
        Ok(())
    } else if has("--look") {
        mcp::say(&json!({ "hello": "look" })).map(drop).ok_or("no Bold runs".into())
    } else if has("--mcp") {
        mcp::pipe(&json!({ "hello": "mcp", "allow_private": has("--allow-private") }))
    } else if has("--read") {
        match word {
            Some(url) => mcp::read(&json!({ "hello": "read", "url": address::typed(&url) })),
            None => Err("--read needs an address".into()),
        }
    } else {
        // A file given by its path, as a file manager does.
        let url = word.map(|w| match fs::canonicalize(&w) {
            Ok(path) => url::Url::from_file_path(path).map(String::from).unwrap_or(w),
            Err(_) => address::typed(&w),
        });
        let told = json!({ "hello": "open", "url": url });
        app::run(app::Start::Window(url), || mcp::say(&told).is_some()).inspect_err(|why| notify(why))
    };
    match done {
        Ok(()) => ExitCode::SUCCESS,
        Err(why) => {
            eprintln!("bold: {why}");
            ExitCode::FAILURE
        }
    }
}

/// From the icon there is no terminal to read it in.
fn notify(why: &str) {
    let _ = if cfg!(target_os = "macos") {
        Command::new("osascript").args(["-e", "on run why", "-e", "display notification (item 1 of why) with title \"Bold did not start\"", "-e", "end run", why]).status()
    } else {
        Command::new("notify-send").args(["--app-name=Bold", "Bold did not start", why]).status()
    };
}
