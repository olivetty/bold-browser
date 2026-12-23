//! What lector's processes use: this one and those it started, as each system counts it.

pub use system::{spent, weigh};

#[cfg(not(target_os = "macos"))]
mod system {
    use std::collections::HashMap;
    use std::{fs, process};

    /// The kernel counts a process's time in hundredths of a second.
    const TICKS: f64 = 100.0;

    /// Lector's processes, and the processor time each has spent, in seconds.
    pub fn spent() -> HashMap<u32, f64> {
        let mut parents = HashMap::new();
        let mut spent = HashMap::new();
        for entry in fs::read_dir("/proc").into_iter().flatten().flatten() {
            let Some(pid) = entry.file_name().to_str().and_then(|n| n.parse::<u32>().ok()) else { continue };
            // "pid (name) state parent ...": the name may hold anything, so count from its end.
            let Ok(stat) = fs::read_to_string(entry.path().join("stat")) else { continue };
            let fields: Vec<&str> = stat.rsplit(')').next().unwrap_or_default().split_whitespace().collect();
            let field = |n: usize| fields.get(n).and_then(|f| f.parse::<f64>().ok()).unwrap_or(0.0);
            parents.insert(pid, field(1) as u32);
            spent.insert(pid, (field(11) + field(12)) / TICKS);
        }
        let me = process::id();
        let mine = |pid: &u32| std::iter::successors(Some(*pid), |p| parents.get(p).copied()).any(|p| p == me);
        spent.retain(|pid, _| mine(pid));
        spent
    }

    /// The memory of these processes in MB, what they share counted once. As in Chrome's own task manager, code read from
    /// disk is left out: the system takes it back whenever it needs the room.
    pub fn weigh(processes: &HashMap<u32, f64>) -> u64 {
        let memory: u64 = processes.keys().filter_map(|pid| fs::read_to_string(format!("/proc/{pid}/smaps_rollup")).ok()).map(|kept| {
            let own = |l: &str| ["Pss_Anon:", "Pss_Shmem:", "SwapPss:"].iter().find_map(|name| l.strip_prefix(name)?.split_whitespace().next()?.parse::<u64>().ok());
            kept.lines().filter_map(own).sum::<u64>()
        }).sum();
        memory / 1024
    }
}

#[cfg(target_os = "macos")]
mod system {
    use std::collections::HashMap;
    use std::{mem, process};

    use libc::{c_int, rusage_info_v2};

    /// Of the helpers of one lector there are some tens; more than this are not counted.
    const MOST: usize = 1024;

    /// Lector's processes, and the processor time each has spent, in seconds.
    pub fn spent() -> HashMap<u32, f64> {
        let tick = tick();
        let mut spent = HashMap::new();
        let mut ask = vec![process::id()];
        while let Some(pid) = ask.pop() {
            // One that has just ended is not there to be asked.
            let Some(used) = used(pid) else { continue };
            if spent.insert(pid, (used.ri_user_time + used.ri_system_time) as f64 * tick).is_none() { ask.extend(children(pid)) }
        }
        spent
    }

    /// The memory of these processes in MB: for each its footprint, as Activity Monitor and Chrome's task manager show it.
    /// Code read from disk is not in it, and what is compressed is.
    pub fn weigh(processes: &HashMap<u32, f64>) -> u64 {
        processes.keys().filter_map(|pid| used(*pid)).map(|u| u.ri_phys_footprint).sum::<u64>() >> 20
    }

    fn used(pid: u32) -> Option<rusage_info_v2> {
        // SAFETY: zeroes are a value of it, and the flavor asked for is the one that it has room for.
        unsafe {
            let mut used: rusage_info_v2 = mem::zeroed();
            (libc::proc_pid_rusage(pid as c_int, libc::RUSAGE_INFO_V2, (&raw mut used).cast()) == 0).then_some(used)
        }
    }

    fn children(pid: u32) -> Vec<u32> {
        let mut found = vec![0u32; MOST];
        // SAFETY: it is told how many bytes there are, and answers how many numbers it wrote.
        let many = unsafe { libc::proc_listchildpids(pid as c_int, found.as_mut_ptr().cast(), (MOST * size_of::<u32>()) as c_int) };
        found.truncate(many.max(0) as usize);
        found
    }

    /// The system counts time in steps of its own clock: how long one is, in seconds.
    #[allow(deprecated)] // By `libc`, for a crate that would be here only for this.
    fn tick() -> f64 {
        let mut step = libc::mach_timebase_info { numer: 0, denom: 0 };
        // SAFETY: it lives through the call.
        unsafe { libc::mach_timebase_info(&mut step) };
        step.numer as f64 / step.denom.max(1) as f64 / 1e9
    }
}

#[cfg(test)]
mod tests {
    use std::process::{Command, id};
    use std::time::{Duration, Instant};

    use super::*;

    #[test]
    fn work_and_memory_are_seen() {
        let mut child = Command::new("sleep").arg("5").spawn().unwrap();
        let (before, weight) = (spent(), weigh(&spent()));
        let kept = std::hint::black_box(vec![1u8; 200 << 20]);
        let began = Instant::now();
        while began.elapsed() < Duration::from_millis(400) { std::hint::black_box(0); }
        let (after, more) = (spent(), weigh(&spent()));
        let _ = (child.kill(), child.wait());
        assert!(before.contains_key(&child.id()));
        // Other tests run beside this one, in the same process.
        assert!((0.2..20.0).contains(&(after[&id()] - before[&id()])), "{} s", after[&id()] - before[&id()]);
        assert!(more > weight + 150, "{weight} MB, then {more}");
        drop(kept);
    }
}
