// Copyright 2026 olivetty (https://github.com/olivetty)
// SPDX-License-Identifier: AGPL-3.0-only

//! Bodies sent with `Content-Encoding: zstd`: a Zstandard decoder (RFC 8878), with the XXH64 content checksum.
//!
//! It decodes one or more frames into one buffer, skips skippable frames, checks each frame's checksum and declared
//! content size when they are present, and refuses: a window over 8 MiB (RFC 9659 caps the windows of HTTP's `zstd`
//! content coding at 8 MB; a single-segment frame's window is its content size), frames that need a dictionary,
//! output over the caller's limit, and any malformed input. It never panics on bad input: every length is checked
//! before it is used, and every table index is either masked into its fixed-size array or checked first. Each loop is
//! bounded by the input or by the output limit. An empty input decodes to nothing.
//!
//! Sources followed:
//! - RFC 8878, "Zstandard Compression and the 'application/zstd' Media Type" (https://www.rfc-editor.org/rfc/rfc8878):
//!   frames, blocks, literals, sequences, FSE and Huffman coding, repeat offsets, default distributions.
//! - RFC 9659, "Window Sizing for Zstandard Content Encoding" (https://www.rfc-editor.org/rfc/rfc9659): the 8 MB
//!   window that HTTP's `zstd` content coding allows.
//! - facebook/zstd's doc/zstd_compression_format.md (https://github.com/facebook/zstd), the living version of the
//!   format, for its later clarifications: Block_Maximum_Size bounds a block's decompressed size too, 4-stream literals
//!   need at least 6 bytes, Huffman codes are at most 11 bits, every Huffman and sequence bitstream must be consumed
//!   exactly, and the rules for when FSE-coded Huffman weights end and when a Huffman tree is corrupt.
//! - facebook/zstd's doc/educational_decoder/zstd_decompress.c, the compact reference decoder: how FSE and Huffman
//!   decoding tables are built, the order in which sequence fields and states are read, and how a bitstream that is
//!   read past its start behaves.
//! - facebook/zstd's lib/decompress/zstd_decompress_block.c and lib/common/huf.h, for libzstd's own limits where the
//!   documents leave them to the decoder: offset codes up to 31, and no bytes after an empty sequences section.
//! - Cyan4973/xxHash's doc/xxhash_spec.md (https://github.com/Cyan4973/xxHash), for XXH64.
//!
//! Speed: what makes it fast comes from libzstd v1.5.7 (https://github.com/facebook/zstd), read for it; the numbers,
//! measured against libzstd on web pages, are in docs/JOURNAL.md.
//! - lib/decompress/huf_decompress.c, HUF_decompress4X1_usingDTable_internal_fast_c_loop: the four literal streams
//!   decoded side by side, five symbols each between loads, from words held from the top down above a marker bit.
//! - lib/common/bitstream.h, BIT_DStream_t and BIT_reloadDStream: sequence bits taken from a word loaded 8 bytes at a
//!   time.
//! - lib/decompress/zstd_decompress_block.c: ZSTD_buildFSETable's ZSTD_seqSymbol (all a state gives, in one word),
//!   ZSTD_decodeSequence, ZSTD_decompressSequences_body (each sequence carried out as soon as it is decoded, with no
//!   list of them), ZSTD_execSequence, ZSTD_wildcopy and ZSTD_overlapCopy8 (copies of 16 and 8 bytes that may write
//!   past the sequence, into room kept for that, and spread a match of distance under 8).
//! - facebook/zstd commit c7269ad ("Improve fast huffman decoding speed in linux kernel"): shift counts masked so
//!   that the compiler drops its checks on them.

const FRAME_MAGIC: u32 = 0xFD2F_B528;
const MAX_WINDOW: u64 = 8 << 20;
const MAX_BLOCK: usize = 128 << 10;
const HUF_MAX_BITS: u32 = 11;

// Literals length codes 0..=35 and match length codes 0..=52: baselines and extra bits (RFC 8878, 3.1.1.3.2.1.1).
// Padded to 64 entries, so a code masked with 63 always indexes in bounds.
const LL_BASE: [u32; 64] = [
    0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14, 15, 16, 18, 20, 22, 24, 28, 32, 40, 48, 64, 128, 256, 512, 1024,
    2048, 4096, 8192, 16384, 32768, 65536, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0,
    0, 0,
];
const LL_BITS: [u32; 64] = [
    0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 1, 1, 1, 1, 2, 2, 3, 3, 4, 6, 7, 8, 9, 10, 11, 12, 13, 14, 15, 16,
    0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0,
];
const ML_BASE: [u32; 64] = [
    3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14, 15, 16, 17, 18, 19, 20, 21, 22, 23, 24, 25, 26, 27, 28, 29, 30, 31, 32, 33,
    34, 35, 37, 39, 41, 43, 47, 51, 59, 67, 83, 99, 131, 259, 515, 1027, 2051, 4099, 8195, 16387, 32771, 65539, 0, 0, 0,
    0, 0, 0, 0, 0, 0, 0, 0,
];
const ML_BITS: [u32; 64] = [
    0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 1, 1, 1, 1, 2, 2, 3,
    3, 4, 4, 5, 7, 8, 9, 10, 11, 12, 13, 14, 15, 16, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0,
];

// The predefined distributions (RFC 8878, 3.1.1.3.2.2).
const LL_DEFAULT: [i16; 36] = [
    4, 3, 2, 2, 2, 2, 2, 2, 2, 2, 2, 2, 2, 1, 1, 1, 2, 2, 2, 2, 2, 2, 2, 2, 2, 3, 2, 1, 1, 1, 1, 1, -1, -1, -1, -1,
];
const ML_DEFAULT: [i16; 53] = [
    1, 4, 3, 2, 2, 2, 2, 2, 2, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1,
    1, 1, 1, 1, 1, 1, 1, -1, -1, -1, -1, -1, -1, -1,
];
const OF_DEFAULT: [i16; 29] =
    [1, 1, 1, 1, 1, 1, 2, 2, 2, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, -1, -1, -1, -1, -1];

// Which table: literals lengths, offsets, match lengths. Their largest code and accuracy log.
const LL: usize = 0;
const OF: usize = 1;
const ML: usize = 2;
const MAX_CODE: [usize; 3] = [35, 31, 52];
const MAX_LOG: [u32; 3] = [9, 8, 9];

fn bad(what: &str) -> String {
    String::from("zstd: ") + what
}

fn le32(d: &[u8], at: usize) -> u32 {
    (d[at] as u32) | ((d[at + 1] as u32) << 8) | ((d[at + 2] as u32) << 16) | ((d[at + 3] as u32) << 24)
}

