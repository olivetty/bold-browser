// Copyright 2026 olivetty (https://github.com/olivetty)
// SPDX-License-Identifier: AGPL-3.0-only

//! SHA-256 (FIPS 180-4), HMAC (RFC 2104) and HKDF (RFC 5869), as TLS 1.3 uses them (RFC 8446, section 7.1).

const K: [u32; 64] = [
    0x428a2f98, 0x71374491, 0xb5c0fbcf, 0xe9b5dba5, 0x3956c25b, 0x59f111f1, 0x923f82a4, 0xab1c5ed5, 0xd807aa98,
    0x12835b01, 0x243185be, 0x550c7dc3, 0x72be5d74, 0x80deb1fe, 0x9bdc06a7, 0xc19bf174, 0xe49b69c1, 0xefbe4786,
    0x0fc19dc6, 0x240ca1cc, 0x2de92c6f, 0x4a7484aa, 0x5cb0a9dc, 0x76f988da, 0x983e5152, 0xa831c66d, 0xb00327c8,
    0xbf597fc7, 0xc6e00bf3, 0xd5a79147, 0x06ca6351, 0x14292967, 0x27b70a85, 0x2e1b2138, 0x4d2c6dfc, 0x53380d13,
    0x650a7354, 0x766a0abb, 0x81c2c92e, 0x92722c85, 0xa2bfe8a1, 0xa81a664b, 0xc24b8b70, 0xc76c51a3, 0xd192e819,
    0xd6990624, 0xf40e3585, 0x106aa070, 0x19a4c116, 0x1e376c08, 0x2748774c, 0x34b0bcb5, 0x391c0cb3, 0x4ed8aa4a,
    0x5b9cca4f, 0x682e6ff3, 0x748f82ee, 0x78a5636f, 0x84c87814, 0x8cc70208, 0x90befffa, 0xa4506ceb, 0xbef9a3f7,
    0xc67178f2,
];

pub struct Sha256 {
    h: [u32; 8],
    block: [u8; 64],
    used: usize,
    length: u64,
}

impl Sha256 {
    pub fn new() -> Sha256 {
        Sha256 {
            h: [0x6a09e667, 0xbb67ae85, 0x3c6ef372, 0xa54ff53a, 0x510e527f, 0x9b05688c, 0x1f83d9ab, 0x5be0cd19],
            block: [0; 64],
            used: 0,
            length: 0,
        }
    }

    fn feed(&mut self, data: &[u8]) {
        let mut i = 0;
        while i < data.len() {
            self.block[self.used] = data[i];
            self.used += 1;
            i += 1;
            if self.used == 64 {
                self.compress();
                self.used = 0;
            }
        }
    }

    pub fn update(&mut self, data: &[u8]) {
        self.feed(data);
        self.length = self.length.wrapping_add(data.len() as u64);
    }

    fn compress(&mut self) {
        let mut w = [0u32; 64];
        let mut t = 0;
        while t < 16 {
            w[t] = u32::from_be_bytes([self.block[4 * t], self.block[4 * t + 1], self.block[4 * t + 2], self.block[4 * t + 3]]);
            t += 1;
        }
        while t < 64 {
            let s0 = w[t - 15].rotate_right(7) ^ w[t - 15].rotate_right(18) ^ (w[t - 15] >> 3);
            let s1 = w[t - 2].rotate_right(17) ^ w[t - 2].rotate_right(19) ^ (w[t - 2] >> 10);
            w[t] = w[t - 16].wrapping_add(s0).wrapping_add(w[t - 7]).wrapping_add(s1);
            t += 1;
        }
        let mut a = self.h[0];
        let mut b = self.h[1];
        let mut c = self.h[2];
        let mut d = self.h[3];
        let mut e = self.h[4];
        let mut f = self.h[5];
        let mut g = self.h[6];
        let mut hh = self.h[7];
        t = 0;
        while t < 64 {
            let s1 = e.rotate_right(6) ^ e.rotate_right(11) ^ e.rotate_right(25);
            let ch = (e & f) ^ (!e & g);
            let t1 = hh.wrapping_add(s1).wrapping_add(ch).wrapping_add(K[t]).wrapping_add(w[t]);
            let s0 = a.rotate_right(2) ^ a.rotate_right(13) ^ a.rotate_right(22);
            let maj = (a & b) ^ (a & c) ^ (b & c);
            let t2 = s0.wrapping_add(maj);
            hh = g;
            g = f;
            f = e;
            e = d.wrapping_add(t1);
            d = c;
            c = b;
            b = a;
            a = t1.wrapping_add(t2);
            t += 1;
        }
        self.h[0] = self.h[0].wrapping_add(a);
        self.h[1] = self.h[1].wrapping_add(b);
        self.h[2] = self.h[2].wrapping_add(c);
        self.h[3] = self.h[3].wrapping_add(d);
        self.h[4] = self.h[4].wrapping_add(e);
        self.h[5] = self.h[5].wrapping_add(f);
        self.h[6] = self.h[6].wrapping_add(g);
        self.h[7] = self.h[7].wrapping_add(hh);
    }

