//! The strip of measurements under the address (F12). Nothing is measured while it is closed.

use std::collections::HashMap;
use std::sync::atomic::{AtomicU32, Ordering};
use std::time::{Duration, Instant};
use std::{fs, process, thread};

use cef::*;
use serde_json::json;

use super::{front, tab, tell_bar, with};
use crate::glue::on_ui;
use crate::{agent, shields};

const HEIGHT: i32 = 32;
/// The kernel counts a process's time in hundredths of a second.
const TICKS: f64 = 100.0;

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
    let (window, bar) = with(|s| (s.window.clone(), s.bar.clone()));
    if let (Some(window), Some(bar)) = (window, bar) {
        View::from(&bar).invalidate_layout();
        window.layout();
    }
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
        let processor = 100.0 * used / TICKS / at.elapsed().as_secs_f64();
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

/// Lector's processes, and the processor time each has spent.
fn spent() -> HashMap<u32, f64> {
    let mut parents = HashMap::new();
    let mut spent = HashMap::new();
    for entry in fs::read_dir("/proc").into_iter().flatten().flatten() {
        let Some(pid) = entry.file_name().to_str().and_then(|n| n.parse::<u32>().ok()) else { continue };
        // "pid (name) state parent ...": the name may hold anything, so count from its end.
        let Ok(stat) = fs::read_to_string(entry.path().join("stat")) else { continue };
        let fields: Vec<&str> = stat.rsplit(')').next().unwrap_or_default().split_whitespace().collect();
        let field = |n: usize| fields.get(n).and_then(|f| f.parse::<f64>().ok()).unwrap_or(0.0);
        parents.insert(pid, field(1) as u32);
        spent.insert(pid, field(11) + field(12));
    }
    let me = process::id();
    let mine = |pid: &u32| std::iter::successors(Some(*pid), |p| parents.get(p).copied()).any(|p| p == me);
    spent.retain(|pid, _| mine(pid));
    spent
}

/// The memory of these processes in MB, what they share counted once. As in Chrome's own task manager, code read from
/// disk is left out: the system takes it back whenever it needs the room.
fn weigh(processes: &HashMap<u32, f64>) -> u64 {
    let memory: u64 = processes.keys().filter_map(|pid| fs::read_to_string(format!("/proc/{pid}/smaps_rollup")).ok()).map(|kept| {
        let own = |l: &str| ["Pss_Anon:", "Pss_Shmem:", "SwapPss:"].iter().find_map(|name| l.strip_prefix(name)?.split_whitespace().next()?.parse::<u64>().ok());
        kept.lines().filter_map(own).sum::<u64>()
    }).sum();
    memory / 1024
}
