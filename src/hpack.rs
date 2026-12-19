// Copyright 2026 olivetty (https://github.com/olivetty)
// SPDX-License-Identifier: AGPL-3.0-only

//! HPACK, the header compression of HTTP/2 (RFC 7541): a decoder for the header blocks a server sends, and an
//! encoder that writes request headers as Chrome does.
//!
//! Sources followed:
//! - RFC 7541, HPACK (https://www.rfc-editor.org/rfc/rfc7541.txt): section 2.3 and 4 (the static and dynamic
//!   tables, entry size, eviction, size updates), 5.1 (integers), 5.2 (strings, Huffman padding and EOS), 6 (the
//!   representations). The static table below is Appendix A and the Huffman code Appendix B, both extracted from the
//!   RFC's text by a script that checked each code's bits against its hex value. The examples of Appendix C (C.2 to
//!   C.6) are the first tests.
//! - RFC 9113, HTTP/2 (https://www.rfc-editor.org/rfc/rfc9113.txt): 4.3.1 (a block that follows a reduction of
//!   SETTINGS_HEADER_TABLE_SIZE must open with a size update), 6.5.2 (a header list is counted as names, values and
//!   32 octets for each field), 8.2.3 (a cookie may be split into crumbs), 8.3 (pseudo-header fields come first).
//! - Chrome's HPACK encoder, in quiche (https://github.com/google/quiche, quiche/http2/hpack/hpack_encoder.cc,
//!   hpack_header_table.cc, hpack_static_table.cc): pseudo-header fields first, cookies split into crumbs, a field
//!   that is in a table whole is sent as its index (the static table first, then the newest dynamic entry), any other
//!   field is a literal with incremental indexing, except a pseudo-header other than `:authority` and a field with an
//!   empty name, which are literals without indexing; the name is an index when a table has it (the lowest static
//!   index, else the newest dynamic one); a string is Huffman-coded only when that is shorter; and after a change of
//!   the peer's SETTINGS_HEADER_TABLE_SIZE the next block opens with a size update, preceded by one to the smallest
//!   size seen meanwhile if that was lower.
//! - The stories of https://github.com/http2jp/hpack-test-case (header blocks encoded by go-hpack, nghttp2,
//!   python-hpack, node-http2, haskell-http2 and swift-nio), which this decoder reads back to the same headers.
//!
//! The canonical Huffman decoding is the one RFC 1951 3.2.2 describes for DEFLATE: Appendix B's code is canonical
//! (the codes of each length rise by one in symbol order, and the first code of length L + 1 is the code after the
//! last of length L, doubled) and complete (every string of 30 bits starts with a code), which the same script checked.
//!
//! Every malformed block is an `Err`: an index of 0 or past the tables, an integer that is cut short or above
//! 2^32 - 1 (or longer than 5 continuation octets), a string longer than what is left, a Huffman string holding EOS
//! or padded with more than 7 bits or with bits other than ones, a size update above the decoder's maximum or after a
//! field, a missing size update after a reduction, and a header list above 256 KiB. Every loop moves forward through
//! the block or through a table, so decoding ends; no index is used before its bound is checked.

use std::collections::VecDeque;

/// The most that a decoded header list may weigh, counted as SETTINGS_MAX_HEADER_LIST_SIZE counts it.
const LIST_LIMIT: usize = 256 << 10;

/// What an entry costs in a table beyond its name and value (RFC 7541 4.1).
const ENTRY_OVERHEAD: usize = 32;

/// The size of a dynamic table before any SETTINGS (RFC 9113 6.5.2).
const DEFAULT_TABLE: usize = 4096;

/// The largest integer a block may hold: no real index, length or size comes near it.
const INT_LIMIT: u64 = 0xffff_ffff;

/// A dynamic table (RFC 7541 2.3.2 and 4): the newest entry first.
struct Table {
    entries: VecDeque<(Vec<u8>, Vec<u8>)>,
    size: usize,
    limit: usize,
}

impl Table {
    fn new(limit: usize) -> Table {
        Table { entries: VecDeque::new(), size: 0, limit }
    }

