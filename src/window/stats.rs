//! The strip of measurements under the address (F12). Nothing is measured while it is closed.

use std::sync::atomic::{AtomicU32, Ordering};
use std::time::{Duration, Instant};
use std::thread;

use serde_json::json;

use super::processes::{spent, weigh};
use super::{front, tab, tell_bar, with};
use crate::glue::on_ui;
use crate::{agent, shields};

const HEIGHT: i32 = 32;

/// Goes up at each opening and closing: odd is open. Whoever measures stops when it is no longer their number.
static TURN: AtomicU32 = AtomicU32::new(0);

pub fn is_open() -> bool {
    TURN.load(Ordering::SeqCst) % 2 == 1
}

/// What the strip adds to the toolbar's height.
pub fn height() -> i32 {
    if is_open() { HEIGHT } else { 0 }
}

pub fn toggle() {
    let turn = TURN.fetch_add(1, Ordering::SeqCst) + 1;
    super::place();
    if is_open() {
        thread::spawn(move || watch(turn));
    }
}

fn watch(turn: u32) {
    let (mut before, mut at) = (spent(), Instant::now());
    let mut memory = weigh(&before);
    let mut pause = Duration::from_millis(400);
    for round in 1.. {
        thread::sleep(pause);
        if TURN.load(Ordering::SeqCst) != turn { return }
        let spent = spent();
        // The kernel walks all the memory to weigh it: at each round, it would be a good part of the processor shown.
        if round % 3 == 0 { memory = weigh(&spent) }
        let used: f64 = spent.iter().map(|(p, t)| t - before.get(p).unwrap_or(&0.0)).sum();
        let processor = 100.0 * used / at.elapsed().as_secs_f64();
        (before, at) = (spent, Instant::now());
        on_ui(move || tell(memory, processor));
        pause = Duration::from_secs(2);
    }
}

fn tell(memory: u64, processor: f64) {
    let (awake, all) = with(|s| (s.tabs.iter().filter(|t| t.view.is_some()).count(), s.tabs.len()));
    let (browser, took) = front().and_then(|id| tab(id, |t| (t.browser, t.took))).unwrap_or_default();
    let (here, blocked) = shields::blocked(browser);
    tell_bar("stats", json!({
        "memory": memory, "processor": processor, "awake": awake, "asleep": all - awake, "took": took.map(|t| t.as_secs_f64()),
        "here": here, "blocked": blocked, "agents": agent::connected(),
    }));
}
