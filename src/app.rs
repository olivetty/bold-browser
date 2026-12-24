//! Starting Chromium, and the two sets of cookies: the person's and the agent's.

use std::env;
use std::fs::File;
#[cfg(target_os = "macos")]
use std::os::unix::process::CommandExt;
use std::sync::mpsc::{self, Sender};
use std::sync::{Mutex, OnceLock};
use std::time::Duration;
use std::sync::atomic::{AtomicBool, Ordering};

use cef::*;

use crate::fetch::Who;
use crate::glue::{ask, lent, string, text};
#[cfg(target_os = "macos")]
use crate::update;
use crate::{agent, mcp, memory, paths, quiet, shields, window};

static AGENT: OnceLock<RequestContext> = OnceLock::new();
static READY: AtomicBool = AtomicBool::new(false);

/// The cookies and cache a browser uses.
pub fn context(who: Who) -> Option<RequestContext> {
    match who {
        Who::Person => request_context_get_global_context(),
        Who::Agent => AGENT.get().cloned(),
    }
}

wrap_request_context_handler! {
    struct Made {
        tell: Sender<()>,
    }
    impl RequestContextHandler {
        fn on_request_context_initialized(&self, _context: Option<&mut RequestContext>) {
            let _ = self.tell.send(());
        }
    }
}

/// Makes the agent's cookies and cache, when an agent first opens a page: most of the time there is none. It waits until
/// they can be used, so never call it on the UI thread.
pub fn prepare_agent() -> Result<(), String> {
    static ONE: Mutex<()> = Mutex::new(());
    let _one = ONE.lock().unwrap_or_else(|e| e.into_inner());
    if AGENT.get().is_some() {
        return Ok(());
    }
    let (tell, made) = mpsc::channel();
    let context = ask(move || {
        let settings = RequestContextSettings { cache_path: lent(&paths::profile().join("agent").to_string_lossy()), ..Default::default() };
        request_context_create_context(Some(&settings), Some(&mut Made::new(tell)))
    })?;
    made.recv_timeout(Duration::from_secs(10)).map_err(|_| "the agent's profile could not be made")?;
    let _ = AGENT.set(context.ok_or("the agent's profile could not be made")?);
    Ok(())
}

/// What to do once Chromium runs.
#[derive(Clone)]
pub enum Start {
    Window(Option<String>),
    /// Only the socket, for an agent.
    Background,
}

wrap_browser_process_handler! {
    struct Process {
        start: Start,
    }
    impl BrowserProcessHandler {
        fn on_context_initialized(&self) {
            if READY.swap(true, Ordering::SeqCst) { return }
            memory::give_back();
            crate::quiet::keep_no_history();
            shields::start();
            mcp::listen();
            match &self.start {
                Start::Window(url) => window::show(url.clone()),
                // Whoever started it connects in a moment; if nobody does, it ends.
                Start::Background => crate::glue::on_ui_after(30_000, agent::quit_if_idle),
            }
        }
    }
}

wrap_render_process_handler! {
    struct Pages {}
    impl RenderProcessHandler {
        fn on_browser_created(&self, _browser: Option<&mut Browser>, _extra: Option<&mut DictionaryValue>) {
            memory::give_back();
        }
    }
}

wrap_app! {
    struct Bold {
        start: Start,
    }
    impl App {
        fn browser_process_handler(&self) -> Option<BrowserProcessHandler> {
            Some(Process::new(self.start.clone()))
        }
        fn render_process_handler(&self) -> Option<RenderProcessHandler> {
            Some(Pages::new())
        }
        fn on_before_command_line_processing(&self, process: Option<&CefString>, line: Option<&mut CommandLine>) {
            let (true, Some(line)) = (text(process).is_empty(), line) else { return };
            // Chromium keeps the page you left whole for ten minutes, for Back: after YouTube, 400 MB behind a light page.
            let kept = "BackForwardCacheTimeToLiveControl:time_to_live_seconds/20";
            quiet::add(line, "enable-features", kept);
            quiet::hush(line);
            if cfg!(target_os = "linux") && line.has_switch(Some(&string("ozone-platform"))) == 0 {
                let set = |name: &str| env::var_os(name).is_some_and(|v| !v.is_empty());
                let platform = if set("WAYLAND_DISPLAY") { "wayland" } else if set("DISPLAY") { "x11" } else { "headless" };
                line.append_switch_with_value(Some(&string("ozone-platform")), Some(&string(platform)));
                if platform == "headless" {
                    line.append_switch(Some(&string("disable-gpu")));
                }
            }
        }
    }
}

