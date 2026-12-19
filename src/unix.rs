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
