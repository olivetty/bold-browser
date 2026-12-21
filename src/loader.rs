// Copyright 2026 olivetty (https://github.com/olivetty)
// SPDX-License-Identifier: AGPL-3.0-only
//! Pages loading in the background, so that the window keeps answering while they come and many tabs can load at
//! once. A few threads take addresses from a queue, fetch and convert each as `lector URL` does, and leave the
//! result for the window, which an eventfd wakes. A thread ends when the queue is empty, and a new one starts when
//! a page is asked for and fewer than `limit` are working: Chrome's way of capping how many pages load at once,
//! with threads in place of its processes.
use crate::unix;
use std::sync::{Arc, Mutex};
use std::time::Instant;

/// A page that finished loading: the job's number, the address asked for, the Markdown and the address it ended
/// at (or why not), and how long it took from leaving the queue.
pub struct Done {
    pub job: u64,
    pub asked: Vec<u8>,
    pub result: Result<(Vec<u8>, Vec<u8>), String>,
    pub ms: f64,
}

struct Shared {
    /// Each job's number, its address, and the HTML to convert if a browser already has the page (lector-web).
    queue: Vec<(u64, Vec<u8>, Option<Vec<u8>>)>,
    done: Vec<Done>,
    working: usize,
}

pub struct Loader {
    shared: Arc<Mutex<Shared>>,
    /// The eventfd that a thread bumps after each page; the window polls it beside the X socket.
    pub wake: u32,
    pub limit: usize,
    next: u64,
    /// Pages asked for and not yet taken back, and threads started in all.
    pub outstanding: usize,
    pub threads: usize,
}

/// Each thread's stack, as large as the main thread's: the decoders and the TLS code were written for that.
const STACK: usize = 8 << 20;

impl Loader {
    pub fn new(limit: usize) -> Result<Loader, String> {
        let wake = match unix::counter() {
            Ok(fd) => fd,
            Err(e) => return Err(format!("cannot make an eventfd: error {}", e)),
        };
        let shared = Arc::new(Mutex::new(Shared { queue: Vec::new(), done: Vec::new(), working: 0 }));
        Ok(Loader { shared, wake, limit: if limit == 0 { 1 } else { limit }, next: 1, outstanding: 0, threads: 0 })
    }

    /// Asks for a page: its job's number, which comes back in `Done`.
    pub fn load(&mut self, address: Vec<u8>) -> u64 {
        self.queue_job(address, None)
    }

    /// Asks for a page that lector-web already has, to convert its HTML as a fetched page is: its job's number.
    pub fn convert(&mut self, address: Vec<u8>, html: Vec<u8>) -> u64 {
        self.queue_job(address, Some(html))
    }

    fn queue_job(&mut self, address: Vec<u8>, html: Option<Vec<u8>>) -> u64 {
        let job = self.next;
        self.next += 1;
        self.outstanding += 1;
        let start = {
            let mut s = self.shared.lock().unwrap();
            s.queue.push((job, address, html));
            if s.working < self.limit {
                s.working += 1;
                true
            } else {
                false
            }
        };
        if start {
            self.threads += 1;
            let shared = self.shared.clone();
            let wake = self.wake;
            std::thread::spawn_detached_with_stack(STACK, move || work(shared, wake));
        }
        job
    }

    /// Drops the pages still waiting in the queue that are not in `live` (their tab was closed); those already
    /// loading finish and are passed over by the window.
    pub fn forget(&mut self, live: &[u64]) {
        let mut s = self.shared.lock().unwrap();
        let before = s.queue.len();
        s.queue.retain(|j| live.contains(&j.0));
        self.outstanding -= before - s.queue.len();
    }

    /// The pages that finished since the last call, in the order they did.
    pub fn take(&mut self) -> Vec<Done> {
        unix::drain(self.wake);
        let done = {
            let mut s = self.shared.lock().unwrap();
            std::mem::replace(&mut s.done, Vec::new())
        };
        self.outstanding -= done.len();
        done
    }

    /// How many threads are working now.
    pub fn working(&self) -> usize {
        self.shared.lock().unwrap().working
    }
}

fn work(shared: Arc<Mutex<Shared>>, wake: u32) {
    loop {
        let job = {
            let mut s = shared.lock().unwrap();
            if s.queue.is_empty() {
                s.working -= 1;
                None
            } else {
                Some(s.queue.remove(0))
            }
        };
        let (number, address, html) = match job {
            Some(j) => j,
            None => return,
        };
        let t = Instant::now();
        let result = match html {
            Some(h) => crate::from_html(&h, &address),
            None => crate::load(&address),
        };
        let ms = t.elapsed().as_secs_f64() * 1000.0;
        shared.lock().unwrap().done.push(Done { job: number, asked: address, result, ms });
        unix::bump(wake);
    }
}