/// Waits to be the only Bold: the lock ends with whoever holds it. None when `told` says that the one that runs has
/// taken over what this one was started for. Chromium's own lock lets two through when they start in the same moment.
fn only(told: impl Fn() -> bool) -> Result<Option<File>, String> {
    let path = paths::lock();
    let lock = File::create(&path).map_err(|e| format!("{}: {e}", path.display()))?;
    for _ in 0..200 {
        if told() {
            return Ok(None);
        }
        if lock.try_lock().is_ok() {
            return Ok(Some(lock));
        }
        std::thread::sleep(Duration::from_millis(100));
    }
    Err("another Bold runs, but does not answer".into())
}

/// Runs Bold until its window is closed and no agent is connected. In one of Chromium's helper processes, runs that.
pub fn run(start: Start, told: impl Fn() -> bool) -> Result<(), String> {
    let args = args::Args::new();
    #[cfg(target_os = "macos")]
    let (window, program) = (matches!(start, Start::Window(_)), update::mac::program());
    #[cfg(target_os = "macos")]
    let _chromium = crate::mac::load(&args, window)?;
    let _ = api_hash(sys::CEF_API_VERSION_LAST, 0);
    let mut app = Bold::new(start);
    let code = execute_process(Some(args.as_main_args()), Some(&mut app), std::ptr::null_mut());
    if code >= 0 {
        std::process::exit(code);
    }
    #[cfg(target_os = "linux")]
    if !sandbox_works() {
        return Err("Ubuntu does not let Bold build its sandbox: install it again, which asks for that permission".into());
    }
    let Some(_lock) = only(told)? else { return Ok(()) };
    #[cfg(target_os = "macos")]
    if update::mac::program() != program {
        // While it waited, a new version took its place, and this one's Chromium is gone.
        return Err(std::process::Command::new(env::current_exe().map_err(|e| e.to_string())?).args(env::args_os().skip(1)).exec().to_string());
    }
    #[cfg(target_os = "macos")]
    if window && !update::mac::watched() { return Ok(()) }
    let profile = paths::profile();
    let settings = Settings {
        root_cache_path: string(&profile.to_string_lossy()),
        cache_path: string(&profile.join("person").to_string_lossy()),
        windowless_rendering_enabled: 1,
        log_severity: LogSeverity::ERROR,
        log_file: string(&profile.join("chromium.log").to_string_lossy()),
        ..Default::default()
    };
    if initialize(Some(args.as_main_args()), Some(&settings), Some(&mut app), std::ptr::null_mut()) != 1 {
        return Err("Chromium did not start".into());
    }
    #[cfg(target_os = "macos")]
    let _dock = crate::mac::listen();
    run_message_loop();
    let _ = std::fs::remove_file(paths::socket());
    shutdown();
    #[cfg(target_os = "macos")]
    update::mac::end();
    Ok(())
}

/// Whether this program may make a namespace and use it, which Chromium's sandbox needs. Ubuntu's AppArmor allows it
/// only to the programs that have a profile. Tried in a child, which ends at once.
#[cfg(target_os = "linux")]
fn sandbox_works() -> bool {
    // SAFETY: the child calls only `unshare` and `_exit`, both safe after a fork; no other thread runs yet.
    unsafe {
        let child = libc::fork();
        if child == 0 {
            let works = libc::unshare(libc::CLONE_NEWUSER) == 0 && libc::unshare(libc::CLONE_NEWNET) == 0;
            libc::_exit(!works as i32);
        }
        let mut status = 0;
        child < 0 || libc::waitpid(child, &mut status, 0) < 0 || status == 0
    }
}