    pub fn finish(mut self) -> [u8; 32] {
        let bits = self.length.wrapping_mul(8);
        let mut pad = [0u8; 72];
        pad[0] = 0x80;
        // Pad to 56 bytes past a block boundary, then the length in bits.
        let zeros = if self.used < 56 { 55 - self.used } else { 119 - self.used };
        let lb = bits.to_be_bytes();
        let mut k = 0;
        while k < 8 {
            pad[1 + zeros + k] = lb[k];
            k += 1;
        }
        let n = 1 + zeros + 8;
        self.feed(&pad[..n]);
        let mut out = [0u8; 32];
        let mut i = 0;
        while i < 8 {
            let v = self.h[i].to_be_bytes();
            out[4 * i] = v[0];
            out[4 * i + 1] = v[1];
            out[4 * i + 2] = v[2];
            out[4 * i + 3] = v[3];
            i += 1;
        }
        out
    }
}

pub fn sha256(data: &[u8]) -> [u8; 32] {
    let mut h = Sha256::new();
    h.update(data);
    h.finish()
}

pub fn hmac(key: &[u8], message: &[u8]) -> [u8; 32] {
    let mut k = [0u8; 64];
    if key.len() > 64 {
        let d = sha256(key);
        let mut i = 0;
        while i < 32 {
            k[i] = d[i];
            i += 1;
        }
    } else {
        let mut i = 0;
        while i < key.len() {
            k[i] = key[i];
            i += 1;
        }
    }
    let mut inner_pad = [0u8; 64];
    let mut outer_pad = [0u8; 64];
    let mut i = 0;
    while i < 64 {
        inner_pad[i] = k[i] ^ 0x36;
        outer_pad[i] = k[i] ^ 0x5c;
        i += 1;
    }
    let mut h = Sha256::new();
    h.update(&inner_pad);
    h.update(message);
    let inner = h.finish();
    let mut h = Sha256::new();
    h.update(&outer_pad);
    h.update(&inner);
    h.finish()
}

pub fn hkdf_extract(salt: &[u8], input: &[u8]) -> [u8; 32] {
    hmac(salt, input)
}

pub fn hkdf_expand(prk: &[u8], info: &[u8], length: usize) -> Vec<u8> {
    let mut out = Vec::new();
    let mut previous: Vec<u8> = Vec::new();
    let mut counter: u8 = 1;
    while out.len() < length {
        let mut m = previous.clone();
        m.extend_from_slice(info);
        m.push(counter);
        let block = hmac(prk, &m);
        previous = block.to_vec();
        out.extend_from_slice(&block);
        counter = counter.wrapping_add(1);
    }
    out.truncate(length);
    out
}

/// HKDF-Expand-Label of RFC 8446, section 7.1.
pub fn expand_label(secret: &[u8], label: &[u8], context: &[u8], length: usize) -> Vec<u8> {
    let mut info = Vec::new();
    info.push((length >> 8) as u8);
    info.push((length & 0xff) as u8);
    info.push((6 + label.len()) as u8);
    info.extend_from_slice(b"tls13 ");
    info.extend_from_slice(label);
    info.push(context.len() as u8);
    info.extend_from_slice(context);
    hkdf_expand(secret, &info, length)
}

/// The PRF of TLS 1.2 (RFC 5246, section 5) with SHA-256: P_SHA256(secret, label + seed), cut to `length`.
pub fn prf(secret: &[u8], label: &[u8], seed: &[u8], length: usize) -> Vec<u8> {
    let mut label_seed = label.to_vec();
    label_seed.extend_from_slice(seed);
    let mut out = Vec::new();
    // A(1) = HMAC(secret, A(0)), with A(0) the label and seed.
    let mut a = hmac(secret, &label_seed);
    while out.len() < length {
        let mut m = a.to_vec();
        m.extend_from_slice(&label_seed);
        out.extend_from_slice(&hmac(secret, &m));
        a = hmac(secret, &a);
    }
    out.truncate(length);
    out
}
