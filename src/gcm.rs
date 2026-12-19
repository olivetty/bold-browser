// Copyright 2026 olivetty (https://github.com/olivetty)
// SPDX-License-Identifier: AGPL-3.0-only

//! AES-GCM (NIST SP 800-38D) with AES-128 or AES-256, for TLS_AES_128_GCM_SHA256, TLS_AES_256_GCM_SHA384 and the
//! ECDHE suites of TLS 1.2. The block cipher is pqc-rattle's bitsliced AES (third_party/pqc-rattle/aes): no table and
//! no branch on the key or the data, four blocks at a time. GHASH follows BearSSL's ghash_ctmul64.c (Thomas Pornin,
//! MIT licence): products in GF(2)[X] made from ordinary 64-bit multiplications of numbers with holes between their
//! bits, so no branch or memory address depends on the key or the data either.

/// The product of x and y as polynomials over GF(2), cut to 64 bits: each factor is split into four with holes of
/// three bits between the ones kept, so the carries of an integer product never reach a bit that is kept.
fn bmul64(x: u64, y: u64) -> u64 {
    let m0 = 0x1111111111111111u64;
    let m1 = 0x2222222222222222u64;
    let m2 = 0x4444444444444444u64;
    let m3 = 0x8888888888888888u64;
    let x0 = x & m0;
    let x1 = x & m1;
    let x2 = x & m2;
    let x3 = x & m3;
    let y0 = y & m0;
    let y1 = y & m1;
    let y2 = y & m2;
    let y3 = y & m3;
    let z0 = x0.wrapping_mul(y0) ^ x1.wrapping_mul(y3) ^ x2.wrapping_mul(y2) ^ x3.wrapping_mul(y1);
    let z1 = x0.wrapping_mul(y1) ^ x1.wrapping_mul(y0) ^ x2.wrapping_mul(y3) ^ x3.wrapping_mul(y2);
    let z2 = x0.wrapping_mul(y2) ^ x1.wrapping_mul(y1) ^ x2.wrapping_mul(y0) ^ x3.wrapping_mul(y3);
    let z3 = x0.wrapping_mul(y3) ^ x1.wrapping_mul(y2) ^ x2.wrapping_mul(y1) ^ x3.wrapping_mul(y0);
    (z0 & m0) | (z1 & m1) | (z2 & m2) | (z3 & m3)
}

/// The 64 bits of x in the other order.
fn rev64(x: u64) -> u64 {
    let mut v = x;
    v = ((v & 0x5555555555555555) << 1) | ((v >> 1) & 0x5555555555555555);
    v = ((v & 0x3333333333333333) << 2) | ((v >> 2) & 0x3333333333333333);
    v = ((v & 0x0F0F0F0F0F0F0F0F) << 4) | ((v >> 4) & 0x0F0F0F0F0F0F0F0F);
    v = ((v & 0x00FF00FF00FF00FF) << 8) | ((v >> 8) & 0x00FF00FF00FF00FF);
    v = ((v & 0x0000FFFF0000FFFF) << 16) | ((v >> 16) & 0x0000FFFF0000FFFF);
    (v << 32) | (v >> 32)
}

/// Eight bytes from `at` as a big-endian number; bytes past the end count as zero.
fn be64(data: &[u8], at: usize) -> u64 {
    let mut v = 0u64;
    let mut i = 0;
    while i < 8 {
        let b = if at + i < data.len() { data[at + i] } else { 0 };
        v = (v << 8) | (b as u64);
        i += 1;
    }
    v
}

pub struct AesGcm {
    aes: aes::Aes,
    /// The hash key H = AES(K, 0), as BearSSL holds it: h1 its first eight bytes, h0 the last eight.
    h0: u64,
    h1: u64,
}

impl AesGcm {
    /// `key` has 16 bytes (AES-128) or 32 (AES-256); any other length is refused.
    pub fn new(key: &[u8]) -> Option<AesGcm> {
        if key.len() != 16 && key.len() != 32 {
            return None;
        }
        let aes = aes::Aes::new(key);
        let h = aes.encrypt(&[0u8; 16]);
        Some(AesGcm { aes, h0: be64(&h, 8), h1: be64(&h, 0) })
    }