fn le64(d: &[u8], at: usize) -> u64 {
    let s = &d[at..at + 8];
    u64::from_le_bytes([s[0], s[1], s[2], s[3], s[4], s[5], s[6], s[7]])
}

/// The little-endian number in `n` bytes at `at` (n <= 8), which the caller has checked are there.
fn le_n(d: &[u8], at: usize, n: usize) -> u64 {
    let mut v: u64 = 0;
    let mut k = 0;
    while k < n {
        v |= (d[at + k] as u64) << (8 * k);
        k += 1;
    }
    v
}

/// The index of the highest set bit of `v`, which is not 0.
fn high_bit(v: u32) -> u32 {
    31 - v.leading_zeros()
}

/// A bitstream read backwards, from its last byte down (RFC 8878, 4.1). `pos` is the number of bits left to read;
/// bits before the start read as zeros, and reading them sets `over`.
struct Back<'a> {
    d: &'a [u8],
    pos: usize,
    over: bool,
}

impl<'a> Back<'a> {
    fn new(d: &'a [u8]) -> Result<Back<'a>, String> {
        if d.is_empty() {
            return Err(bad("an empty bitstream"));
        }
        let last = d[d.len() - 1];
        if last == 0 {
            return Err(bad("a bitstream without its end mark"));
        }
        Ok(Back { d, pos: (d.len() - 1) * 8 + high_bit(last as u32) as usize, over: false })
    }

    /// Eight bytes from `at` as a little-endian word, with zeros past the end.
    #[inline]
    fn word(&self, at: usize) -> u64 {
        let len = self.d.len();
        if at + 8 <= len {
            return le64(self.d, at);
        }
        let mut v: u64 = 0;
        let mut k = 0;
        while at + k < len && k < 8 {
            v |= (self.d[at + k] as u64) << (8 * k);
            k += 1;
        }
        v
    }

    /// The next `n` bits (n <= 56) without consuming them; the first bit to be read is the highest.
    #[inline]
    fn peek(&self, n: u32) -> u64 {
        let n = n as usize;
        let mask = (1u64 << n) - 1;
        if self.pos >= n {
            let p = self.pos - n;
            (self.word(p >> 3) >> (p & 7)) & mask
        } else {
            (self.word(0) & ((1u64 << self.pos) - 1)) << (n - self.pos)
        }
    }

    #[inline]
    fn read(&mut self, n: u32) -> u64 {
        let v = self.peek(n);
        if (n as usize) <= self.pos {
            self.pos -= n as usize;
        } else {
            self.pos = 0;
            self.over = true;
        }
        v
    }
}

/// The distance of a sequence whose offset value is `ov` and literals length `llv`, keeping the last three in `reps`
/// (RFC 8878, 3.1.2.5). A repeat offset of 0 is invalid: as in libzstd's ZSTD_decodeSequence (v1.5.7), it becomes a
/// distance too large for any match, which `exec` refuses.
#[inline(always)]
fn repeat_offset(ov: u64, llv: u32, reps: &mut [u64; 3]) -> u64 {
    if ov > 3 {
        let off = ov - 3;
        reps[2] = reps[1];
        reps[1] = reps[0];
        reps[0] = off;
        return off;
    }
    let idx = (ov - 1) as usize + if llv == 0 { 1 } else { 0 };
    if idx == 0 {
        return reps[0];
    }
    let mut off = if idx == 1 {
        reps[1]
    } else if idx == 2 {
        reps[2]
    } else {
        reps[0].wrapping_sub(1)
    };
    if off == 0 {
        off = u64::MAX;
    }
    if idx > 1 {
        reps[2] = reps[1];
    }
    reps[1] = reps[0];
    reps[0] = off;
    off
}

/// The error for a block whose output passes `block_max` (`block_cap`) or the output limit.
fn over_cap(block_cap: bool) -> String {
    if block_cap {
        bad("a block that decodes to more than its maximum size")
    } else {
        bad("output over the limit")
    }
}

/// Where the source of the second 4 bytes of a match of distance under 8 starts, from the first byte of its
/// source, and how far the source then moves for the 8-byte copies that follow: libzstd's ZSTD_overlapCopy8
/// (dec32table, and dec32table + 8 - dec64table).
const SPREAD_AT: [usize; 8] = [0, 1, 2, 1, 4, 4, 4, 4];
const SPREAD_NEXT: [usize; 8] = [0, 1, 2, 2, 4, 3, 2, 1];

/// Carries out one sequence (RFC 8878, 3.1.2.4): `ll` literals from `lits[lp..]`, then `ml` bytes from `off` bytes
/// back, written to `o` at `w`. Returns where the output then stands. Before writing it checks that the literals
/// are there, that the sequence ends before `end`, and that the match starts after `floor` and within `window`.
/// Copies are those of libzstd's ZSTD_execSequence (v1.5.7): 16 bytes at a time, so they may write up to 31 bytes
/// past the sequence, which the next one writes over or which `o` has room for past `end`; a match of distance under
/// 16 goes 8 bytes at a time, and one under 8 is first spread to a distance of 8 or more (ZSTD_overlapCopy8).
#[inline(always)]
fn exec(
    o: &mut [u8],
    lits: &[u8],
    w: usize,
    lp: usize,
    ll: usize,
    ml: usize,
    off: u64,
    end: usize,
    lit_len: usize,
    floor: usize,
    window: u64,
    block_cap: bool,
) -> Result<usize, String> {
    // The sums and differences below cannot wrap: the callers keep lp <= lit_len and floor <= w <= end, lengths
    // are under 2^18, and the slices are indexed with checks.
    if ll > lit_len.wrapping_sub(lp) {
        return Err(bad("sequences that use more literals than there are"));
    }
    if ll.wrapping_add(ml) > end.wrapping_sub(w) {
        return Err(over_cap(block_cap));
    }
    // Most sequences have 16 literals or fewer, and most matches are 16 bytes or shorter: one copy each.
    o[w..w.wrapping_add(16)].copy_from_slice(&lits[lp..lp.wrapping_add(16)]);
    if ll > 16 {
        let mut k = 16;
        while k < ll {
            o[w + k..w + k + 16].copy_from_slice(&lits[lp + k..lp + k + 16]);
            k += 16;
        }
    }
    let w = w.wrapping_add(ll);
    if off > w.wrapping_sub(floor) as u64 || off > window {
        if off == u64::MAX {
            return Err(bad("a repeat offset of 0"));
        }
        return Err(bad("a match before the start of the frame or the window"));
    }
    let off = off as usize;
    let mut src = w.wrapping_sub(off);
    if off >= 16 {
        o.copy_within(src..src.wrapping_add(16), w);
        if ml > 16 {
            let mut k = 16;
            while k < ml {
                o.copy_within(src + k..src + k + 16, w + k);
                k += 16;
            }
        }
    } else {
        let mut d = w;
        if off < 8 {
            o[w] = o[src];
            o[w + 1] = o[src + 1];
            o[w + 2] = o[src + 2];
            o[w + 3] = o[src + 3];
            let s4 = src + SPREAD_AT[off & 7];
            o.copy_within(s4..s4 + 4, w + 4);
            src += SPREAD_NEXT[off & 7];
            d = w + 8;
        }
        while d < w + ml {
            o.copy_within(src..src + 8, d);
            src += 8;
            d += 8;
        }
    }
    Ok(w.wrapping_add(ml))
}

/// The next `n` bits (at most 31) of a sequences bitstream in `Decoder::sequences`' fast part, below the `used` bits
/// already taken from the top of `c` (libzstd's BIT_readBitsFast; 0 bits give 0).
#[inline(always)]
fn seq_bits(c: u64, used: &mut u32, n: u32) -> u64 {
    let v = ((c << (*used & 63)) >> 1) >> ((63 - (n & 31)) & 63);
    *used = used.wrapping_add(n & 31);
    v
}

/// Loads the word whose top bit is the next one to take (libzstd's BIT_reloadDStream, away from the stream's start).
#[inline(always)]
fn seq_reload(c: &mut u64, ip: &mut usize, used: &mut u32, src: &[u8]) {
    *ip = ip.wrapping_sub((*used >> 3) as usize);
    *used &= 7;
    *c = le64(src, *ip);
}

/// Decodes literals into `dst[from..]` one at a time from `r`, with the Huffman table `huf` of `hb` bits; the stream
/// must then be used up exactly.
fn huffman_tail(huf: &[u16; 4096], hb: u32, mut r: Back, dst: &mut [u8], from: usize) -> Result<(), String> {
    let mut i = from;
    while i < dst.len() {
        let e = huf[(r.peek(hb) as usize) & 4095];
        let nb = (e >> 8) as usize;
        if nb > r.pos {
            return Err(bad("a Huffman stream read past its start"));
        }
        r.pos -= nb;
        dst[i] = e as u8;
        i += 1;
    }
    if r.pos != 0 {
        return Err(bad("a Huffman stream with bits left over"));
    }
    Ok(())
}


/// An FSE decoding table (RFC 8878, 4.1.1): for each state, its symbol, how many bits to read for the next state, and
/// the base to add them to. Up to 2^9 states.
struct Fse {
    log: u32,
    sym: [u8; 512],
    bits: [u8; 512],
    base: [u16; 512],
}

impl Fse {
    fn new() -> Fse {
        Fse { log: 0, sym: [0u8; 512], bits: [0u8; 512], base: [0u16; 512] }
    }

