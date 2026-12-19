// Copyright 2026 olivetty (https://github.com/olivetty)
// SPDX-License-Identifier: AGPL-3.0-only

//! One GET over HTTP/2 (RFC 9113), sent as Chrome 159 sends it.
//!
//! The connection opens as Chrome's does, measured on 2026-12-19 with tls.peet.ws (docs/CHROME.md): the
//! preface, a SETTINGS frame of HEADER_TABLE_SIZE 65536, ENABLE_PUSH 0, INITIAL_WINDOW_SIZE 6291456 and
//! MAX_HEADER_LIST_SIZE 262144, a WINDOW_UPDATE of 15663105 on the connection, then one HEADERS frame on stream 1 with
//! END_STREAM, END_HEADERS and PRIORITY (exclusive, on stream 0, weight 256), the pseudo-headers in the order :method,
//! :authority, :scheme, :path. Its Akamai fingerprint is then Chrome's: `1:65536;2:0;4:6291456;6:262144|15663105|0|
//! m,a,s,p`.
//!
//! Sources: RFC 9113 (frames 4 and 6, flow control 5.2 and 6.9, errors 5.4 and 7), RFC 7541 (HPACK, in hpack.rs),
//! RFC 9218 (the priority header), lwthiker's "HTTP/2 fingerprinting" (2022) for what fingerprinters read, and
//! Chrome 159's own frames as tls.peet.ws printed them.

use crate::hpack;
use crate::tls::Tls;

const PREFACE: &[u8] = b"PRI * HTTP/2.0\r\n\r\nSM\r\n\r\n";
/// What lector tells the server it accepts, as Chrome does.
const HEADER_TABLE_SIZE: usize = 65536;
const INITIAL_WINDOW_SIZE: usize = 6291456;
const CONNECTION_WINDOW_INCREMENT: usize = 15663105;
/// The largest frame lector takes: the default SETTINGS_MAX_FRAME_SIZE, which it does not raise.
const MAX_FRAME: usize = 16384;
/// Frames that carry nothing for the answer (SETTINGS, PING, WINDOW_UPDATE, unknown types, other streams) a server
/// may send before lector gives up: a guard against floods (CVE-2019-9512 and its kind).
const MAX_IDLE_FRAMES: usize = 10000;

const DATA: u8 = 0;
const HEADERS: u8 = 1;
const RST_STREAM: u8 = 3;
const SETTINGS: u8 = 4;
const PUSH_PROMISE: u8 = 5;
const PING: u8 = 6;
const GOAWAY: u8 = 7;
const WINDOW_UPDATE: u8 = 8;
const CONTINUATION: u8 = 9;

const END_STREAM: u8 = 0x1;
const ACK: u8 = 0x1;
const END_HEADERS: u8 = 0x4;
const PADDED: u8 = 0x8;
const PRIORITY: u8 = 0x20;

/// The answer to the request: its status, its headers and its body as it came (not yet unpacked).
pub struct Answer {
    pub status: u16,
    pub headers: Vec<(Vec<u8>, Vec<u8>)>,
    pub body: Vec<u8>,
}

fn frame(kind: u8, flags: u8, stream: u32, payload: &[u8]) -> Vec<u8> {
    let n = payload.len();
    let mut f = vec![
        ((n >> 16) & 0xff) as u8,
        ((n >> 8) & 0xff) as u8,
        (n & 0xff) as u8,
        kind,
        flags,
        ((stream >> 24) & 0x7f) as u8,
        ((stream >> 16) & 0xff) as u8,
        ((stream >> 8) & 0xff) as u8,
        (stream & 0xff) as u8,
    ];
    f.extend_from_slice(payload);
    f
}

fn u32_at(b: &[u8], at: usize) -> u32 {
    ((b[at] as u32) << 24) | ((b[at + 1] as u32) << 16) | ((b[at + 2] as u32) << 8) | (b[at + 3] as u32)
}

fn window_update(stream: u32, increment: usize) -> Vec<u8> {
    let i = increment as u32;
    frame(WINDOW_UPDATE, 0, stream, &[((i >> 24) & 0x7f) as u8, ((i >> 16) & 0xff) as u8, ((i >> 8) & 0xff) as u8, (i & 0xff) as u8])
}

