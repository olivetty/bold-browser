//! Memory that the C library keeps for itself, given back.
//!
//! Chrome replaces the allocator of the C library with its own; a library such as CEF cannot. The C library keeps apart
//! memory for each group of threads and rarely returns it: 200 MB in a page's process, on YouTube.
//!
//! This is the C library of Linux. On a Mac nothing is done: how its own behaves was not measured.

#[cfg(target_os = "linux")]
use std::{sync::Once, thread, time::Duration};

/// Free memory worth returning, in bytes.
#[cfg(target_os = "linux")]
const MUCH: usize = 8 << 20;

/// Two groups instead of eight for each core. First in every process, before other threads run.
#[cfg(target_os = "linux")]
pub fn share() {
    // SAFETY: it only sets a number of the allocator's.
    unsafe { libc::mallopt(libc::M_ARENA_MAX, 2) };
}

/// From now on, returns what this process keeps and does not use.
#[cfg(target_os = "linux")]
pub fn give_back() {
    static ONCE: Once = Once::new();
    ONCE.call_once(|| {
        thread::spawn(|| loop {
            thread::sleep(Duration::from_secs(10));
            // SAFETY: both may be called from any thread, at any time.
            unsafe {
                if libc::mallinfo2().fordblks > MUCH {
                    libc::malloc_trim(0);
                }
            }
        });
    });
}

#[cfg(not(target_os = "linux"))]
pub fn share() {}

#[cfg(not(target_os = "linux"))]
pub fn give_back() {}