    /// A table of one state that always gives `symbol` and reads no bits (RLE mode).
    fn rle(&mut self, symbol: u8) {
        self.log = 0;
        self.sym[0] = symbol;
        self.bits[0] = 0;
        self.base[0] = 0;
    }

    /// Builds the table from a normalized distribution whose absolute values (with -1 counting 1) sum to 2^log.
    fn build(&mut self, norm: &[i16], log: u32) -> Result<(), String> {
        if log > 9 || norm.len() > 256 {
            return Err(bad("an FSE table too large"));
        }
        let size = 1usize << log;
        let mut next = [0u32; 256];
        let mut high = size;
        let mut s = 0;
        while s < norm.len() {
            if norm[s] == -1 {
                if high == 0 {
                    return Err(bad("an FSE distribution that overflows its table"));
                }
                high -= 1;
                self.sym[high] = s as u8;
                next[s] = 1;
            }
            s += 1;
        }
        let step = (size >> 1) + (size >> 3) + 3;
        let mask = size - 1;
        let mut pos = 0usize;
        s = 0;
        while s < norm.len() {
            let count = norm[s];
            if count > 0 {
                next[s] = count as u32;
                let mut i = 0;
                while i < count {
                    self.sym[pos & 511] = s as u8;
                    // The step is odd, so the walk visits every position; at most `size` tries find one below `high`.
                    let mut tries = 0;
                    loop {
                        pos = (pos + step) & mask;
                        tries += 1;
                        if pos < high || tries > size {
                            break;
                        }
                    }
                    i += 1;
                }
            }
            s += 1;
        }
        if pos != 0 {
            return Err(bad("an FSE distribution that does not fill its table"));
        }
        let mut i = 0;
        while i < size {
            let symbol = self.sym[i] as usize;
            let state = next[symbol];
            if state == 0 {
                return Err(bad("an FSE table with a symbol of no probability"));
            }
            next[symbol] = state + 1;
            let top = high_bit(state);
            if top > log {
                return Err(bad("an FSE distribution that overflows its table"));
            }
            let nb = log - top;
            self.bits[i] = nb as u8;
            self.base[i] = ((state << nb) - size as u32) as u16;
            i += 1;
        }
        self.log = log;
        Ok(())
    }
}

/// Reads an FSE table description (RFC 8878, 4.1.1) from the front of `src` into `norm`: the number of symbols, the
/// accuracy log and the number of bytes used.
fn read_distribution(
    src: &[u8],
    max_log: u32,
    max_symbol: usize,
    norm: &mut [i16; 64],
) -> Result<(usize, u32, usize), String> {
    if src.is_empty() {
        return Err(bad("an FSE table description cut short"));
    }
    let log = (src[0] & 15) as u32 + 5;
    if log > max_log {
        return Err(bad("an FSE accuracy log too large"));
    }
    let mut bit = 4usize;
    let mut remaining: i32 = 1 << log;
    let mut count = 0usize;
    while remaining > 0 {
        if count > max_symbol || count >= 64 {
            return Err(bad("an FSE distribution with too many symbols"));
        }
        let bits = high_bit((remaining + 1) as u32) + 1;
        let v = forward_bits(src, bit, bits) as i32;
        let low_mask = (1i32 << (bits - 1)) - 1;
        let threshold = (1i32 << bits) - 1 - (remaining + 1);
        let value;
        if (v & low_mask) < threshold {
            value = v & low_mask;
            bit += bits as usize - 1;
        } else {
            value = if v > low_mask { v - threshold } else { v };
            bit += bits as usize;
        }
        let p = value - 1;
        norm[count] = p as i16;
        count += 1;
        remaining -= if p < 0 { 1 } else { p };
        if remaining < 0 {
            return Err(bad("an FSE distribution over its total"));
        }
        if p == 0 {
            loop {
                let repeat = forward_bits(src, bit, 2) as usize;
                bit += 2;
                let mut k = 0;
                while k < repeat {
                    if count > max_symbol || count >= 64 {
                        return Err(bad("an FSE distribution with too many symbols"));
                    }
                    norm[count] = 0;
                    count += 1;
                    k += 1;
                }
                if repeat != 3 {
                    break;
                }
            }
        }
        if bit > src.len() * 8 {
            return Err(bad("an FSE table description cut short"));
        }
    }
    Ok((count, log, (bit + 7) / 8))
}

/// `n` bits (n <= 16) of a little-endian bitstream read forwards from bit `at`, with zeros past the end.
fn forward_bits(src: &[u8], at: usize, n: u32) -> u32 {
    let byte = at >> 3;
    let mut w: u32 = 0;
    let mut k = 0;
    while k < 3 {
        if byte + k < src.len() {
            w |= (src[byte + k] as u32) << (8 * k);
        }
        k += 1;
    }
    (w >> (at & 7)) & ((1u32 << n) - 1)
}

/// What a frame keeps from block to block, and the buffers reused by every block.
struct Decoder {
    // Huffman decoding table for literals: symbol | bits << 8, indexed by the next `huf_bits` bits. 0 bits: none yet.
    huf: [u16; 4096],
    huf_bits: u32,
    tables: [Fse; 3],
    have: [bool; 3],
    weights: Fse,
    reps: [u64; 3],
    lits: Vec<u8>,
    /// For each sequence table, a word per state: see `fill_dinfo`.
    dinfo: [[u64; 512]; 3],
}

impl Decoder {
    fn new() -> Decoder {
        Decoder {
            huf: [0u16; 4096],
            huf_bits: 0,
            tables: [Fse::new(), Fse::new(), Fse::new()],
            have: [false; 3],
            weights: Fse::new(),
            reps: [1, 4, 8],
            lits: Vec::new(),
            dinfo: [[0u64; 512]; 3],
        }
    }