/// The first bytes lector sends on a new connection: the preface, SETTINGS and WINDOW_UPDATE.
pub fn opening() -> Vec<u8> {
    let mut out = PREFACE.to_vec();
    let settings: [(u16, u32); 4] = [(1, HEADER_TABLE_SIZE as u32), (2, 0), (4, INITIAL_WINDOW_SIZE as u32), (6, 262144)];
    let mut payload = Vec::new();
    let mut i = 0;
    while i < settings.len() {
        let (id, v) = settings[i];
        payload.extend_from_slice(&[(id >> 8) as u8, (id & 0xff) as u8, (v >> 24) as u8, ((v >> 16) & 0xff) as u8, ((v >> 8) & 0xff) as u8, (v & 0xff) as u8]);
        i += 1;
    }
    out.extend_from_slice(&frame(SETTINGS, 0, 0, &payload));
    out.extend_from_slice(&window_update(0, CONNECTION_WINDOW_INCREMENT));
    out
}

/// The HEADERS frame of a GET on stream 1: `headers` are the regular ones, in Chrome's order and in lower case.
pub fn request(authority: &[u8], path: &[u8], headers: &[(Vec<u8>, Vec<u8>)]) -> Vec<u8> {
    let mut all: Vec<(Vec<u8>, Vec<u8>)> = vec![
        (b":method".to_vec(), b"GET".to_vec()),
        (b":authority".to_vec(), authority.to_vec()),
        (b":scheme".to_vec(), b"https".to_vec()),
        (b":path".to_vec(), path.to_vec()),
    ];
    let mut i = 0;
    while i < headers.len() {
        all.push((headers[i].0.clone(), headers[i].1.clone()));
        i += 1;
    }
    let mut encoder = hpack::Encoder::new();
    let block = encoder.encode(&all);
    // Exclusive dependency on stream 0, weight 256 (sent as 255), as Chrome sends it.
    let mut payload = vec![0x80u8, 0, 0, 0, 255];
    payload.extend_from_slice(&block);
    frame(HEADERS, END_STREAM | END_HEADERS | PRIORITY, 1, &payload)
}

fn error_name(code: u32) -> &'static str {
    match code {
        0 => "NO_ERROR",
        1 => "PROTOCOL_ERROR",
        2 => "INTERNAL_ERROR",
        3 => "FLOW_CONTROL_ERROR",
        4 => "SETTINGS_TIMEOUT",
        5 => "STREAM_CLOSED",
        6 => "FRAME_SIZE_ERROR",
        7 => "REFUSED_STREAM",
        8 => "CANCEL",
        9 => "COMPRESSION_ERROR",
        10 => "CONNECT_ERROR",
        11 => "ENHANCE_YOUR_CALM",
        12 => "INADEQUATE_SECURITY",
        13 => "HTTP_1_1_REQUIRED",
        _ => "an unknown error",
    }
}

/// Checks a decoded header list of an answer (RFC 9113, 8.2 and 8.3): names in lower case and without control
/// characters, pseudo-headers before the others, and none but one :status, which trailers (`answer` false) lack.
fn well_formed(fields: &[(Vec<u8>, Vec<u8>)], answer: bool) -> Result<(), String> {
    let mut statuses = 0;
    let mut regular = false;
    let mut i = 0;
    while i < fields.len() {
        let name = &fields[i].0;
        if name.is_empty() {
            return Err(String::from("the server sent an HTTP/2 header with no name"));
        }
        let mut k = 0;
        while k < name.len() {
            let c = name[k];
            if (c >= b'A' && c <= b'Z') || c <= 0x20 || c >= 0x7f || (c == b':' && k > 0) {
                return Err(String::from("the server sent an HTTP/2 header name that is not lower case or not a token"));
            }
            k += 1;
        }
        if name[0] == b':' {
            if regular || !answer || name != b":status" {
                return Err(String::from("the server sent a misplaced or unknown HTTP/2 pseudo-header"));
            }
            statuses += 1;
        } else {
            regular = true;
        }
        i += 1;
    }
    if answer && statuses != 1 {
        return Err(String::from("the server's HTTP/2 answer has no single :status"));
    }
    Ok(())
}

/// The payload of a DATA or HEADERS frame without its padding (6.1, 6.2).
fn unpadded(payload: &[u8], flags: u8) -> Result<&[u8], String> {
    if flags & PADDED == 0 {
        return Ok(payload);
    }
    if payload.is_empty() || payload[0] as usize + 1 > payload.len() {
        return Err(String::from("the server sent an HTTP/2 frame whose padding is longer than the frame"));
    }
    Ok(&payload[1..payload.len() - payload[0] as usize])
}

