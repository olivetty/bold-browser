// Copyright 2026 olivetty (https://github.com/olivetty)
// SPDX-License-Identifier: AGPL-3.0-only

//! ChaCha20 and Poly1305 as an AEAD (RFC 8439), the cipher suite TLS_CHACHA20_POLY1305_SHA256 of TLS 1.3.
//! Poly1305 uses five limbs of 26 bits, as in poly1305-donna (public domain).

fn le32(b: &[u8], i: usize) -> u32 {
    u32::from_le_bytes([b[i], b[i + 1], b[i + 2], b[i + 3]])
}

fn quarter(s: &mut [u32; 16], a: usize, b: usize, c: usize, d: usize) {
    s[a] = s[a].wrapping_add(s[b]);
    s[d] = (s[d] ^ s[a]).rotate_left(16);
    s[c] = s[c].wrapping_add(s[d]);
    s[b] = (s[b] ^ s[c]).rotate_left(12);
    s[a] = s[a].wrapping_add(s[b]);
    s[d] = (s[d] ^ s[a]).rotate_left(8);
    s[c] = s[c].wrapping_add(s[d]);
    s[b] = (s[b] ^ s[c]).rotate_left(7);
}

pub fn block(key: &[u8; 32], counter: u32, nonce: &[u8; 12]) -> [u8; 64] {
    let mut s = [0u32; 16];
    s[0] = 0x61707865;
    s[1] = 0x3320646e;
    s[2] = 0x79622d32;
    s[3] = 0x6b206574;
    let mut i = 0;
    while i < 8 {
        s[4 + i] = le32(key, 4 * i);
        i += 1;
    }
    s[12] = counter;
    s[13] = le32(nonce, 0);
    s[14] = le32(nonce, 4);
    s[15] = le32(nonce, 8);
    let mut w = s;
    let mut round = 0;
    while round < 10 {
        quarter(&mut w, 0, 4, 8, 12);
        quarter(&mut w, 1, 5, 9, 13);
        quarter(&mut w, 2, 6, 10, 14);
        quarter(&mut w, 3, 7, 11, 15);
        quarter(&mut w, 0, 5, 10, 15);
        quarter(&mut w, 1, 6, 11, 12);
        quarter(&mut w, 2, 7, 8, 13);
        quarter(&mut w, 3, 4, 9, 14);
        round += 1;
    }
    let mut out = [0u8; 64];
    i = 0;
    while i < 16 {
        let v = w[i].wrapping_add(s[i]).to_le_bytes();
        out[4 * i] = v[0];
        out[4 * i + 1] = v[1];
        out[4 * i + 2] = v[2];
        out[4 * i + 3] = v[3];
        i += 1;
    }
    out
}

fn xor_stream(key: &[u8; 32], counter: u32, nonce: &[u8; 12], data: &mut [u8]) {
    let mut ctr = counter;
    let mut off = 0;
    while off < data.len() {
        let ks = block(key, ctr, nonce);
        let mut k = 0;
        while k < 64 && off + k < data.len() {
            data[off + k] ^= ks[k];
            k += 1;
        }
        off += k;
        ctr = ctr.wrapping_add(1);
    }
}