    /// Decodes the frame whose header starts at `start` (after the magic number), appending to `out`. Returns where
    /// the frame ends.
    fn frame(&mut self, input: &[u8], start: usize, out: &mut Vec<u8>, limit: usize) -> Result<usize, String> {
        let len = input.len();
        let mut pos = start;
        if pos >= len {
            return Err(bad("a frame header cut short"));
        }
        let descriptor = input[pos];
        pos += 1;
        let size_flag = descriptor >> 6;
        let single = (descriptor >> 5) & 1 == 1;
        if descriptor & 8 != 0 {
            return Err(bad("a frame header with its reserved bit set"));
        }
        let checksum = (descriptor >> 2) & 1 == 1;
        let dict_flag = descriptor & 3;
        let mut window: u64 = 0;
        if !single {
            if pos >= len {
                return Err(bad("a frame header cut short"));
            }
            let wd = input[pos];
            pos += 1;
            let base = 1u64 << (10 + (wd >> 3) as u32);
            window = base + (base / 8) * (wd & 7) as u64;
        }
        let dict_size = [0usize, 1, 2, 4][(dict_flag & 3) as usize];
        let size_size = if size_flag == 0 && single { 1 } else { [0usize, 2, 4, 8][(size_flag & 3) as usize] };
        if len - pos < dict_size + size_size {
            return Err(bad("a frame header cut short"));
        }
        if le_n(input, pos, dict_size) != 0 {
            return Err(bad("a frame that needs a dictionary"));
        }
        pos += dict_size;
        let mut content = le_n(input, pos, size_size);
        pos += size_size;
        if size_size == 2 {
            content += 256;
        }
        if single {
            window = content;
        }
        if window > MAX_WINDOW {
            return Err(bad("a window over 8 MiB"));
        }
        let room = limit - out.len();
        if size_size > 0 {
            if content > room as u64 {
                return Err(bad("output over the limit"));
            }
            if out.try_reserve(content as usize).is_err() {
                return Err(bad("no memory for the output"));
            }
        }
        let block_max = if window < MAX_BLOCK as u64 { window as usize } else { MAX_BLOCK };
        self.huf_bits = 0;
        self.have = [false; 3];
        self.reps = [1, 4, 8];
        let frame_start = out.len();
        loop {
            if len - pos < 3 {
                return Err(bad("a block header cut short"));
            }
            let header = (input[pos] as u32) | ((input[pos + 1] as u32) << 8) | ((input[pos + 2] as u32) << 16);
            pos += 3;
            let last = header & 1 == 1;
            let kind = (header >> 1) & 3;
            let size = (header >> 3) as usize;
            if size > block_max {
                return Err(bad("a block over its maximum size"));
            }
            if kind == 0 {
                if len - pos < size {
                    return Err(bad("a raw block cut short"));
                }
                if size > limit - out.len() {
                    return Err(bad("output over the limit"));
                }
                out.extend_from_slice(&input[pos..pos + size]);
                pos += size;
            } else if kind == 1 {
                if pos >= len {
                    return Err(bad("an RLE block cut short"));
                }
                if size > limit - out.len() {
                    return Err(bad("output over the limit"));
                }
                let byte = input[pos];
                pos += 1;
                let new_len = out.len() + size;
                out.resize(new_len, byte);
            } else if kind == 2 {
                if len - pos < size {
                    return Err(bad("a compressed block cut short"));
                }
                self.block(&input[pos..pos + size], out, frame_start, block_max, window, limit)?;
                pos += size;
            } else {
                return Err(bad("a block of the reserved type"));
            }
            if last {
                break;
            }
        }
        if size_size > 0 && (out.len() - frame_start) as u64 != content {
            return Err(bad("a frame whose size differs from its header"));
        }
        if checksum {
            if len - pos < 4 {
                return Err(bad("a checksum cut short"));
            }
            let want = le32(input, pos);
            pos += 4;
            if xxh64(&out[frame_start..]) as u32 != want {
                return Err(bad("a wrong checksum"));
            }
        }
        Ok(pos)
    }

    /// Decodes one compressed block (RFC 8878, 3.1.1.3) and appends what it gives to `out`.
    fn block(
        &mut self,
        b: &[u8],
        out: &mut Vec<u8>,
        frame_start: usize,
        block_max: usize,
        window: u64,
        limit: usize,
    ) -> Result<(), String> {
        // 32 bytes to spare, for literals copied 16 at a time.
        if self.lits.len() < MAX_BLOCK + 32 {
            self.lits.resize(MAX_BLOCK + 32, 0);
        }
        let (lit_len, used) = self.literals(b, block_max)?;
        let (nseq, p) = self.sequences(&b[used..], block_max)?;
        // Each sequence is checked against what the block may still write before it is carried out, as libzstd's
        // ZSTD_execSequence does, and copies move 16 bytes at a time: the output gets the room the block may use and
        // 32 bytes to spare, and is cut back to what was written.
        let w0 = out.len();
        let room = limit - w0;
        let block_cap = block_max <= room;
        let cap = if block_cap { block_max } else { room };
        out.resize(w0 + cap + 32, 0);
        let mut reps = self.reps;
        let (w, lp) = if nseq == 0 {
            (w0, 0)
        } else {
            self.run(&b[used + p..], nseq, &mut out[..], w0, w0 + cap, lit_len, frame_start, window, block_cap, &mut reps)?
        };
        self.reps = reps;
        let rest = lit_len - lp;
        if rest > w0 + cap - w {
            return Err(over_cap(block_cap));
        }
        out[w..w + rest].copy_from_slice(&self.lits[lp..lit_len]);
        out.truncate(w + rest);
        Ok(())
    }