    fn evict_to(&mut self, limit: usize) {
        while self.size > limit {
            match self.entries.pop_back() {
                Some((name, value)) => {
                    let cost = entry_size(&name, &value);
                    self.size = if self.size > cost { self.size - cost } else { 0 };
                }
                None => {
                    self.size = 0;
                }
            }
        }
    }

    fn set_limit(&mut self, limit: usize) {
        self.limit = limit;
        self.evict_to(limit);
    }

    /// Adds an entry, evicting the oldest ones to make room. An entry larger than the table empties it (4.4).
    fn add(&mut self, name: Vec<u8>, value: Vec<u8>) {
        let cost = entry_size(&name, &value);
        if cost > self.limit {
            self.entries.clear();
            self.size = 0;
            return;
        }
        self.evict_to(self.limit - cost);
        self.entries.push_front((name, value));
        self.size += cost;
    }

    /// The field at `index` of the static and dynamic tables together (2.3.3), or None.
    fn field(&self, index: usize) -> Option<(Vec<u8>, Vec<u8>)> {
        if index == 0 {
            return None;
        }
        if index <= STATIC_NAMES.len() {
            return Some((STATIC_NAMES[index - 1].to_vec(), STATIC_VALUES[index - 1].to_vec()));
        }
        match self.entries.get(index - STATIC_NAMES.len() - 1) {
            Some(entry) => Some((entry.0.clone(), entry.1.clone())),
            None => None,
        }
    }

    fn name(&self, index: usize) -> Option<Vec<u8>> {
        if index == 0 {
            return None;
        }
        if index <= STATIC_NAMES.len() {
            return Some(STATIC_NAMES[index - 1].to_vec());
        }
        match self.entries.get(index - STATIC_NAMES.len() - 1) {
            Some(entry) => Some(entry.0.clone()),
            None => None,
        }
    }

    /// The index of a field equal to (`name`, `value`): the static one first, then the newest dynamic one; 0 if none.
    fn find(&self, name: &[u8], value: &[u8]) -> usize {
        let mut i = 0;
        while i < STATIC_NAMES.len() {
            if STATIC_NAMES[i] == name && STATIC_VALUES[i] == value {
                return i + 1;
            }
            i += 1;
        }
        let mut j = 0;
        while j < self.entries.len() {
            if let Some(entry) = self.entries.get(j) {
                if entry.0.as_slice() == name && entry.1.as_slice() == value {
                    return STATIC_NAMES.len() + 1 + j;
                }
            }
            j += 1;
        }
        0
    }

    /// The index of a field named `name`: the lowest static one first, then the newest dynamic one; 0 if none.
    fn find_name(&self, name: &[u8]) -> usize {
        let mut i = 0;
        while i < STATIC_NAMES.len() {
            if STATIC_NAMES[i] == name {
                return i + 1;
            }
            i += 1;
        }
        let mut j = 0;
        while j < self.entries.len() {
            if let Some(entry) = self.entries.get(j) {
                if entry.0.as_slice() == name {
                    return STATIC_NAMES.len() + 1 + j;
                }
            }
            j += 1;
        }
        0
    }
}

fn entry_size(name: &[u8], value: &[u8]) -> usize {
    name.len() + value.len() + ENTRY_OVERHEAD
}

/// Decodes the header blocks of one connection, in order: they share a dynamic table.
pub struct Decoder {
    table: Table,
    /// The SETTINGS_HEADER_TABLE_SIZE that this side announced: no size update may exceed it.
    max_table: usize,
    /// That setting fell below the table's size, so the next block has to open with a size update.
    must_update: bool,
}

impl Decoder {
    /// A decoder whose peer may use a dynamic table of up to `max_table` octets, the SETTINGS_HEADER_TABLE_SIZE
    /// announced (4096 if none was).
    pub fn new(max_table: usize) -> Decoder {
        Decoder { table: Table::new(max_table), max_table, must_update: false }
    }