pub fn poly1305(key: &[u8; 32], message: &[u8]) -> [u8; 16] {
    let mask: u64 = 0x3ffffff;
    let r0 = (le32(key, 0) as u64) & 0x3ffffff;
    let r1 = ((le32(key, 3) >> 2) as u64) & 0x3ffff03;
    let r2 = ((le32(key, 6) >> 4) as u64) & 0x3ffc0ff;
    let r3 = ((le32(key, 9) >> 6) as u64) & 0x3f03fff;
    let r4 = ((le32(key, 12) >> 8) as u64) & 0x00fffff;
    let s1 = r1 * 5;
    let s2 = r2 * 5;
    let s3 = r3 * 5;
    let s4 = r4 * 5;
    let mut h0: u64 = 0;
    let mut h1: u64 = 0;
    let mut h2: u64 = 0;
    let mut h3: u64 = 0;
    let mut h4: u64 = 0;
    let mut off = 0;
    while off < message.len() {
        let mut m = [0u8; 16];
        let mut n = 0;
        while n < 16 && off + n < message.len() {
            m[n] = message[off + n];
            n += 1;
        }
        let mut hibit: u64 = 1 << 24;
        if n < 16 {
            m[n] = 1;
            hibit = 0;
        }
        off += n;
        h0 += (le32(&m, 0) as u64) & mask;
        h1 += ((le32(&m, 3) >> 2) as u64) & mask;
        h2 += ((le32(&m, 6) >> 4) as u64) & mask;
        h3 += ((le32(&m, 9) >> 6) as u64) & mask;
        h4 += ((le32(&m, 12) >> 8) as u64) | hibit;
        let d0 = h0 * r0 + h1 * s4 + h2 * s3 + h3 * s2 + h4 * s1;
        let mut d1 = h0 * r1 + h1 * r0 + h2 * s4 + h3 * s3 + h4 * s2;
        let mut d2 = h0 * r2 + h1 * r1 + h2 * r0 + h3 * s4 + h4 * s3;
        let mut d3 = h0 * r3 + h1 * r2 + h2 * r1 + h3 * r0 + h4 * s4;
        let mut d4 = h0 * r4 + h1 * r3 + h2 * r2 + h3 * r1 + h4 * r0;
        let mut c = d0 >> 26;
        h0 = d0 & mask;
        d1 += c;
        c = d1 >> 26;
        h1 = d1 & mask;
        d2 += c;
        c = d2 >> 26;
        h2 = d2 & mask;
        d3 += c;
        c = d3 >> 26;
        h3 = d3 & mask;
        d4 += c;
        c = d4 >> 26;
        h4 = d4 & mask;
        h0 += c * 5;
        c = h0 >> 26;
        h0 &= mask;
        h1 += c;
    }
    // Full carry, then h - p if that is not negative.
    let mut c = h1 >> 26;
    h1 &= mask;
    h2 += c;
    c = h2 >> 26;
    h2 &= mask;
    h3 += c;
    c = h3 >> 26;
    h3 &= mask;
    h4 += c;
    c = h4 >> 26;
    h4 &= mask;
    h0 += c * 5;
    c = h0 >> 26;
    h0 &= mask;
    h1 += c;
    let mut g0 = h0 + 5;
    c = g0 >> 26;
    g0 &= mask;
    let mut g1 = h1 + c;
    c = g1 >> 26;
    g1 &= mask;
    let mut g2 = h2 + c;
    c = g2 >> 26;
    g2 &= mask;
    let mut g3 = h3 + c;
    c = g3 >> 26;
    g3 &= mask;
    let g4 = h4 + c;
    // g4 >= 2^26 exactly when h >= p: then the result is g.
    let use_g = (g4 >> 26) & 1;
    let pick = 0u64.wrapping_sub(use_g);
    h0 = (h0 & !pick) | (g0 & pick);
    h1 = (h1 & !pick) | (g1 & pick);
    h2 = (h2 & !pick) | (g2 & pick);
    h3 = (h3 & !pick) | (g3 & pick);
    h4 = (h4 & !pick) | ((g4 & mask) & pick);
    // h mod 2^128, plus s.
    let w0 = (h0 | (h1 << 26)) & 0xffffffff;
    let w1 = ((h1 >> 6) | (h2 << 20)) & 0xffffffff;
    let w2 = ((h2 >> 12) | (h3 << 14)) & 0xffffffff;
    let w3 = ((h3 >> 18) | (h4 << 8)) & 0xffffffff;
    let mut f = w0 + (le32(key, 16) as u64);
    let o0 = (f & 0xffffffff) as u32;
    f = w1 + (le32(key, 20) as u64) + (f >> 32);
    let o1 = (f & 0xffffffff) as u32;
    f = w2 + (le32(key, 24) as u64) + (f >> 32);
    let o2 = (f & 0xffffffff) as u32;
    f = w3 + (le32(key, 28) as u64) + (f >> 32);
    let o3 = (f & 0xffffffff) as u32;
    let mut out = [0u8; 16];
    let parts = [o0, o1, o2, o3];
    let mut i = 0;
    while i < 4 {
        let b = parts[i].to_le_bytes();
        out[4 * i] = b[0];
        out[4 * i + 1] = b[1];
        out[4 * i + 2] = b[2];
        out[4 * i + 3] = b[3];
        i += 1;
    }
    out
}

fn pad16(m: &mut Vec<u8>) {
    while m.len() % 16 != 0 {
        m.push(0);
    }
}

fn tag(key: &[u8; 32], nonce: &[u8; 12], aad: &[u8], ciphertext: &[u8]) -> [u8; 16] {
    let otk_block = block(key, 0, nonce);
    let mut otk = [0u8; 32];
    let mut i = 0;
    while i < 32 {
        otk[i] = otk_block[i];
        i += 1;
    }
    let mut m = Vec::with_capacity(aad.len() + ciphertext.len() + 48);
    m.extend_from_slice(aad);
    pad16(&mut m);
    m.extend_from_slice(ciphertext);
    pad16(&mut m);
    m.extend_from_slice(&(aad.len() as u64).to_le_bytes());
    m.extend_from_slice(&(ciphertext.len() as u64).to_le_bytes());
    poly1305(&otk, &m)
}

/// The ciphertext followed by the 16-byte tag.
pub fn seal(key: &[u8; 32], nonce: &[u8; 12], aad: &[u8], plaintext: &[u8]) -> Vec<u8> {
    let mut out = plaintext.to_vec();
    xor_stream(key, 1, nonce, &mut out);
    let t = tag(key, nonce, aad, &out);
    out.extend_from_slice(&t);
    out
}

/// The plaintext, or `None` if the tag does not match.
pub fn open(key: &[u8; 32], nonce: &[u8; 12], aad: &[u8], sealed: &[u8]) -> Option<Vec<u8>> {
    if sealed.len() < 16 {
        return None;
    }
    let n = sealed.len() - 16;
    let expected = tag(key, nonce, aad, &sealed[..n]);
    let mut diff = 0u8;
    let mut i = 0;
    while i < 16 {
        diff |= expected[i] ^ sealed[n + i];
        i += 1;
    }
    if diff != 0 {
        return None;
    }
    let mut out = sealed[..n].to_vec();
    xor_stream(key, 1, nonce, &mut out);
    Some(out)
}
