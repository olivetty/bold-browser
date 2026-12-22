//! Chrome's DevTools protocol to a browser we hold, inside the process: no port is opened.
//! Scripts run in a world of their own: the page sees neither them nor what they keep.

use std::cell::RefCell;
use std::collections::HashMap;
use std::sync::atomic::{AtomicI32, Ordering};
use std::sync::{Arc, Mutex, mpsc};
use std::time::Duration;

use cef::*;
use serde_json::{Value, json};

use crate::glue::on_ui;

type Answer = Result<Value, String>;
type Waiting = Arc<Mutex<HashMap<i32, Box<dyn FnOnce(Answer) + Send>>>>;

struct Line {
    host: BrowserHost,
    waiting: Waiting,
    _observer: Option<Registration>,
}

thread_local! {
    /// By browser, on the UI thread.
    static LINES: RefCell<HashMap<i32, Line>> = RefCell::default();
}

static NEXT: AtomicI32 = AtomicI32::new(1);

wrap_dev_tools_message_observer! {
    struct Observer {
        waiting: Waiting,
    }
    impl DevToolsMessageObserver {
        fn on_dev_tools_method_result(&self, _browser: Option<&mut Browser>, id: i32, success: i32, result: Option<&[u8]>) {
            let Some(then) = self.waiting.lock().unwrap().remove(&id) else { return };
            let value: Value = serde_json::from_slice(result.unwrap_or(b"{}")).unwrap_or(Value::Null);
            then(if success != 0 { Ok(value) } else { Err(value["message"].as_str().unwrap_or("the page refused").into()) });
        }
    }
}

/// Opens the line to a new browser. On the UI thread.
pub fn attach(browser: &Browser) {
    let Some(host) = browser.host() else { return };
    let waiting = Waiting::default();
    let _observer = host.add_dev_tools_message_observer(Some(&mut Observer::new(waiting.clone())));
    LINES.with_borrow_mut(|l| l.insert(browser.identifier(), Line { host, waiting, _observer }));
}

/// The browser is gone: whoever waits is told.
pub fn detach(browser: i32) {
    let line = LINES.with_borrow_mut(|l| l.remove(&browser));
    let Some(line) = line else { return };
    let waiting = std::mem::take(&mut *line.waiting.lock().unwrap());
    waiting.into_values().for_each(|then| then(Err("the page is closed".into())));
}

/// Calls a method and hands its answer to `then`. On the UI thread.
pub fn send(browser: i32, method: &str, params: Value, then: impl FnOnce(Answer) + Send + 'static) {
    let line = LINES.with_borrow(|l| l.get(&browser).map(|l| (l.host.clone(), l.waiting.clone())));
    let Some((host, waiting)) = line else { return then(Err("the page is closed".into())) };
    let id = NEXT.fetch_add(1, Ordering::Relaxed);
    waiting.lock().unwrap().insert(id, Box::new(then));
    let message = json!({ "id": id, "method": method, "params": params }).to_string();
    if host.send_dev_tools_message(Some(message.as_bytes())) == 0 {
        let then = waiting.lock().unwrap().remove(&id);
        if let Some(then) = then { then(Err("the page does not answer".into())) }
    }
}

/// Calls a method and waits for its answer. Never from the UI thread.
pub fn call(browser: i32, method: &str, params: Value, seconds: u64) -> Answer {
    let (answer, wait) = mpsc::channel();
    let method = method.to_string();
    on_ui(move || send(browser, &method, params, move |a| { let _ = answer.send(a); }));
    wait.recv_timeout(Duration::from_secs(seconds)).map_err(|_| "the page did not answer in time".to_string())?
}

/// Runs a script in lector's own world of the page's main frame, and waits for its value.
pub fn eval(browser: i32, script: &str, seconds: u64) -> Answer {
    let tree = call(browser, "Page.getFrameTree", json!({}), 10)?;
    let frame = &tree["frameTree"]["frame"]["id"];
    // Asking again for a world of the same name gives the one that is there.
    let world = call(browser, "Page.createIsolatedWorld", json!({ "frameId": frame, "worldName": "lector" }), 10)?;
    let params = json!({ "expression": script, "contextId": world["executionContextId"], "returnByValue": true, "awaitPromise": true });
    let answer = call(browser, "Runtime.evaluate", params, seconds)?;
    if let Some(error) = answer.get("exceptionDetails") {
        let text = error["exception"]["description"].as_str().or(error["text"].as_str()).unwrap_or("the script failed");
        return Err(text.lines().next().unwrap_or_default().into());
    }
    Ok(answer["result"]["value"].clone())
}