    /// A new SETTINGS_HEADER_TABLE_SIZE, once the peer acknowledged it. If it is below the table's size, the next
    /// block must open with a size update to at most this (RFC 9113 4.3.1).
    pub fn set_max_table(&mut self, max_table: usize) {
        self.max_table = max_table;
        if max_table < self.table.limit {
            self.must_update = true;
        }
    }

    /// The octets that the dynamic table holds now, counted as RFC 7541 4.1 counts them.
    pub fn table_size(&self) -> usize {
        self.table.size
    }

    /// The fields of one complete header block (the fragments of a HEADERS frame and its CONTINUATION frames, joined).
    /// After an `Err` the dynamic table may be half updated: the connection has to end (RFC 9113 4.3).
    pub fn decode(&mut self, block: &[u8]) -> Result<Vec<(Vec<u8>, Vec<u8>)>, String> {
        let mut out: Vec<(Vec<u8>, Vec<u8>)> = Vec::new();
        let mut weight: usize = 0;
        let mut pos: usize = 0;
        let mut fields = false;
        while pos < block.len() {
            let first = block[pos];
            if first & 0xe0 == 0x20 {
                // A dynamic table size update (6.3): only before the first field.
                if fields {
                    return Err(String::from("HPACK: a table size update after a field"));
                }
                let size = int(block, &mut pos, 5)?;
                if size > self.max_table {
                    return Err(String::from("HPACK: a table size update above the announced maximum"));
                }
                self.table.set_limit(size);
                self.must_update = false;
                continue;
            }
            if self.must_update {
                return Err(String::from("HPACK: the block does not open with the size update that is due"));
            }
            fields = true;
            let field = if first & 0x80 != 0 {
                // An indexed field (6.1).
                let index = int(block, &mut pos, 7)?;
                match self.table.field(index) {
                    Some(field) => field,
                    None => return Err(String::from("HPACK: an index past the tables")),
                }
            } else if first & 0x40 != 0 {
                // A literal with incremental indexing (6.2.1).
                let (name, value) = self.literal(block, &mut pos, 6)?;
                self.table.add(name.clone(), value.clone());
                (name, value)
            } else {
                // A literal without indexing (6.2.2) or never indexed (6.2.3): this side forwards nothing, so both
                // are read alike.
                self.literal(block, &mut pos, 4)?
            };
            weight += entry_size(&field.0, &field.1);
            if weight > LIST_LIMIT {
                return Err(String::from("HPACK: the header list is larger than 256 KiB"));
            }
            out.push(field);
        }
        if self.must_update {
            return Err(String::from("HPACK: the block does not open with the size update that is due"));
        }
        Ok(out)
    }

    /// A literal field whose name index has a `prefix`-bit prefix (6.2).
    fn literal(&self, block: &[u8], pos: &mut usize, prefix: u32) -> Result<(Vec<u8>, Vec<u8>), String> {
        let index = int(block, pos, prefix)?;
        let name = if index == 0 {
            string(block, pos)?
        } else {
            match self.table.name(index) {
                Some(name) => name,
                None => return Err(String::from("HPACK: a name index past the tables")),
            }
        };
        let value = string(block, pos)?;
        Ok((name, value))
    }
}

/// An integer with a `prefix`-bit prefix at `pos` (5.1), at most `INT_LIMIT`.
fn int(block: &[u8], pos: &mut usize, prefix: u32) -> Result<usize, String> {
    if *pos >= block.len() {
        return Err(String::from("HPACK: the block is cut short"));
    }
    let max: u64 = (1u64 << prefix) - 1;
    let mut value: u64 = (block[*pos] as u64) & max;
    *pos += 1;
    if value < max {
        return Ok(value as usize);
    }
    let mut shift: u32 = 0;
    loop {
        if *pos >= block.len() {
            return Err(String::from("HPACK: an integer is cut short"));
        }
        if shift > 28 {
            return Err(String::from("HPACK: an integer is too long"));
        }
        let byte = block[*pos];
        *pos += 1;
        value += ((byte & 0x7f) as u64) << shift;
        if value > INT_LIMIT {
            return Err(String::from("HPACK: an integer is too large"));
        }
        if byte & 0x80 == 0 {
            return Ok(value as usize);
        }
        shift += 7;
    }
}

