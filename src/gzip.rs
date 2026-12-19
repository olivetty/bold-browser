// Copyright 2026 olivetty (https://github.com/olivetty)
// SPDX-License-Identifier: AGPL-3.0-only

//! Bodies sent with `Content-Encoding: gzip` (RFC 1952) or `deflate` (RFC 1950 zlib, or the bare DEFLATE some servers
//! send instead). The DEFLATE decoding itself is Rattle's verified zlib (rattle/examples/zlib/inflate), whose
//! contract says it decodes exactly as a reference decoder written from RFC 1951 does. This file reads the wrappers
//! around it and checks gzip's CRC-32 and length. Output stops at LIMIT bytes, so a small body cannot unpack into an
//! unbounded one.

const LIMIT: usize = 256 << 20;

/// The DEFLATE stream that starts at `start`, unpacked into at most `size` bytes first, then into larger buffers up to
/// `most`: what it unpacks to, and where it ends.
fn inflate(data: &[u8], start: usize, size: usize, most: usize) -> Result<(Vec<u8>, usize), String> {
    if start > data.len() {
        return Err(String::from("the compressed body is cut short"));
    }
    let input = &data[start..];
    let mut size = if size < 64 { 64 } else { size };
    loop {
        let mut out = vec![0u8; size];
        match inflate::inflate(input, &mut out) {
            Ok((written, used)) => {
                out.truncate(written);
                return Ok((out, start + used));
            }
            Err(common::Error::TooSmall) if size < most => {
                size = if size > most / 4 { most } else { size * 4 };
            }
            Err(_) => return Err(String::from("the compressed body is not valid DEFLATE, or unpacks to too much")),
        }
    }
}

fn crc32(data: &[u8]) -> u32 {
    let mut table = [0u32; 256];
    let mut n = 0;
    while n < 256 {
        let mut c = n as u32;
        let mut k = 0;
        while k < 8 {
            c = if c & 1 == 1 { 0xedb88320 ^ (c >> 1) } else { c >> 1 };
            k += 1;
        }
        table[n] = c;
        n += 1;
    }
    let mut crc = 0xffffffffu32;
    let mut i = 0;
    while i < data.len() {
        crc = table[((crc ^ data[i] as u32) & 0xff) as usize] ^ (crc >> 8);
        i += 1;
    }
    crc ^ 0xffffffff
}

fn le32(data: &[u8], at: usize) -> u32 {
    (data[at] as u32) | ((data[at + 1] as u32) << 8) | ((data[at + 2] as u32) << 16) | ((data[at + 3] as u32) << 24)
}

/// A gzip body (RFC 1952): its members one after the other, each checked by its CRC-32 and length.
pub fn gunzip(data: &[u8]) -> Result<Vec<u8>, String> {
    let mut out = Vec::new();
    let mut p = 0;
    while p < data.len() {
        if data.len() - p < 18 || data[p] != 0x1f || data[p + 1] != 0x8b || data[p + 2] != 8 {
            if p > 0 {
                break; // Some servers pad the end with zeros.
            }
            return Err(String::from("the body is not gzip, though the server said so"));
        }
        let flags = data[p + 3];
        let mut q = p + 10;
        if flags & 4 != 0 {
            if q + 2 > data.len() {
                return Err(String::from("the gzip header is cut short"));
            }
            q += 2 + ((data[q] as usize) | ((data[q + 1] as usize) << 8));
        }
        let mut z = 0;
        while z < 2 {
            // The file name (8), then the comment (16), each ending in a zero byte.
            if flags & (8 << z) != 0 {
                while q < data.len() && data[q] != 0 {
                    q += 1;
                }
                q += 1;
            }
            z += 1;
        }
        if flags & 2 != 0 {
            q += 2;
        }
        if q > data.len() {
            return Err(String::from("the gzip header is cut short"));
        }
        // The last 4 bytes give the unpacked size (of the last member, mod 2^32): a first guess for the buffer.
        let n = data.len();
        let guess = le32(data, n - 4) as usize;
        let (member, end) = inflate(data, q, if guess <= LIMIT { guess } else { LIMIT }, LIMIT)?;
        if end + 8 > data.len() {
            return Err(String::from("the gzip body is cut short"));
        }
        if le32(data, end) != crc32(&member) || le32(data, end + 4) != (member.len() & 0xffffffff) as u32 {
            return Err(String::from("the gzip body does not match its checksum"));
        }
        out.extend_from_slice(&member);
        if out.len() > LIMIT {
            return Err(String::from("the compressed body unpacks to more than 256 MB"));
        }
        p = end + 8;
    }
    Ok(out)
}

/// A `deflate` body: RFC 1950 zlib as the standard says, or the bare DEFLATE some servers send instead.
pub fn undeflate(data: &[u8]) -> Result<Vec<u8>, String> {
    let guess = data.len() * 8;
    let most = 64 << 20;
    if data.len() >= 2 && data[0] & 0x0f == 8 && ((data[0] as u32) * 256 + data[1] as u32) % 31 == 0 {
        if let Ok((out, _)) = inflate(data, 2, guess, most) {
            return Ok(out);
        }
    }
    Ok(inflate(data, 0, guess, most)?.0)
}
