//! The small things every CEF file needs: strings, and work handed to CEF's UI thread.

use std::sync::{Arc, Mutex, mpsc};
use std::time::Duration;

use cef::*;

pub fn string(text: &str) -> CefString {
    CefString::from(text)
}

pub fn text(string: Option<&CefString>) -> String {
    string.map(|s| s.to_string()).unwrap_or_default()
}

/// The text of a string that CEF gave away.
pub fn owned(string: CefStringUserfree) -> String {
    CefString::from(&string).to_string()
}

/// A string to write into a struct that CEF reads after a callback returns. The binding drops the strings it owns on
/// the way back, so this passes on a borrowed copy of one that is never freed: only for the few set once.
pub fn lent(text: &str) -> CefString {
    let own = string(text);
    let copy = own.clone();
    std::mem::forget(own);
    copy
}

type Work = Arc<Mutex<Option<Box<dyn FnOnce() + Send>>>>;

wrap_task! {
    struct Job {
        work: Work,
    }
    impl Task {
        fn execute(&self) {
            let work = self.work.lock().unwrap().take();
            if let Some(work) = work { work() }
        }
    }
}

fn job(work: impl FnOnce() + Send + 'static) -> Task {
    Job::new(Arc::new(Mutex::new(Some(Box::new(work)))))
}

/// Runs `work` on the UI thread, after what it is doing now.
pub fn on_ui(work: impl FnOnce() + Send + 'static) {
    post_task(ThreadId::UI, Some(&mut job(work)));
}

pub fn on_ui_after(ms: i64, work: impl FnOnce() + Send + 'static) {
    post_delayed_task(ThreadId::UI, Some(&mut job(work)), ms);
}

/// Runs `work` on the UI thread and waits for what it returns. Never call it from the UI thread.
pub fn ask<T: Send + 'static>(work: impl FnOnce() -> T + Send + 'static) -> Result<T, String> {
    let (send, receive) = mpsc::channel();
    on_ui(move || {
        let _ = send.send(work());
    });
    receive.recv_timeout(Duration::from_secs(20)).map_err(|_| "lector is busy or closing".to_string())
}