    /// Decodes the literals section (RFC 8878, 3.1.1.3.1) into `self.lits`: how many literals, and how many bytes of
    /// the block it used.
    fn literals(&mut self, b: &[u8], block_max: usize) -> Result<(usize, usize), String> {
        if b.is_empty() {
            return Err(bad("a literals section cut short"));
        }
        let h0 = b[0] as usize;
        let kind = h0 & 3;
        let format = (h0 >> 2) & 3;
        if kind < 2 {
            let (size, header) = if format == 0 || format == 2 {
                (h0 >> 3, 1usize)
            } else if format == 1 {
                if b.len() < 2 {
                    return Err(bad("a literals header cut short"));
                }
                ((h0 >> 4) + ((b[1] as usize) << 4), 2usize)
            } else {
                if b.len() < 3 {
                    return Err(bad("a literals header cut short"));
                }
                ((h0 >> 4) + ((b[1] as usize) << 4) + ((b[2] as usize) << 12), 3usize)
            };
            if size > block_max {
                return Err(bad("literals over the block's maximum size"));
            }
            if kind == 0 {
                if b.len() - header < size {
                    return Err(bad("raw literals cut short"));
                }
                self.lits[..size].copy_from_slice(&b[header..header + size]);
                return Ok((size, header + size));
            }
            if b.len() <= header {
                return Err(bad("RLE literals cut short"));
            }
            let byte = b[header];
            let mut k = 0;
            while k < size {
                self.lits[k] = byte;
                k += 1;
            }
            return Ok((size, header + 1));
        }
        let (header, bits) = if format < 2 {
            (3usize, 10u32)
        } else if format == 2 {
            (4usize, 14u32)
        } else {
            (5usize, 18u32)
        };
        let four = format != 0;
        if b.len() < header {
            return Err(bad("a literals header cut short"));
        }
        let h = le_n(b, 0, header);
        let mask = (1u64 << bits) - 1;
        let size = ((h >> 4) & mask) as usize;
        let csize = ((h >> (4 + bits)) & mask) as usize;
        if size > block_max {
            return Err(bad("literals over the block's maximum size"));
        }
        if b.len() - header < csize {
            return Err(bad("compressed literals cut short"));
        }
        let c = &b[header..header + csize];
        let mut p = 0usize;
        if kind == 2 {
            p = self.huffman_table(c)?;
        } else if self.huf_bits == 0 {
            return Err(bad("treeless literals with no Huffman table before them"));
        }
        let streams = &c[p..];
        if !four {
            self.huffman_stream(streams, 0, size)?;
        } else {
            if size < 6 {
                return Err(bad("4-stream literals with fewer than 6 bytes"));
            }
            if streams.len() < 10 {
                return Err(bad("a literals jump table cut short"));
            }
            let s1 = (streams[0] as usize) | ((streams[1] as usize) << 8);
            let s2 = (streams[2] as usize) | ((streams[3] as usize) << 8);
            let s3 = (streams[4] as usize) | ((streams[5] as usize) << 8);
            if s1 + s2 + s3 + 6 >= streams.len() {
                return Err(bad("a literals jump table past its streams"));
            }
            let seg = (size + 3) / 4;
            let a = 6;
            let bb = a + s1;
            let cc = bb + s2;
            let dd = cc + s3;
            let _ = seg;
            self.huffman4(streams, [a, bb, cc, dd, streams.len()], size)?;
        }
        Ok((size, header + csize))
    }

    /// Reads a Huffman tree description (RFC 8878, 4.2.1) and builds the literals table. Returns the bytes used.
    fn huffman_table(&mut self, c: &[u8]) -> Result<usize, String> {
        if c.is_empty() {
            return Err(bad("a Huffman tree description cut short"));
        }
        let hb = c[0] as usize;
        let mut weights = [0u8; 256];
        let n;
        let used;
        if hb >= 128 {
            n = hb - 127;
            let bytes = (n + 1) / 2;
            if c.len() - 1 < bytes {
                return Err(bad("Huffman weights cut short"));
            }
            let mut i = 0;
            while i < n {
                let byte = c[1 + i / 2];
                weights[i] = if i % 2 == 0 { byte >> 4 } else { byte & 15 };
                i += 1;
            }
            used = 1 + bytes;
        } else {
            if c.len() - 1 < hb {
                return Err(bad("Huffman weights cut short"));
            }
            n = self.fse_weights(&c[1..1 + hb], &mut weights)?;
            used = 1 + hb;
        }
        // The last symbol's weight completes the sum of 2^(weight-1) to a power of two (RFC 8878, 4.2.1.1).
        let mut rank = [0u32; 16];
        let mut sum: u32 = 0;
        let mut i = 0;
        while i < n {
            let wt = weights[i] as u32;
            if wt > HUF_MAX_BITS {
                return Err(bad("a Huffman weight too large"));
            }
            if wt > 0 {
                sum += 1 << (wt - 1);
            }
            rank[wt as usize] += 1;
            i += 1;
        }
        if sum == 0 {
            return Err(bad("a Huffman tree with no weights"));
        }
        let max_bits = high_bit(sum) + 1;
        if max_bits > HUF_MAX_BITS {
            return Err(bad("a Huffman tree too deep"));
        }
        let left = (1u32 << max_bits) - sum;
        if left & (left - 1) != 0 {
            return Err(bad("Huffman weights that do not complete to a power of two"));
        }
        let last = high_bit(left) + 1;
        weights[n] = last as u8;
        rank[last as usize] += 1;
        if rank[1] < 2 || rank[1] & 1 != 0 {
            return Err(bad("a Huffman tree with a wrong number of longest codes"));
        }
        // Codes go to symbols by increasing weight, then increasing symbol; a symbol of weight w fills 2^(w-1) slots.
        let mut start = [0u32; 16];
        let mut acc = 0u32;
        let mut wt = 1;
        while wt <= HUF_MAX_BITS as usize {
            start[wt] = acc;
            acc += rank[wt] << (wt - 1);
            wt += 1;
        }
        let mut s = 0;
        while s <= n {
            let w = weights[s] as usize;
            if w > 0 {
                let count = 1u32 << (w - 1);
                let entry = (s as u16) | (((max_bits + 1 - w as u32) as u16) << 8);
                let first = start[w];
                let mut k = 0;
                while k < count {
                    self.huf[((first + k) & 4095) as usize] = entry;
                    k += 1;
                }
                start[w] = first + count;
            }
            s += 1;
        }
        self.huf_bits = max_bits;
        Ok(used)
    }

