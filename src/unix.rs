// Copyright 2026 olivetty (https://github.com/olivetty)
// SPDX-License-Identifier: AGPL-3.0-only

//! A stream socket to a path on this computer, which Rattle's standard library has no type for yet, made from the
//! Linux calls in `std::os::linux`.

use std::os::linux;

/// What a negative answer from Linux means, for the errors that connecting can give.
pub fn error_name(code: isize) -> &'static str {
    match code {
        -2 => "no such file",
        -13 => "permission denied",
        -36 => "the path is too long",
        -111 => "connection refused",
        -97 => "address family not supported",
        _ => "error",
    }
}

/// A descriptor for a stream socket connected to `path`, or Linux's negative error number.
pub fn connect(path: &[u8]) -> Result<u32, isize> {
    if path.len() > 107 {
        return Err(-36);
    }
    // AF_UNIX, SOCK_STREAM.
    let made = linux::socket(1, 1, 0);
    if made < 0 {
        return Err(made);
    }
    let descriptor = made as u32;
    // A sockaddr_un: the family as a little-endian u16, then the path, ended by a zero.
    let mut address = [0u8; 110];
    address[0] = 1;
    let mut i = 0;
    while i < path.len() {
        address[2 + i] = path[i];
        i += 1;
    }
    let whole: &[u8] = &address;
    let answer = linux::connect(descriptor, Some(whole), 110);
    if answer < 0 {
        return Err(answer);
    }
    Ok(descriptor)
}

/// Writes all of `data`, or gives Linux's negative error number.
pub fn write_all(descriptor: u32, data: &[u8]) -> Result<(), isize> {
    let mut done = 0;
    while done < data.len() {
        let n = linux::write(descriptor, &data[done..]);
        if n == -4 {
            // Interrupted by a signal before anything was written.
            continue;
        }
        if n <= 0 {
            return Err(if n == 0 { -32 } else { n });
        }
        done += n as usize;
    }
    Ok(())
}

/// What one read gives: the number of bytes, 0 at the end, or Linux's negative error number.
pub fn read(descriptor: u32, buffer: &mut [u8]) -> isize {
    loop {
        let n = linux::read(descriptor, buffer);
        if n != -4 {
            return n;
        }
    }
}

/// Waits until the descriptor has something to read or `ms` milliseconds pass (poll(2)): whether it has. A signal
/// that ends the wait early counts as nothing to read.
pub fn readable(descriptor: u32, ms: u32) -> bool {
    let d = descriptor.to_le_bytes();
    // struct pollfd: int fd, short events (POLLIN, 1), short revents (0).
    let mut entry = [d[0], d[1], d[2], d[3], 1, 0, 0, 0];
    linux::poll(&mut entry, 1, ms) > 0
}

/// Waits until `a` or `b` has something to read, or `ms` milliseconds pass (poll(2)): whether each has.
pub fn readable_either(a: u32, b: u32, ms: u32) -> (bool, bool) {
    let x = a.to_le_bytes();
    let y = b.to_le_bytes();
    // Two struct pollfd, each asking for POLLIN; revents is the last two bytes of each.
    let mut entries = [x[0], x[1], x[2], x[3], 1, 0, 0, 0, y[0], y[1], y[2], y[3], 1, 0, 0, 0];
    if linux::poll(&mut entries, 2, ms) <= 0 {
        return (false, false);
    }
    (entries[6] != 0, entries[14] != 0)
}

/// An eventfd(2) that does not block: a counter that one thread adds to and another waits for with poll.
pub fn counter() -> Result<u32, isize> {
    // EFD_CLOEXEC 0o2000000, EFD_NONBLOCK 0o4000.
    let made = linux::eventfd2(0, 0o2000000 | 0o4000);
    if made < 0 {
        return Err(made);
    }
    Ok(made as u32)
}

/// Adds 1 to an eventfd, which wakes whoever polls it.
pub fn bump(counter: u32) {
    let one = 1u64.to_le_bytes();
    let _ = linux::write(counter, &one);
}

/// Sets an eventfd back to 0 (a read gives its value and clears it).
pub fn drain(counter: u32) {
    let mut value = [0u8; 8];
    let _ = read(counter, &mut value);
}
