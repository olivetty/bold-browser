// Copyright 2026 olivetty (https://github.com/olivetty)
// SPDX-License-Identifier: MIT

//! Reading the cookie that lets this user's programs open windows, from an Xauthority file.

use std::io::Read;

use super::*;

/// One counted field of an Xauthority entry: where it is, and where the next one starts.
fn field(data: &[u8], p: usize) -> Option<(usize, usize, usize)> {
    if p + 2 > data.len() {
        return None;
    }
    let n = be16(data, p);
    if p + 2 + n > data.len() {
        return None;
    }
    Some((p + 2, p + 2 + n, p + 2 + n))
}

/// The MIT-MAGIC-COOKIE-1 for display `number` in an Xauthority file.
fn find_cookie(data: &[u8], number: &[u8]) -> Option<Vec<u8>> {
    let mut p = 0;
    while p + 2 <= data.len() {
        p += 2;
        let (_, _, next) = field(data, p)?;
        let (ns, ne, next) = field(data, next)?;
        let (ms, me, next) = field(data, next)?;
        let (ds, de, next) = field(data, next)?;
        p = next;
        let name = &data[ms..me];
        let display = &data[ns..ne];
        if name == b"MIT-MAGIC-COOKIE-1" && (display.is_empty() || display == number) {
            return Some(data[ds..de].to_vec());
        }
    }
    None
}

/// The cookie that lets this user's programs open windows, from the file that XAUTHORITY names.
pub(crate) fn cookie(number: &[u8]) -> Option<Vec<u8>> {
    let path = match std::env::var("XAUTHORITY") {
        Ok(p) => p,
        Err(_) => match std::env::var("HOME") {
            Ok(h) => format!("{}/.Xauthority", h),
            Err(_) => return None,
        },
    };
    let mut file = match std::fs::File::open(path.as_str()) {
        Ok(f) => f,
        Err(_) => return None,
    };
    let mut data = Vec::new();
    if file.read_to_end(&mut data).is_err() {
        return None;
    }
    find_cookie(&data, number)
}