    /// Decodes FSE-compressed Huffman weights (RFC 8878, 4.2.1.2) into `weights`: how many there are.
    fn fse_weights(&mut self, src: &[u8], weights: &mut [u8; 256]) -> Result<usize, String> {
        let mut norm = [0i16; 64];
        let (count, log, used) = read_distribution(src, 6, HUF_MAX_BITS as usize, &mut norm)?;
        self.weights.build(&norm[..count], log)?;
        let t = &self.weights;
        let mut r = Back::new(&src[used..])?;
        let mut s1 = r.read(log) as usize & 511;
        let mut s2 = r.read(log) as usize & 511;
        if r.over {
            return Err(bad("FSE-coded Huffman weights cut short"));
        }
        // At most 255 weights: the 256th symbol's weight is implied. Each write is checked against that.
        let mut n = 0usize;
        loop {
            if n >= 254 {
                return Err(bad("too many Huffman weights"));
            }
            weights[n] = t.sym[s1];
            n += 1;
            s1 = (t.base[s1] as usize + r.read(t.bits[s1] as u32) as usize) & 511;
            if r.over {
                weights[n] = t.sym[s2];
                n += 1;
                break;
            }
            weights[n] = t.sym[s2];
            n += 1;
            s2 = (t.base[s2] as usize + r.read(t.bits[s2] as u32) as usize) & 511;
            if r.over {
                if n >= 255 {
                    return Err(bad("too many Huffman weights"));
                }
                weights[n] = t.sym[s1];
                n += 1;
                break;
            }
        }
        Ok(n)
    }

    /// Decodes `count` literals from one Huffman-coded stream into `self.lits[at..]`; the stream must end exactly.
    fn huffman_stream(&mut self, src: &[u8], at: usize, count: usize) -> Result<(), String> {
        let r = Back::new(src)?;
        if at + count > self.lits.len() {
            return Err(bad("literals over their buffer"));
        }
        huffman_tail(&self.huf, self.huf_bits, r, &mut self.lits[at..at + count], 0)
    }

    /// Decodes the four streams of `size` literals, stream `k` being `src[at[k]..at[k + 1]]`, into `self.lits`. Most
    /// symbols are decoded by libzstd's fast loop (lib/decompress/huf_decompress.c,
    /// HUF_decompress4X1_usingDTable_internal_fast_c_loop, v1.5.7): the four streams side by side, so that their
    /// lookups overlap, and five symbols from each between loads. A stream's bits are then held from the top of a
    /// word down, above a 1 that marks how many were taken since the word was loaded. That loop is `huf4::fast4`,
    /// in plain Rattle, whose indices are proved in range when the crate is built. It runs only while every stream
    /// has 8 bytes or more before what it holds, so that its symbols never take bits from before its start; each
    /// stream's last symbols are decoded one at a time, as `huffman_stream` does, which checks its end.
    fn huffman4(&mut self, src: &[u8], at: [usize; 5], size: usize) -> Result<(), String> {
        let seg = (size + 3) / 4;
        if size > self.lits.len() || 3 * seg > size {
            return Err(bad("literals over their buffer"));
        }
        let hb = self.huf_bits;
        let huf: &[u16; 4096] = &self.huf;
        let (d0, rest) = self.lits[..size].split_at_mut(seg);
        let (d1, rest) = rest.split_at_mut(seg);
        let (d2, d3) = rest.split_at_mut(seg);
        let mut i = 0;
        while i < 4 {
            if at[i] >= at[i + 1] {
                return Err(bad("an empty bitstream"));
            }
            if src[at[i + 1] - 1] == 0 {
                return Err(bad("a bitstream without its end mark"));
            }
            i += 1;
        }
        let mut o = [0usize; 4];
        let mut pos = [0usize; 4];
        if at[1] - at[0] >= 8 && at[2] - at[1] >= 8 && at[3] - at[2] >= 8 && at[4] - at[3] >= 8 {
            let shift = (64 - hb) & 63;
            let p0 = at[1] - 8;
            let p1 = at[2] - 8;
            let p2 = at[3] - 8;
            let p3 = at[4] - 8;
            let b0 = (le64(src, p0) | 1) << ((8 - high_bit(src[at[1] - 1] as u32)) & 63);
            let b1 = (le64(src, p1) | 1) << ((8 - high_bit(src[at[2] - 1] as u32)) & 63);
            let b2 = (le64(src, p2) | 1) << ((8 - high_bit(src[at[3] - 1] as u32)) & 63);
            let b3 = (le64(src, p3) | 1) << ((8 - high_bit(src[at[4] - 1] as u32)) & 63);
            let f = crate::huf4::fast4(
                huf,
                shift,
                src,
                [at[0] + 8, at[1] + 8, at[2] + 8, at[3] + 8],
                crate::huf4::Four { p0, p1, p2, p3, b0, b1, b2, b3, o0: 0, o1: 0, o2: 0, o3: 0 },
                d0,
                d1,
                d2,
                d3,
            );
            // The bits left in each stream: those before the word, and those of the word below its top.
            pos = [
                (f.p0 - at[0]) * 8 + 64 - f.b0.trailing_zeros() as usize,
                (f.p1 - at[1]) * 8 + 64 - f.b1.trailing_zeros() as usize,
                (f.p2 - at[2]) * 8 + 64 - f.b2.trailing_zeros() as usize,
                (f.p3 - at[3]) * 8 + 64 - f.b3.trailing_zeros() as usize,
            ];
            o = [f.o0, f.o1, f.o2, f.o3];
        } else {
            i = 0;
            while i < 4 {
                pos[i] = Back::new(&src[at[i]..at[i + 1]])?.pos;
                i += 1;
            }
        }
        huffman_tail(huf, hb, Back { d: &src[at[0]..at[1]], pos: pos[0], over: false }, d0, o[0])?;
        huffman_tail(huf, hb, Back { d: &src[at[1]..at[2]], pos: pos[1], over: false }, d1, o[1])?;
        huffman_tail(huf, hb, Back { d: &src[at[2]..at[3]], pos: pos[2], over: false }, d2, o[2])?;
        huffman_tail(huf, hb, Back { d: &src[at[3]..at[4]], pos: pos[3], over: false }, d3, o[3])
    }