/// A string literal at `pos` (5.2), Huffman-decoded if its first bit says so.
fn string(block: &[u8], pos: &mut usize) -> Result<Vec<u8>, String> {
    if *pos >= block.len() {
        return Err(String::from("HPACK: the block is cut short"));
    }
    let huffman = block[*pos] & 0x80 != 0;
    let len = int(block, pos, 7)?;
    if *pos > block.len() || len > block.len() - *pos {
        return Err(String::from("HPACK: a string runs past the block"));
    }
    let data = &block[*pos..*pos + len];
    *pos += len;
    if huffman {
        huffman_decode(data)
    } else {
        Ok(data.to_vec())
    }
}

/// Decodes Appendix B's canonical code one bit at a time.
fn huffman_decode(data: &[u8]) -> Result<Vec<u8>, String> {
    let mut out: Vec<u8> = Vec::with_capacity(data.len() + data.len() / 2);
    let mut code: u32 = 0;
    let mut len: usize = 0;
    let mut i = 0;
    while i < data.len() {
        let byte = data[i];
        let mut bit: u32 = 8;
        while bit > 0 {
            bit -= 1;
            code = (code << 1) | ((byte >> bit) & 1) as u32;
            len += 1;
            if len >= HUFFMAN_FIRST.len() {
                return Err(String::from("HPACK: a Huffman code longer than 30 bits"));
            }
            let first = HUFFMAN_FIRST[len];
            if code >= first && code - first < HUFFMAN_COUNT[len] {
                let k = HUFFMAN_OFFSET[len] as usize + (code - first) as usize;
                if k >= HUFFMAN_SYMBOLS.len() {
                    return Err(String::from("HPACK: a Huffman code past the table"));
                }
                let symbol = HUFFMAN_SYMBOLS[k];
                if symbol > 255 {
                    return Err(String::from("HPACK: a Huffman string holds EOS"));
                }
                out.push(symbol as u8);
                code = 0;
                len = 0;
            }
        }
        i += 1;
    }
    // What is left must be the start of EOS, all ones, and shorter than an octet (5.2).
    if len > 7 {
        return Err(String::from("HPACK: Huffman padding longer than 7 bits"));
    }
    if code != (1u32 << len) - 1 {
        return Err(String::from("HPACK: Huffman padding that is not the start of EOS"));
    }
    Ok(out)
}

/// Encodes the header blocks of one connection, in order, as Chrome does (see the sources above).
pub struct Encoder {
    table: Table,
    /// The peer's SETTINGS_HEADER_TABLE_SIZE, which is also this table's size.
    setting: usize,
    /// The smallest setting received since the last block, if it was below the one before.
    smallest: usize,
    /// A size update has to open the next block.
    pending: bool,
}

impl Encoder {
    pub fn new() -> Encoder {
        Encoder { table: Table::new(DEFAULT_TABLE), setting: DEFAULT_TABLE, smallest: usize::MAX, pending: false }
    }

    /// The peer's SETTINGS_HEADER_TABLE_SIZE, once acknowledged. As Chrome's ApplyHeaderTableSizeSetting does, a
    /// new value sizes the table at once and makes the next block open with a size update.
    pub fn set_table_size(&mut self, size: usize) {
        if size == self.setting {
            return;
        }
        if size < self.setting && size < self.smallest {
            self.smallest = size;
        }
        self.setting = size;
        self.table.set_limit(size);
        self.pending = true;
    }

    /// One header block for `headers`: pseudo-header fields first, then the others, each in its order, with each
    /// `cookie` split into crumbs. Names should be lowercase, as HTTP/2 requires; they are sent as given.
    pub fn encode(&mut self, headers: &[(Vec<u8>, Vec<u8>)]) -> Vec<u8> {
        let mut out: Vec<u8> = Vec::new();
        if self.pending {
            if self.smallest < self.setting {
                put_int(&mut out, 0x20, 5, self.smallest);
            }
            put_int(&mut out, 0x20, 5, self.setting);
            self.smallest = usize::MAX;
            self.pending = false;
        }
        let mut pass = 0;
        while pass < 2 {
            let mut i = 0;
            while i < headers.len() {
                let name = headers[i].0.as_slice();
                let value = headers[i].1.as_slice();
                let pseudo = !name.is_empty() && name[0] == b':';
                if pseudo == (pass == 0) {
                    if name == b"cookie" {
                        self.crumbs(&mut out, name, value);
                    } else {
                        self.field(&mut out, name, value);
                    }
                }
                i += 1;
            }
            pass += 1;
        }
        out
    }

