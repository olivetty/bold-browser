//! Memory that the C library keeps for itself, given back.
//!
//! Chrome replaces the allocator of the C library with its own; a library such as CEF cannot. The C library keeps apart
//! memory for each group of threads and rarely returns it: 200 MB in a page's process, on YouTube.

use std::sync::Once;
use std::time::Duration;
use std::thread;

/// Free memory worth returning, in bytes.
const MUCH: usize = 8 << 20;

/// Two groups instead of eight for each core. First in every process, before other threads run.
pub fn share() {
    // SAFETY: it only sets a number of the allocator's.
    unsafe { libc::mallopt(libc::M_ARENA_MAX, 2) };
}

/// From now on, returns what this process keeps and does not use.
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