    /// Folds into one word per state of table `kind` what a sequence needs from it, as libzstd's ZSTD_seqSymbol
    /// (lib/decompress/zstd_decompress_block.c, ZSTD_buildFSETable, v1.5.7): the base of the next state (bits 0 to
    /// 15), the bits to read for it (16 to 23), the extra bits of the code's value (24 to 31) and the value's base
    /// (32 to 63). One load per state then gives all of it. States are always below the table's size.
    fn fill_dinfo(&mut self, kind: usize) {
        let t = &self.tables[kind];
        let size = 1usize << (t.log & 15);
        let d = &mut self.dinfo[kind];
        let mut i = 0;
        while i < size && i < 512 {
            let code = t.sym[i] as usize;
            let (base, add) = if kind == LL {
                (LL_BASE[code & 63] as u64, LL_BITS[code & 63] as u64)
            } else if kind == ML {
                (ML_BASE[code & 63] as u64, ML_BITS[code & 63] as u64)
            } else {
                (1u64 << (code & 31), (code & 31) as u64)
            };
            d[i] = (base << 32) | (add << 24) | ((t.bits[i] as u64) << 16) | t.base[i] as u64;
            i += 1;
        }
    }

    /// Reads the FSE table for `kind` in `mode` from the front of `src`: the bytes used.
    fn sequence_table(&mut self, kind: usize, mode: u8, src: &[u8]) -> Result<usize, String> {
        if mode == 0 {
            let r = if kind == LL {
                self.tables[LL].build(&LL_DEFAULT, 6)
            } else if kind == OF {
                self.tables[OF].build(&OF_DEFAULT, 5)
            } else {
                self.tables[ML].build(&ML_DEFAULT, 6)
            };
            r?;
            self.fill_dinfo(kind);
            self.have[kind] = true;
            Ok(0)
        } else if mode == 1 {
            if src.is_empty() {
                return Err(bad("an RLE sequence table cut short"));
            }
            if src[0] as usize > MAX_CODE[kind] {
                return Err(bad("an RLE sequence code out of range"));
            }
            self.tables[kind].rle(src[0]);
            self.fill_dinfo(kind);
            self.have[kind] = true;
            Ok(1)
        } else if mode == 2 {
            let mut norm = [0i16; 64];
            let (count, log, used) = read_distribution(src, MAX_LOG[kind], MAX_CODE[kind], &mut norm)?;
            self.tables[kind].build(&norm[..count], log)?;
            self.fill_dinfo(kind);
            self.have[kind] = true;
            Ok(used)
        } else {
            if !self.have[kind] {
                return Err(bad("a repeated sequence table with none before it"));
            }
            Ok(0)
        }
    }

    /// Reads the header and tables of the sequences section (RFC 8878, 3.1.1.3.2): the number of sequences, and where
    /// their bitstream starts in `s`.
    fn sequences(&mut self, s: &[u8], block_max: usize) -> Result<(usize, usize), String> {
        if s.is_empty() {
            return Err(bad("a sequences section cut short"));
        }
        let b0 = s[0] as usize;
        let mut p;
        let nseq;
        if b0 < 128 {
            nseq = b0;
            p = 1;
        } else if b0 < 255 {
            if s.len() < 2 {
                return Err(bad("a sequences header cut short"));
            }
            nseq = ((b0 - 128) << 8) + s[1] as usize;
            p = 2;
        } else {
            if s.len() < 3 {
                return Err(bad("a sequences header cut short"));
            }
            nseq = (s[1] as usize) + ((s[2] as usize) << 8) + 0x7F00;
            p = 3;
        }
        if nseq == 0 {
            if p != s.len() {
                return Err(bad("bytes after an empty sequences section"));
            }
            return Ok((0, p));
        }
        // Each match is at least 3 bytes long, and a block decodes to at most block_max.
        if nseq * 3 > block_max {
            return Err(bad("more sequences than a block can hold"));
        }
        if p >= s.len() {
            return Err(bad("a sequences header cut short"));
        }
        let modes = s[p];
        p += 1;
        if modes & 3 != 0 {
            return Err(bad("sequence modes with reserved bits set"));
        }
        p += self.sequence_table(LL, (modes >> 6) & 3, &s[p..])?;
        p += self.sequence_table(OF, (modes >> 4) & 3, &s[p..])?;
        p += self.sequence_table(ML, (modes >> 2) & 3, &s[p..])?;
        if p > s.len() {
            return Err(bad("sequence tables cut short"));
        }
        Ok((nseq, p))
    }