    /// A cookie as crumbs, split as Chrome's CookieToCrumbs does: spaces and tabs trimmed at both ends, a split at
    /// each `;`, and one space after it skipped.
    fn crumbs(&mut self, out: &mut Vec<u8>, name: &[u8], value: &[u8]) {
        let mut start = 0;
        let mut end = value.len();
        while start < end && (value[start] == b' ' || value[start] == b'\t') {
            start += 1;
        }
        while end > start && (value[end - 1] == b' ' || value[end - 1] == b'\t') {
            end -= 1;
        }
        let mut pos = start;
        loop {
            let mut semi = pos;
            while semi < end && value[semi] != b';' {
                semi += 1;
            }
            self.field(out, name, &value[pos..semi]);
            if semi >= end {
                return;
            }
            pos = semi + 1;
            if pos < end && value[pos] == b' ' {
                pos += 1;
            }
        }
    }

    fn field(&mut self, out: &mut Vec<u8>, name: &[u8], value: &[u8]) {
        let index = self.table.find(name, value);
        if index != 0 {
            put_int(out, 0x80, 7, index);
            return;
        }
        let name_index = self.table.find_name(name);
        let indexing = !name.is_empty() && (name[0] != b':' || name == b":authority");
        if indexing {
            put_int(out, 0x40, 6, name_index);
        } else {
            put_int(out, 0x00, 4, name_index);
        }
        if name_index == 0 {
            put_string(out, name);
        }
        put_string(out, value);
        if indexing {
            self.table.add(name.to_vec(), value.to_vec());
        }
    }
}

/// `value` with a `prefix`-bit prefix, the bits above it set to `first` (5.1).
fn put_int(out: &mut Vec<u8>, first: u8, prefix: u32, value: usize) {
    let max: usize = (1usize << prefix) - 1;
    if value < max {
        out.push(first | value as u8);
        return;
    }
    out.push(first | max as u8);
    let mut rest = value - max;
    while rest >= 0x80 {
        out.push((rest & 0x7f) as u8 | 0x80);
        rest >>= 7;
    }
    out.push(rest as u8);
}

/// A string literal, Huffman-coded only when that is shorter (5.2).
fn put_string(out: &mut Vec<u8>, data: &[u8]) {
    let mut bits: usize = 0;
    let mut i = 0;
    while i < data.len() {
        bits += HUFFMAN_LENGTHS[data[i] as usize] as usize;
        i += 1;
    }
    let size = bits / 8 + if bits % 8 != 0 { 1 } else { 0 };
    if size < data.len() {
        put_int(out, 0x80, 7, size);
        huffman_encode(out, data);
    } else {
        put_int(out, 0x00, 7, data.len());
        out.extend_from_slice(data);
    }
}

/// Appendix B's code, padded with the first bits of EOS (ones).
fn huffman_encode(out: &mut Vec<u8>, data: &[u8]) {
    let mut acc: u64 = 0;
    let mut bits: u32 = 0;
    let mut i = 0;
    while i < data.len() {
        let symbol = data[i] as usize;
        let len = HUFFMAN_LENGTHS[symbol] as u32;
        acc = (acc << len) | HUFFMAN_CODES[symbol] as u64;
        bits += len;
        while bits >= 8 {
            bits -= 8;
            out.push((acc >> bits) as u8);
        }
        acc &= (1u64 << bits) - 1;
        i += 1;
    }
    if bits > 0 {
        let pad = 8 - bits;
        out.push(((acc << pad) | ((1u64 << pad) - 1)) as u8);
    }
}

