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
/// Who has answered, and what: the page itself is `None`, a frame of it from another site is its session.
type Answers = Vec<(Option<String>, Value)>;
type Waiting = Arc<Mutex<HashMap<i32, Box<dyn FnOnce(Answer) + Send>>>>;

struct Line {
    host: BrowserHost,
    waiting: Waiting,
    /// The sessions of its frames from other sites, which run in processes of their own.
    frames: Arc<Mutex<Vec<String>>>,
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
        frames: Arc<Mutex<Vec<String>>>,
    }
    impl DevToolsMessageObserver {
        // The whole message: CEF's own reading of it stumbles over the name of a session.
        fn on_dev_tools_message(&self, _browser: Option<&mut Browser>, message: Option<&[u8]>) -> i32 {
            let Ok(mut said) = serde_json::from_slice::<Value>(message.unwrap_or_default()) else { return 1 };
            if let Some(id) = said["id"].as_i64() {
                let Some(then) = self.waiting.lock().unwrap().remove(&(id as i32)) else { return 1 };
                let error = said.get("error").map(|e| e["message"].as_str().unwrap_or("the page refused").to_string());
                then(error.map_or_else(|| Ok(said["result"].take()), Err));
            } else if said["method"] == "Target.attachedToTarget" && said["params"]["targetInfo"]["type"] == "iframe"
                && let Some(session) = said["params"]["sessionId"].as_str()
            {
                self.frames.lock().unwrap().push(session.into());
            }
            1
        }
    }
}

/// Opens the line to a new browser. On the UI thread.
pub fn attach(browser: &Browser) {
    let Some(host) = browser.host() else { return };
    let waiting = Waiting::default();
    let frames = Arc::<Mutex<Vec<String>>>::default();
    let _observer = host.add_dev_tools_message_observer(Some(&mut Observer::new(waiting.clone(), frames.clone())));
    LINES.with_borrow_mut(|l| l.insert(browser.identifier(), Line { host, waiting, frames, _observer }));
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
    send_to(browser, None, method, params, then);
}

/// The same, to a frame that `everywhere` has named.
pub fn send_to(browser: i32, frame: Option<&str>, method: &str, params: Value, then: impl FnOnce(Answer) + Send + 'static) {
    let line = LINES.with_borrow(|l| l.get(&browser).map(|l| (l.host.clone(), l.waiting.clone())));
    let Some((host, waiting)) = line else { return then(Err("the page is closed".into())) };
    let id = NEXT.fetch_add(1, Ordering::Relaxed);
    waiting.lock().unwrap().insert(id, Box::new(then));
    let mut message = json!({ "id": id, "method": method, "params": params });
    if let Some(frame) = frame {
        message["sessionId"] = frame.into();
    }
    let message = message.to_string();
    if host.send_dev_tools_message(Some(message.as_bytes())) == 0 {
        let then = waiting.lock().unwrap().remove(&id);
        if let Some(then) = then { then(Err("the page does not answer".into())) }
    }
}

/// Runs a script in the page and in its frames from other sites, and hands over what each has answered, the page first.
/// On the UI thread.
pub fn everywhere(browser: i32, script: &str, then: impl FnOnce(Answers) + Send + 'static) {
    let params = json!({ "expression": script, "awaitPromise": true, "returnByValue": true });
    // Those that are there already are named before this is answered.
    send(browser, "Target.setAutoAttach", json!({ "autoAttach": true, "waitForDebuggerOnStart": false, "flatten": true }), move |_| {
        on_ui(move || {
            let frames = LINES.with_borrow(|l| l.get(&browser).map(|l| l.frames.clone())).unwrap_or_default();
            let mut asked = vec![None];
            asked.extend(frames.lock().unwrap().iter().cloned().map(Some));
            let answers = Arc::new(Mutex::new((asked.len(), Answers::new(), Some(then))));
            for frame in asked {
                let (answers, frames, who) = (answers.clone(), frames.clone(), frame.clone());
                send_to(browser, who.as_deref(), "Runtime.evaluate", params.clone(), move |answer| {
                    // It has left the page.
                    if let (Some(gone), Err(_)) = (&frame, &answer) { frames.lock().unwrap().retain(|f| f != gone) }
                    let mut all = answers.lock().unwrap();
                    all.0 -= 1;
                    let said = answer.unwrap_or_default()["result"]["value"].take();
                    if frame.is_none() { all.1.insert(0, (frame, said)) } else { all.1.push((frame, said)) }
                    if all.0 == 0 && let Some(then) = all.2.take() {
                        let said = std::mem::take(&mut all.1);
                        drop(all);
                        then(said);
                    }
                });
            }
        });
    });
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