/// Reads the server's frames, answering SETTINGS and PING and opening the flow-control windows again, until stream 1
/// ends. `limit` caps the body.
pub fn answer(t: &mut Tls, limit: usize) -> Result<Answer, String> {
    let mut decoder = hpack::Decoder::new(HEADER_TABLE_SIZE);
    let mut buffer: Vec<u8> = Vec::new();
    let mut pos = 0;
    let mut status: u16 = 0;
    let mut headers: Vec<(Vec<u8>, Vec<u8>)> = Vec::new();
    let mut body: Vec<u8> = Vec::new();
    // A header block being gathered from HEADERS and CONTINUATION frames, and whether END_STREAM came with it.
    let mut block: Vec<u8> = Vec::new();
    let mut in_block = false;
    let mut block_ends_stream = false;
    // Flow control (5.2, 6.9): what the server may still send, and what lector has taken since its last update.
    let mut stream_window: i64 = INITIAL_WINDOW_SIZE as i64;
    let mut connection_window: i64 = (65535 + CONNECTION_WINDOW_INCREMENT) as i64;
    let mut stream_taken: usize = 0;
    let mut connection_taken: usize = 0;
    let mut idle = 0;
    let mut settings_seen = false;
    loop {
        // One frame: its 9-byte header, then its payload.
        while buffer.len() - pos < 9 {
            if pos > 0 {
                buffer = buffer[pos..].to_vec();
                pos = 0;
            }
            match t.read_some()? {
                Some(data) => buffer.extend_from_slice(&data),
                None => return Err(String::from("the server closed the HTTP/2 connection before its answer ended")),
            }
        }
        let n = ((buffer[pos] as usize) << 16) | ((buffer[pos + 1] as usize) << 8) | (buffer[pos + 2] as usize);
        let kind = buffer[pos + 3];
        let flags = buffer[pos + 4];
        let stream = u32_at(&buffer, pos + 5) & 0x7fff_ffff;
        if n > MAX_FRAME {
            return Err(format!("the server sent an HTTP/2 frame of {} bytes, above the {} it may send", n, MAX_FRAME));
        }
        while buffer.len() - pos < 9 + n {
            if pos > 0 {
                buffer = buffer[pos..].to_vec();
                pos = 0;
            }
            match t.read_some()? {
                Some(data) => buffer.extend_from_slice(&data),
                None => return Err(String::from("the server closed the HTTP/2 connection in the middle of a frame")),
            }
        }
        let payload = buffer[pos + 9..pos + 9 + n].to_vec();
        pos += 9 + n;
        if !settings_seen && kind != SETTINGS {
            return Err(String::from("the server did not open with SETTINGS: it may not speak HTTP/2"));
        }
        // Between HEADERS and its last CONTINUATION nothing else may come (6.10).
        if in_block && (kind != CONTINUATION || stream != 1) {
            return Err(String::from("the server broke an HTTP/2 header block with another frame"));
        }
        if kind == SETTINGS {
            if stream != 0 || n % 6 != 0 || (flags & ACK != 0 && n != 0) {
                return Err(String::from("the server sent a malformed HTTP/2 SETTINGS frame"));
            }
            if flags & ACK == 0 {
                settings_seen = true;
                let mut i = 0;
                while i < n {
                    let id = ((payload[i] as u16) << 8) | payload[i + 1] as u16;
                    let v = u32_at(&payload, i + 2);
                    if (id == 2 && v > 1) || (id == 4 && v > 0x7fff_ffff) || (id == 5 && (v < 16384 || v > 16_777_215)) {
                        return Err(String::from("the server sent an HTTP/2 setting out of range"));
                    }
                    i += 6;
                }
                t.write_all(&frame(SETTINGS, ACK, 0, &[]))?;
            }
            idle += 1;
        } else if kind == PING {
            if stream != 0 || n != 8 {
                return Err(String::from("the server sent a malformed HTTP/2 PING"));
            }
            if flags & ACK == 0 {
                t.write_all(&frame(PING, ACK, 0, &payload))?;
            }
            idle += 1;
        } else if kind == WINDOW_UPDATE {
            if n != 4 {
                return Err(String::from("the server sent a malformed HTTP/2 WINDOW_UPDATE"));
            }
            idle += 1;
        } else if kind == GOAWAY {
            if stream != 0 || n < 8 {
                return Err(String::from("the server sent a malformed HTTP/2 GOAWAY"));
            }
            let last = u32_at(&payload, 0) & 0x7fff_ffff;
            let code = u32_at(&payload, 4);
            if last < 1 {
                return Err(format!("the server closed the HTTP/2 connection without answering ({})", error_name(code)));
            }
            idle += 1;
        } else if kind == RST_STREAM {
            if n != 4 {
                return Err(String::from("the server sent a malformed HTTP/2 RST_STREAM"));
            }
            if stream == 1 {
                return Err(format!("the server reset the HTTP/2 request ({})", error_name(u32_at(&payload, 0))));
            }
            idle += 1;
        } else if kind == PUSH_PROMISE {
            return Err(String::from("the server pushed over HTTP/2, which lector turned off"));
        } else if kind == HEADERS || kind == CONTINUATION {
            if stream != 1 {
                return Err(String::from("the server sent HTTP/2 headers on a stream lector did not open"));
            }
            if kind == HEADERS {
                if in_block {
                    return Err(String::from("the server started an HTTP/2 header block inside another"));
                }
                let mut fragment = unpadded(&payload, flags)?;
                if flags & PRIORITY != 0 {
                    if fragment.len() < 5 {
                        return Err(String::from("the server sent a malformed HTTP/2 HEADERS frame"));
                    }
                    fragment = &fragment[5..];
                }
                block = fragment.to_vec();
                block_ends_stream = flags & END_STREAM != 0;
            } else {
                if !in_block {
                    return Err(String::from("the server sent an HTTP/2 CONTINUATION after no HEADERS"));
                }
                if block.len() + payload.len() > 262144 {
                    return Err(String::from("the server's HTTP/2 header block is larger than lector takes"));
                }
                block.extend_from_slice(&payload);
            }
            in_block = flags & END_HEADERS == 0;
            if !in_block {
                let fields = match decoder.decode(&block) {
                    Ok(f) => f,
                    // The table may be half updated: the connection cannot go on (COMPRESSION_ERROR, 4.3).
                    Err(e) => return Err(format!("the server's HTTP/2 header block cannot be read: {}", e)),
                };
                block = Vec::new();
                well_formed(&fields, status == 0 || status < 200)?;
                if status == 0 || (status >= 100 && status < 200) {
                    // The answer's headers; an interim 1xx answer (103 Early Hints) is passed over.
                    let mut code: u16 = 0;
                    let mut i = 0;
                    while i < fields.len() {
                        if fields[i].0 == b":status" && fields[i].1.len() == 3 {
                            let v = &fields[i].1;
                            let mut k = 0;
                            while k < 3 && v[k] >= b'0' && v[k] <= b'9' {
                                code = code * 10 + (v[k] - b'0') as u16;
                                k += 1;
                            }
                            if k != 3 {
                                code = 0;
                            }
                        }
                        i += 1;
                    }
                    if code < 100 {
                        return Err(String::from("the server's HTTP/2 answer has no valid :status"));
                    }
                    status = code;
                    headers = fields;
                }
                // Headers after the body are trailers: decoded above to keep the table in step, then dropped.
                if block_ends_stream {
                    if status < 200 {
                        return Err(String::from("the server ended its HTTP/2 answer after an interim status"));
                    }
                    return Ok(Answer { status, headers, body });
                }
            }
        } else if kind == DATA {
            if stream != 1 {
                return Err(String::from("the server sent HTTP/2 data on a stream lector did not open"));
            }
            if status < 200 {
                return Err(String::from("the server sent HTTP/2 data before its headers"));
            }
            stream_window -= n as i64;
            connection_window -= n as i64;
            if stream_window < 0 || connection_window < 0 {
                return Err(String::from("the server sent more HTTP/2 data than lector's window allows"));
            }
            let data = unpadded(&payload, flags)?;
            if body.len() + data.len() > limit {
                return Err(format!("the page is larger than {} bytes", limit));
            }
            body.extend_from_slice(data);
            if flags & END_STREAM != 0 {
                return Ok(Answer { status, headers, body });
            }
            // Open the windows again once half is used, as Chrome does.
            stream_taken += n;
            connection_taken += n;
            if connection_taken >= (65535 + CONNECTION_WINDOW_INCREMENT) / 2 {
                t.write_all(&window_update(0, connection_taken))?;
                connection_window += connection_taken as i64;
                connection_taken = 0;
            }
            if stream_taken >= INITIAL_WINDOW_SIZE / 2 {
                t.write_all(&window_update(1, stream_taken))?;
                stream_window += stream_taken as i64;
                stream_taken = 0;
            }
        } else {
            // Unknown frame types are passed over (4.1).
            idle += 1;
        }
        if idle > MAX_IDLE_FRAMES {
            return Err(String::from("the server sent too many HTTP/2 frames that carry nothing"));
        }
    }
}

/// For `lector --fuzz h2 FILE`: the header block decoder on any bytes.
pub fn exercise(data: &[u8]) {
    let mut decoder = hpack::Decoder::new(HEADER_TABLE_SIZE);
    let _ = decoder.decode(data);
    let _ = unpadded(data, PADDED);
}