// The tables below were extracted from RFC 7541's text (Appendix A and B) by a script, and checked there.

const STATIC_NAMES: [&[u8]; 61] = [
    b":authority", b":method", b":method", b":path", b":path", b":scheme", b":scheme", b":status", b":status",
    b":status", b":status", b":status", b":status", b":status", b"accept-charset", b"accept-encoding",
    b"accept-language", b"accept-ranges", b"accept", b"access-control-allow-origin", b"age", b"allow",
    b"authorization", b"cache-control", b"content-disposition", b"content-encoding", b"content-language",
    b"content-length", b"content-location", b"content-range", b"content-type", b"cookie", b"date", b"etag",
    b"expect", b"expires", b"from", b"host", b"if-match", b"if-modified-since", b"if-none-match", b"if-range",
    b"if-unmodified-since", b"last-modified", b"link", b"location", b"max-forwards", b"proxy-authenticate",
    b"proxy-authorization", b"range", b"referer", b"refresh", b"retry-after", b"server", b"set-cookie",
    b"strict-transport-security", b"transfer-encoding", b"user-agent", b"vary", b"via", b"www-authenticate",
];

const STATIC_VALUES: [&[u8]; 61] = [
    b"", b"GET", b"POST", b"/", b"/index.html", b"http", b"https", b"200", b"204", b"206", b"304", b"400", b"404",
    b"500", b"", b"gzip, deflate", b"", b"", b"", b"", b"", b"", b"", b"", b"", b"", b"", b"", b"", b"", b"", b"",
    b"", b"", b"", b"", b"", b"", b"", b"", b"", b"", b"", b"", b"", b"", b"", b"", b"", b"", b"", b"", b"", b"",
    b"", b"", b"", b"", b"", b"", b"",
];