    /// GHASH over `data` padded with zeros to whole blocks, from the state (y1, y0) (ghash_ctmul64.c).
    fn ghash(&self, y: &mut (u64, u64), data: &[u8]) {
        let h0 = self.h0;
        let h1 = self.h1;
        let h0r = rev64(h0);
        let h1r = rev64(h1);
        let h2 = h0 ^ h1;
        let h2r = h0r ^ h1r;
        let mut y1 = y.0;
        let mut y0 = y.1;
        let mut at = 0;
        while at < data.len() {
            y1 ^= be64(data, at);
            y0 ^= be64(data, at + 8);
            at += 16;
            let y0r = rev64(y0);
            let y1r = rev64(y1);
            let y2 = y0 ^ y1;
            let y2r = y0r ^ y1r;
            let z0 = bmul64(y0, h0);
            let z1 = bmul64(y1, h1);
            let mut z2 = bmul64(y2, h2);
            let mut z0h = bmul64(y0r, h0r);
            let mut z1h = bmul64(y1r, h1r);
            let mut z2h = bmul64(y2r, h2r);
            z2 ^= z0 ^ z1;
            z2h ^= z0h ^ z1h;
            z0h = rev64(z0h) >> 1;
            z1h = rev64(z1h) >> 1;
            z2h = rev64(z2h) >> 1;
            let mut v0 = z0;
            let mut v1 = z0h ^ z2;
            let mut v2 = z1 ^ z2h;
            let mut v3 = z1h;
            v3 = (v3 << 1) | (v2 >> 63);
            v2 = (v2 << 1) | (v1 >> 63);
            v1 = (v1 << 1) | (v0 >> 63);
            v0 <<= 1;
            v2 ^= v0 ^ (v0 >> 1) ^ (v0 >> 2) ^ (v0 >> 7);
            v1 ^= (v0 << 63) ^ (v0 << 62) ^ (v0 << 57);
            v3 ^= v1 ^ (v1 >> 1) ^ (v1 >> 2) ^ (v1 >> 7);
            v2 ^= (v1 << 63) ^ (v1 << 62) ^ (v1 << 57);
            y0 = v2;
            y1 = v3;
        }
        y.0 = y1;
        y.1 = y0;
    }

    /// XORs the key stream from counter 2 on into `data`, four blocks at a time.
    fn ctr(&self, nonce: &[u8; 12], data: &mut [u8]) {
        let mut counter: u32 = 2;
        let mut off = 0;
        while off < data.len() {
            let mut four = [0u8; 64];
            let mut q = 0;
            while q < 4 {
                let mut k = 0;
                while k < 12 {
                    four[16 * q + k] = nonce[k];
                    k += 1;
                }
                let c = counter.wrapping_add(q as u32).to_be_bytes();
                four[16 * q + 12] = c[0];
                four[16 * q + 13] = c[1];
                four[16 * q + 14] = c[2];
                four[16 * q + 15] = c[3];
                q += 1;
            }
            self.aes.encrypt4(&mut four);
            let mut k = 0;
            while k < 64 && off + k < data.len() {
                data[off + k] ^= four[k];
                k += 1;
            }
            off += 64;
            counter = counter.wrapping_add(4);
        }
    }

    fn tag(&self, nonce: &[u8; 12], aad: &[u8], ciphertext: &[u8]) -> [u8; 16] {
        let mut y = (0u64, 0u64);
        self.ghash(&mut y, aad);
        self.ghash(&mut y, ciphertext);
        let mut lengths = [0u8; 16];
        let a = ((aad.len() as u64) * 8).to_be_bytes();
        let c = ((ciphertext.len() as u64) * 8).to_be_bytes();
        let mut i = 0;
        while i < 8 {
            lengths[i] = a[i];
            lengths[8 + i] = c[i];
            i += 1;
        }
        self.ghash(&mut y, &lengths);
        let mut j0 = [0u8; 16];
        i = 0;
        while i < 12 {
            j0[i] = nonce[i];
            i += 1;
        }
        j0[15] = 1;
        let e = self.aes.encrypt(&j0);
        let s1 = y.0.to_be_bytes();
        let s0 = y.1.to_be_bytes();
        let mut t = [0u8; 16];
        i = 0;
        while i < 8 {
            t[i] = s1[i] ^ e[i];
            t[8 + i] = s0[i] ^ e[8 + i];
            i += 1;
        }
        t
    }

    pub fn seal(&self, nonce: &[u8; 12], aad: &[u8], plaintext: &[u8]) -> Vec<u8> {
        let mut out = plaintext.to_vec();
        self.ctr(nonce, &mut out);
        let t = self.tag(nonce, aad, &out);
        out.extend_from_slice(&t);
        out
    }

    pub fn open(&self, nonce: &[u8; 12], aad: &[u8], sealed: &[u8]) -> Option<Vec<u8>> {
        if sealed.len() < 16 {
            return None;
        }
        let n = sealed.len() - 16;
        let expected = self.tag(nonce, aad, &sealed[..n]);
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
        self.ctr(nonce, &mut out);
        Some(out)
    }
}