    /// Decodes the `nseq` sequences of the bitstream `src` and carries out each at once (`exec`), as libzstd's
    /// ZSTD_decompressSequences_body does (lib/decompress/zstd_decompress_block.c, v1.5.7): no list of sequences is
    /// kept. Literals come from `self.lits[..lit_len]`, output goes to `o` from `w0` on and stops before `end`.
    /// `floor` is where the frame starts in `o`. Returns where the output and the literals stand after the last one.
    fn run(
        &self,
        src: &[u8],
        nseq: usize,
        o: &mut [u8],
        w0: usize,
        end: usize,
        lit_len: usize,
        floor: usize,
        window: u64,
        block_cap: bool,
        reps: &mut [u64; 3],
    ) -> Result<(usize, usize), String> {
        // Cut to what copies of 16 bytes may touch, so that the compiler can drop checks it then knows hold.
        let lits: &[u8] = &self.lits[..lit_len + 32];
        let o = &mut o[..end + 32];
        let mut r = Back::new(src)?;
        let lt = &self.tables[LL];
        let ot = &self.tables[OF];
        let mt = &self.tables[ML];
        let mut sl = r.read(lt.log) as usize & 511;
        let mut so = r.read(ot.log) as usize & 511;
        let mut sm = r.read(mt.log) as usize & 511;
        let mut rp = *reps;
        let mut w = w0;
        let mut lp = 0usize;
        let mut i = 0;
        // The fast part, as libzstd's ZSTD_decodeSequence (v1.5.7): one word per state (`fill_dinfo`), and the bits
        // in a word loaded 8 bytes at a time (lib/common/bitstream.h, BIT_DStream_t): `c` holds the stream's bits
        // from byte `ip` on, of which the top `used` are taken. It runs while 16 bytes or more lie below the word,
        // which is more than a sequence's 89 bits at most, so no sequence here reads before the stream's start, and
        // stops before the last sequence, which reads no states; the rest go through the loop below, one checked
        // read at a time.
        if r.pos >= 64 + 8 * 16 {
            let dl: &[u64; 512] = &self.dinfo[LL];
            let dof: &[u64; 512] = &self.dinfo[OF];
            let dm: &[u64; 512] = &self.dinfo[ML];
            let mut ip = (r.pos - 57) / 8;
            let mut used = (8 * ip + 64 - r.pos) as u32;
            let mut c = le64(src, ip);
            while i + 1 < nseq && ip >= 16 {
                let le = dl[sl];
                let oe = dof[so];
                let me = dm[sm];
                let ob = ((oe >> 24) & 31) as u32;
                let mb = ((me >> 24) & 31) as u32;
                let lb = ((le >> 24) & 31) as u32;
                let ov = (oe >> 32) + seq_bits(c, &mut used, ob);
                // A base under 2^17 plus at most 16 bits: no wrap.
                let mlv = ((me >> 32) as u32).wrapping_add(seq_bits(c, &mut used, mb) as u32);
                // At most 7 + 31 + 16 bits are taken by now; with the rest of the sequence's, more than 63 may be.
                if ob + mb + lb >= 31 {
                    seq_reload(&mut c, &mut ip, &mut used, src);
                }
                let llv = ((le >> 32) as u32).wrapping_add(seq_bits(c, &mut used, lb) as u32);
                sl = ((le & 0xffff) + seq_bits(c, &mut used, ((le >> 16) & 15) as u32)) as usize & 511;
                sm = ((me & 0xffff) + seq_bits(c, &mut used, ((me >> 16) & 15) as u32)) as usize & 511;
                so = ((oe & 0xffff) + seq_bits(c, &mut used, ((oe >> 16) & 15) as u32)) as usize & 511;
                seq_reload(&mut c, &mut ip, &mut used, src);
                let off = repeat_offset(ov, llv, &mut rp);
                w = exec(o, lits, w, lp, llv as usize, mlv as usize, off, end, lit_len, floor, window, block_cap)?;
                lp = lp.wrapping_add(llv as usize);
                i += 1;
            }
            r.pos = 8 * ip + 64 - used as usize;
        }
        while i < nseq {
            let oc = ot.sym[so] as u32 & 31;
            let lc = lt.sym[sl] as usize & 63;
            let mc = mt.sym[sm] as usize & 63;
            let ov = (1u64 << oc) + r.read(oc);
            let mlv = ML_BASE[mc] + r.read(ML_BITS[mc]) as u32;
            let llv = LL_BASE[lc] + r.read(LL_BITS[lc]) as u32;
            if i + 1 < nseq {
                sl = (lt.base[sl] as usize + r.read(lt.bits[sl] as u32) as usize) & 511;
                sm = (mt.base[sm] as usize + r.read(mt.bits[sm] as u32) as usize) & 511;
                so = (ot.base[so] as usize + r.read(ot.bits[so] as u32) as usize) & 511;
            }
            let off = repeat_offset(ov, llv, &mut rp);
            w = exec(o, lits, w, lp, llv as usize, mlv as usize, off, end, lit_len, floor, window, block_cap)?;
            lp += llv as usize;
            i += 1;
        }
        if r.over || r.pos != 0 {
            return Err(bad("a sequences bitstream that does not end exactly"));
        }
        *reps = rp;
        Ok((w, lp))
    }
}

/// Decodes `input`: one or more Zstandard frames and skippable frames, back to back. Fails on malformed input, on a
/// frame that needs a dictionary or a window over 8 MiB, and when the output would exceed `limit` bytes.
pub fn decompress(input: &[u8], limit: usize) -> Result<Vec<u8>, String> {
    let mut out: Vec<u8> = Vec::new();
    let mut decoder = Decoder::new();
    let mut pos = 0usize;
    while pos < input.len() {
        if input.len() - pos < 4 {
            return Err(bad("trailing bytes that are not a frame"));
        }
        let magic = le32(input, pos);
        if magic == FRAME_MAGIC {
            pos = decoder.frame(input, pos + 4, &mut out, limit)?;
        } else if magic & 0xFFFF_FFF0 == 0x184D_2A50 {
            if input.len() - pos < 8 {
                return Err(bad("a skippable frame cut short"));
            }
            let size = le32(input, pos + 4) as usize;
            if size > input.len() - pos - 8 {
                return Err(bad("a skippable frame cut short"));
            }
            pos += 8 + size;
        } else {
            return Err(bad("not a Zstandard frame"));
        }
    }
    Ok(out)
}

const P1: u64 = 0x9E37_79B1_85EB_CA87;
const P2: u64 = 0xC2B2_AE3D_27D4_EB4F;
const P3: u64 = 0x1656_67B1_9E37_79F9;
const P4: u64 = 0x85EB_CA77_C2B2_AE63;
const P5: u64 = 0x27D4_EB2F_1656_67C5;

fn xxh_round(acc: u64, lane: u64) -> u64 {
    acc.wrapping_add(lane.wrapping_mul(P2)).rotate_left(31).wrapping_mul(P1)
}

fn xxh_merge(acc: u64, v: u64) -> u64 {
    (acc ^ xxh_round(0, v)).wrapping_mul(P1).wrapping_add(P4)
}

/// XXH64 with seed 0 (xxhash_spec.md); a frame's checksum is its low 32 bits.
fn xxh64(d: &[u8]) -> u64 {
    let len = d.len();
    let mut i = 0usize;
    let mut h: u64;
    if len >= 32 {
        let mut v1 = P1.wrapping_add(P2);
        let mut v2 = P2;
        let mut v3 = 0u64;
        let mut v4 = 0u64.wrapping_sub(P1);
        while len - i >= 32 {
            v1 = xxh_round(v1, le64(d, i));
            v2 = xxh_round(v2, le64(d, i + 8));
            v3 = xxh_round(v3, le64(d, i + 16));
            v4 = xxh_round(v4, le64(d, i + 24));
            i += 32;
        }
        h = v1
            .rotate_left(1)
            .wrapping_add(v2.rotate_left(7))
            .wrapping_add(v3.rotate_left(12))
            .wrapping_add(v4.rotate_left(18));
        h = xxh_merge(h, v1);
        h = xxh_merge(h, v2);
        h = xxh_merge(h, v3);
        h = xxh_merge(h, v4);
    } else {
        h = P5;
    }
    h = h.wrapping_add(len as u64);
    while len - i >= 8 {
        h ^= xxh_round(0, le64(d, i));
        h = h.rotate_left(27).wrapping_mul(P1).wrapping_add(P4);
        i += 8;
    }
    if len - i >= 4 {
        h ^= (le32(d, i) as u64).wrapping_mul(P1);
        h = h.rotate_left(23).wrapping_mul(P2).wrapping_add(P3);
        i += 4;
    }
    while i < len {
        h ^= (d[i] as u64).wrapping_mul(P5);
        h = h.rotate_left(11).wrapping_mul(P1);
        i += 1;
    }
    h ^= h >> 33;
    h = h.wrapping_mul(P2);
    h ^= h >> 29;
    h = h.wrapping_mul(P3);
    h ^= h >> 32;
    h
}