const HUFFMAN_CODES: [u32; 257] = [
    0x1ff8, 0x7fffd8, 0xfffffe2, 0xfffffe3, 0xfffffe4, 0xfffffe5, 0xfffffe6, 0xfffffe7, 0xfffffe8, 0xffffea,
    0x3ffffffc, 0xfffffe9, 0xfffffea, 0x3ffffffd, 0xfffffeb, 0xfffffec, 0xfffffed, 0xfffffee, 0xfffffef, 0xffffff0,
    0xffffff1, 0xffffff2, 0x3ffffffe, 0xffffff3, 0xffffff4, 0xffffff5, 0xffffff6, 0xffffff7, 0xffffff8, 0xffffff9,
    0xffffffa, 0xffffffb, 0x14, 0x3f8, 0x3f9, 0xffa, 0x1ff9, 0x15, 0xf8, 0x7fa, 0x3fa, 0x3fb, 0xf9, 0x7fb, 0xfa,
    0x16, 0x17, 0x18, 0x0, 0x1, 0x2, 0x19, 0x1a, 0x1b, 0x1c, 0x1d, 0x1e, 0x1f, 0x5c, 0xfb, 0x7ffc, 0x20, 0xffb,
    0x3fc, 0x1ffa, 0x21, 0x5d, 0x5e, 0x5f, 0x60, 0x61, 0x62, 0x63, 0x64, 0x65, 0x66, 0x67, 0x68, 0x69, 0x6a, 0x6b,
    0x6c, 0x6d, 0x6e, 0x6f, 0x70, 0x71, 0x72, 0xfc, 0x73, 0xfd, 0x1ffb, 0x7fff0, 0x1ffc, 0x3ffc, 0x22, 0x7ffd, 0x3,
    0x23, 0x4, 0x24, 0x5, 0x25, 0x26, 0x27, 0x6, 0x74, 0x75, 0x28, 0x29, 0x2a, 0x7, 0x2b, 0x76, 0x2c, 0x8, 0x9,
    0x2d, 0x77, 0x78, 0x79, 0x7a, 0x7b, 0x7ffe, 0x7fc, 0x3ffd, 0x1ffd, 0xffffffc, 0xfffe6, 0x3fffd2, 0xfffe7,
    0xfffe8, 0x3fffd3, 0x3fffd4, 0x3fffd5, 0x7fffd9, 0x3fffd6, 0x7fffda, 0x7fffdb, 0x7fffdc, 0x7fffdd, 0x7fffde,
    0xffffeb, 0x7fffdf, 0xffffec, 0xffffed, 0x3fffd7, 0x7fffe0, 0xffffee, 0x7fffe1, 0x7fffe2, 0x7fffe3, 0x7fffe4,
    0x1fffdc, 0x3fffd8, 0x7fffe5, 0x3fffd9, 0x7fffe6, 0x7fffe7, 0xffffef, 0x3fffda, 0x1fffdd, 0xfffe9, 0x3fffdb,
    0x3fffdc, 0x7fffe8, 0x7fffe9, 0x1fffde, 0x7fffea, 0x3fffdd, 0x3fffde, 0xfffff0, 0x1fffdf, 0x3fffdf, 0x7fffeb,
    0x7fffec, 0x1fffe0, 0x1fffe1, 0x3fffe0, 0x1fffe2, 0x7fffed, 0x3fffe1, 0x7fffee, 0x7fffef, 0xfffea, 0x3fffe2,
    0x3fffe3, 0x3fffe4, 0x7ffff0, 0x3fffe5, 0x3fffe6, 0x7ffff1, 0x3ffffe0, 0x3ffffe1, 0xfffeb, 0x7fff1, 0x3fffe7,
    0x7ffff2, 0x3fffe8, 0x1ffffec, 0x3ffffe2, 0x3ffffe3, 0x3ffffe4, 0x7ffffde, 0x7ffffdf, 0x3ffffe5, 0xfffff1,
    0x1ffffed, 0x7fff2, 0x1fffe3, 0x3ffffe6, 0x7ffffe0, 0x7ffffe1, 0x3ffffe7, 0x7ffffe2, 0xfffff2, 0x1fffe4,
    0x1fffe5, 0x3ffffe8, 0x3ffffe9, 0xffffffd, 0x7ffffe3, 0x7ffffe4, 0x7ffffe5, 0xfffec, 0xfffff3, 0xfffed,
    0x1fffe6, 0x3fffe9, 0x1fffe7, 0x1fffe8, 0x7ffff3, 0x3fffea, 0x3fffeb, 0x1ffffee, 0x1ffffef, 0xfffff4, 0xfffff5,
    0x3ffffea, 0x7ffff4, 0x3ffffeb, 0x7ffffe6, 0x3ffffec, 0x3ffffed, 0x7ffffe7, 0x7ffffe8, 0x7ffffe9, 0x7ffffea,
    0x7ffffeb, 0xffffffe, 0x7ffffec, 0x7ffffed, 0x7ffffee, 0x7ffffef, 0x7fffff0, 0x3ffffee, 0x3fffffff,
];

const HUFFMAN_LENGTHS: [u8; 257] = [
    13, 23, 28, 28, 28, 28, 28, 28, 28, 24, 30, 28, 28, 30, 28, 28, 28, 28, 28, 28, 28, 28, 30, 28, 28, 28, 28, 28,
    28, 28, 28, 28, 6, 10, 10, 12, 13, 6, 8, 11, 10, 10, 8, 11, 8, 6, 6, 6, 5, 5, 5, 6, 6, 6, 6, 6, 6, 6, 7, 8, 15,
    6, 12, 10, 13, 6, 7, 7, 7, 7, 7, 7, 7, 7, 7, 7, 7, 7, 7, 7, 7, 7, 7, 7, 7, 7, 7, 7, 8, 7, 8, 13, 19, 13, 14, 6,
    15, 5, 6, 5, 6, 5, 6, 6, 6, 5, 7, 7, 6, 6, 6, 5, 6, 7, 6, 5, 5, 6, 7, 7, 7, 7, 7, 15, 11, 14, 13, 28, 20, 22,
    20, 20, 22, 22, 22, 23, 22, 23, 23, 23, 23, 23, 24, 23, 24, 24, 22, 23, 24, 23, 23, 23, 23, 21, 22, 23, 22, 23,
    23, 24, 22, 21, 20, 22, 22, 23, 23, 21, 23, 22, 22, 24, 21, 22, 23, 23, 21, 21, 22, 21, 23, 22, 23, 23, 20, 22,
    22, 22, 23, 22, 22, 23, 26, 26, 20, 19, 22, 23, 22, 25, 26, 26, 26, 27, 27, 26, 24, 25, 19, 21, 26, 27, 27, 26,
    27, 24, 21, 21, 26, 26, 28, 27, 27, 27, 20, 24, 20, 21, 22, 21, 21, 23, 22, 22, 25, 25, 24, 24, 26, 23, 26, 27,
    26, 26, 27, 27, 27, 27, 27, 28, 27, 27, 27, 27, 27, 26, 30,
];

const HUFFMAN_FIRST: [u32; 31] = [
    0x0, 0x0, 0x0, 0x0, 0x0, 0x0, 0x14, 0x5c, 0xf8, 0x1fc, 0x3f8, 0x7fa, 0xffa, 0x1ff8, 0x3ffc, 0x7ffc, 0xfffe,
    0x1fffc, 0x3fff8, 0x7fff0, 0xfffe6, 0x1fffdc, 0x3fffd2, 0x7fffd8, 0xffffea, 0x1ffffec, 0x3ffffe0, 0x7ffffde,
    0xfffffe2, 0x1ffffffe, 0x3ffffffc,
];

const HUFFMAN_COUNT: [u32; 31] = [
    0, 0, 0, 0, 0, 10, 26, 32, 6, 0, 5, 3, 2, 6, 2, 3, 0, 0, 0, 3, 8, 13, 26, 29, 12, 4, 15, 19, 29, 0, 4,
];

const HUFFMAN_OFFSET: [u16; 31] = [
    0, 0, 0, 0, 0, 0, 10, 36, 68, 74, 74, 79, 82, 84, 90, 92, 95, 95, 95, 95, 98, 106, 119, 145, 174, 186, 190,
    205, 224, 253, 253,
];

const HUFFMAN_SYMBOLS: [u16; 257] = [
    48, 49, 50, 97, 99, 101, 105, 111, 115, 116, 32, 37, 45, 46, 47, 51, 52, 53, 54, 55, 56, 57, 61, 65, 95, 98,
    100, 102, 103, 104, 108, 109, 110, 112, 114, 117, 58, 66, 67, 68, 69, 70, 71, 72, 73, 74, 75, 76, 77, 78, 79,
    80, 81, 82, 83, 84, 85, 86, 87, 89, 106, 107, 113, 118, 119, 120, 121, 122, 38, 42, 44, 59, 88, 90, 33, 34, 40,
    41, 63, 39, 43, 124, 35, 62, 0, 36, 64, 91, 93, 126, 94, 125, 60, 96, 123, 92, 195, 208, 128, 130, 131, 162,
    184, 194, 224, 226, 153, 161, 167, 172, 176, 177, 179, 209, 216, 217, 227, 229, 230, 129, 132, 133, 134, 136,
    146, 154, 156, 160, 163, 164, 169, 170, 173, 178, 181, 185, 186, 187, 189, 190, 196, 198, 228, 232, 233, 1,
    135, 137, 138, 139, 140, 141, 143, 147, 149, 150, 151, 152, 155, 157, 158, 165, 166, 168, 174, 175, 180, 182,
    183, 188, 191, 197, 231, 239, 9, 142, 144, 145, 148, 159, 171, 206, 215, 225, 236, 237, 199, 207, 234, 235,
    192, 193, 200, 201, 202, 205, 210, 213, 218, 219, 238, 240, 242, 243, 255, 203, 204, 211, 212, 214, 221, 222,
    223, 241, 244, 245, 246, 247, 248, 250, 251, 252, 253, 254, 2, 3, 4, 5, 6, 7, 8, 11, 12, 14, 15, 16, 17, 18,
    19, 20, 21, 23, 24, 25, 26, 27, 28, 29, 30, 31, 127, 220, 249, 10, 13, 22, 256,
];
