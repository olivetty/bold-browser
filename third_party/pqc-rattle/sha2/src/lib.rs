// SHA-256, SHA-512 (FIPS 180-4), HMAC (FIPS 198-1) and MGF1 (RFC 8017).
//
// Plain loops and fixed-size arrays only, so the file builds with both
// rustc and the Rattle Rust dialect.

const K256: [u32; 64] = [
    0x428a2f98, 0x71374491, 0xb5c0fbcf, 0xe9b5dba5, 0x3956c25b, 0x59f111f1, 0x923f82a4, 0xab1c5ed5,
    0xd807aa98, 0x12835b01, 0x243185be, 0x550c7dc3, 0x72be5d74, 0x80deb1fe, 0x9bdc06a7, 0xc19bf174,
    0xe49b69c1, 0xefbe4786, 0x0fc19dc6, 0x240ca1cc, 0x2de92c6f, 0x4a7484aa, 0x5cb0a9dc, 0x76f988da,
    0x983e5152, 0xa831c66d, 0xb00327c8, 0xbf597fc7, 0xc6e00bf3, 0xd5a79147, 0x06ca6351, 0x14292967,
    0x27b70a85, 0x2e1b2138, 0x4d2c6dfc, 0x53380d13, 0x650a7354, 0x766a0abb, 0x81c2c92e, 0x92722c85,
    0xa2bfe8a1, 0xa81a664b, 0xc24b8b70, 0xc76c51a3, 0xd192e819, 0xd6990624, 0xf40e3585, 0x106aa070,
    0x19a4c116, 0x1e376c08, 0x2748774c, 0x34b0bcb5, 0x391c0cb3, 0x4ed8aa4a, 0x5b9cca4f, 0x682e6ff3,
    0x748f82ee, 0x78a5636f, 0x84c87814, 0x8cc70208, 0x90befffa, 0xa4506ceb, 0xbef9a3f7, 0xc67178f2,
];

const K512: [u64; 80] = [
    0x428a2f98d728ae22, 0x7137449123ef65cd, 0xb5c0fbcfec4d3b2f, 0xe9b5dba58189dbbc,
    0x3956c25bf348b538, 0x59f111f1b605d019, 0x923f82a4af194f9b, 0xab1c5ed5da6d8118,
    0xd807aa98a3030242, 0x12835b0145706fbe, 0x243185be4ee4b28c, 0x550c7dc3d5ffb4e2,
    0x72be5d74f27b896f, 0x80deb1fe3b1696b1, 0x9bdc06a725c71235, 0xc19bf174cf692694,
    0xe49b69c19ef14ad2, 0xefbe4786384f25e3, 0x0fc19dc68b8cd5b5, 0x240ca1cc77ac9c65,
    0x2de92c6f592b0275, 0x4a7484aa6ea6e483, 0x5cb0a9dcbd41fbd4, 0x76f988da831153b5,
    0x983e5152ee66dfab, 0xa831c66d2db43210, 0xb00327c898fb213f, 0xbf597fc7beef0ee4,
    0xc6e00bf33da88fc2, 0xd5a79147930aa725, 0x06ca6351e003826f, 0x142929670a0e6e70,
    0x27b70a8546d22ffc, 0x2e1b21385c26c926, 0x4d2c6dfc5ac42aed, 0x53380d139d95b3df,
    0x650a73548baf63de, 0x766a0abb3c77b2a8, 0x81c2c92e47edaee6, 0x92722c851482353b,
    0xa2bfe8a14cf10364, 0xa81a664bbc423001, 0xc24b8b70d0f89791, 0xc76c51a30654be30,
    0xd192e819d6ef5218, 0xd69906245565a910, 0xf40e35855771202a, 0x106aa07032bbd1b8,
    0x19a4c116b8d2d0c8, 0x1e376c085141ab53, 0x2748774cdf8eeb99, 0x34b0bcb5e19b48a8,
    0x391c0cb3c5c95a63, 0x4ed8aa4ae3418acb, 0x5b9cca4f7763e373, 0x682e6ff3d6b2b8a3,
    0x748f82ee5defb2fc, 0x78a5636f43172f60, 0x84c87814a1f0ab72, 0x8cc702081a6439ec,
    0x90befffa23631e28, 0xa4506cebde82bde9, 0xbef9a3f7b2c67915, 0xc67178f2e372532b,
    0xca273eceea26619c, 0xd186b8c721c0c207, 0xeada7dd6cde0eb1e, 0xf57d4f7fee6ed178,
    0x06f067aa72176fba, 0x0a637dc5a2c898a6, 0x113f9804bef90dae, 0x1b710b35131c471b,
    0x28db77f523047d84, 0x32caab7b40c72493, 0x3c9ebe0a15c9bebc, 0x431d67c49c100d4c,
    0x4cc5d4becb3e42b6, 0x597f299cfc657e2a, 0x5fcb6fab3ad6faec, 0x6c44198c4a475817,
];

fn rotr32(x: u32, n: u32) -> u32 {
    (x >> n) | (x << (32 - n))
}

fn rotr64(x: u64, n: u32) -> u64 {
    (x >> n) | (x << (64 - n))
}

fn compress256(h: &mut [u32; 8], block: &[u8; 64]) {
    let mut w = [0u32; 64];
    let mut i = 0;
    while i < 16 {
        w[i] = ((block[4 * i] as u32) << 24)
            | ((block[4 * i + 1] as u32) << 16)
            | ((block[4 * i + 2] as u32) << 8)
            | (block[4 * i + 3] as u32);
        i += 1;
    }
    while i < 64 {
        let s0 = rotr32(w[i - 15], 7) ^ rotr32(w[i - 15], 18) ^ (w[i - 15] >> 3);
        let s1 = rotr32(w[i - 2], 17) ^ rotr32(w[i - 2], 19) ^ (w[i - 2] >> 10);
        w[i] = w[i - 16].wrapping_add(s0).wrapping_add(w[i - 7]).wrapping_add(s1);
        i += 1;
    }
    let mut a = h[0];
    let mut b = h[1];
    let mut c = h[2];
    let mut d = h[3];
    let mut e = h[4];
    let mut f = h[5];
    let mut g = h[6];
    let mut hh = h[7];
    i = 0;
    while i < 64 {
        let s1 = rotr32(e, 6) ^ rotr32(e, 11) ^ rotr32(e, 25);
        let ch = (e & f) ^ (!e & g);
        let t1 = hh.wrapping_add(s1).wrapping_add(ch).wrapping_add(K256[i]).wrapping_add(w[i]);
        let s0 = rotr32(a, 2) ^ rotr32(a, 13) ^ rotr32(a, 22);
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
        i += 1;
    }
    h[0] = h[0].wrapping_add(a);
    h[1] = h[1].wrapping_add(b);
    h[2] = h[2].wrapping_add(c);
    h[3] = h[3].wrapping_add(d);
    h[4] = h[4].wrapping_add(e);
    h[5] = h[5].wrapping_add(f);
    h[6] = h[6].wrapping_add(g);
    h[7] = h[7].wrapping_add(hh);
}

fn compress512(h: &mut [u64; 8], block: &[u8; 128]) {
    let mut w = [0u64; 80];
    let mut i = 0;
    while i < 16 {
        let mut v = 0u64;
        let mut j = 0;
        while j < 8 {
            v = (v << 8) | (block[8 * i + j] as u64);
            j += 1;
        }
        w[i] = v;
        i += 1;
    }
    while i < 80 {
        let s0 = rotr64(w[i - 15], 1) ^ rotr64(w[i - 15], 8) ^ (w[i - 15] >> 7);
        let s1 = rotr64(w[i - 2], 19) ^ rotr64(w[i - 2], 61) ^ (w[i - 2] >> 6);
        w[i] = w[i - 16].wrapping_add(s0).wrapping_add(w[i - 7]).wrapping_add(s1);
        i += 1;
    }
    let mut a = h[0];
    let mut b = h[1];
    let mut c = h[2];
    let mut d = h[3];
    let mut e = h[4];
    let mut f = h[5];
    let mut g = h[6];
    let mut hh = h[7];
    i = 0;
    while i < 80 {
        let s1 = rotr64(e, 14) ^ rotr64(e, 18) ^ rotr64(e, 41);
        let ch = (e & f) ^ (!e & g);
        let t1 = hh.wrapping_add(s1).wrapping_add(ch).wrapping_add(K512[i]).wrapping_add(w[i]);
        let s0 = rotr64(a, 28) ^ rotr64(a, 34) ^ rotr64(a, 39);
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
        i += 1;
    }
    h[0] = h[0].wrapping_add(a);
    h[1] = h[1].wrapping_add(b);
    h[2] = h[2].wrapping_add(c);
    h[3] = h[3].wrapping_add(d);
    h[4] = h[4].wrapping_add(e);
    h[5] = h[5].wrapping_add(f);
    h[6] = h[6].wrapping_add(g);
    h[7] = h[7].wrapping_add(hh);
}

#[derive(Clone, Copy)]
pub struct Sha256 {
    h: [u32; 8],
    buf: [u8; 64],
    pos: usize,
    len: u64,
}

impl Sha256 {
    pub fn new() -> Sha256 {
        Sha256 {
            h: [
                0x6a09e667, 0xbb67ae85, 0x3c6ef372, 0xa54ff53a, 0x510e527f, 0x9b05688c, 0x1f83d9ab,
                0x5be0cd19,
            ],
            buf: [0u8; 64],
            pos: 0,
            len: 0,
        }
    }

    pub fn update(&mut self, data: &[u8]) {
        let mut i = 0;
        while i < data.len() {
            self.buf[self.pos] = data[i];
            self.pos += 1;
            if self.pos == 64 {
                compress256(&mut self.h, &self.buf);
                self.pos = 0;
            }
            i += 1;
        }
        self.len = self.len.wrapping_add(data.len() as u64);
    }

    pub fn finalize(&mut self) -> [u8; 32] {
        let bits = self.len.wrapping_mul(8);
        self.buf[self.pos] = 0x80;
        self.pos += 1;
        if self.pos > 56 {
            while self.pos < 64 {
                self.buf[self.pos] = 0;
                self.pos += 1;
            }
            compress256(&mut self.h, &self.buf);
            self.pos = 0;
        }
        while self.pos < 56 {
            self.buf[self.pos] = 0;
            self.pos += 1;
        }
        let mut i = 0;
        while i < 8 {
            self.buf[56 + i] = (bits >> (8 * (7 - i) as u32)) as u8;
            i += 1;
        }
        compress256(&mut self.h, &self.buf);
        self.pos = 0;
        let mut out = [0u8; 32];
        i = 0;
        while i < 8 {
            out[4 * i] = (self.h[i] >> 24) as u8;
            out[4 * i + 1] = (self.h[i] >> 16) as u8;
            out[4 * i + 2] = (self.h[i] >> 8) as u8;
            out[4 * i + 3] = self.h[i] as u8;
            i += 1;
        }
        out
    }
}

#[derive(Clone, Copy)]
pub struct Sha512 {
    h: [u64; 8],
    buf: [u8; 128],
    pos: usize,
    len: u64,
}

impl Sha512 {
    pub fn new() -> Sha512 {
        Sha512 {
            h: [
                0x6a09e667f3bcc908,
                0xbb67ae8584caa73b,
                0x3c6ef372fe94f82b,
                0xa54ff53a5f1d36f1,
                0x510e527fade682d1,
                0x9b05688c2b3e6c1f,
                0x1f83d9abfb41bd6b,
                0x5be0cd19137e2179,
            ],
            buf: [0u8; 128],
            pos: 0,
            len: 0,
        }
    }

    pub fn update(&mut self, data: &[u8]) {
        let mut i = 0;
        while i < data.len() {
            self.buf[self.pos] = data[i];
            self.pos += 1;
            if self.pos == 128 {
                compress512(&mut self.h, &self.buf);
                self.pos = 0;
            }
            i += 1;
        }
        self.len = self.len.wrapping_add(data.len() as u64);
    }

    pub fn finalize(&mut self) -> [u8; 64] {
        // Messages are far shorter than 2^61 bytes, so the top 64 bits of
        // the 128-bit length are zero.
        let bits = self.len.wrapping_mul(8);
        self.buf[self.pos] = 0x80;
        self.pos += 1;
        if self.pos > 112 {
            while self.pos < 128 {
                self.buf[self.pos] = 0;
                self.pos += 1;
            }
            compress512(&mut self.h, &self.buf);
            self.pos = 0;
        }
        while self.pos < 120 {
            self.buf[self.pos] = 0;
            self.pos += 1;
        }
        let mut i = 0;
        while i < 8 {
            self.buf[120 + i] = (bits >> (8 * (7 - i) as u32)) as u8;
            i += 1;
        }
        compress512(&mut self.h, &self.buf);
        self.pos = 0;
        let mut out = [0u8; 64];
        i = 0;
        while i < 8 {
            let mut j = 0;
            while j < 8 {
                out[8 * i + j] = (self.h[i] >> (8 * (7 - j) as u32)) as u8;
                j += 1;
            }
            i += 1;
        }
        out
    }
}

pub fn sha256(data: &[u8]) -> [u8; 32] {
    let mut c = Sha256::new();
    c.update(data);
    c.finalize()
}

pub fn sha512(data: &[u8]) -> [u8; 64] {
    let mut c = Sha512::new();
    c.update(data);
    c.finalize()
}

/// HMAC-SHA-256 over the concatenation of `parts`.
pub fn hmac_sha256(key: &[u8], parts: &[&[u8]]) -> [u8; 32] {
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
    let mut pad = [0u8; 64];
    let mut i = 0;
    while i < 64 {
        pad[i] = k[i] ^ 0x36;
        i += 1;
    }
    let mut inner = Sha256::new();
    inner.update(&pad);
    i = 0;
    while i < parts.len() {
        inner.update(parts[i]);
        i += 1;
    }
    let ih = inner.finalize();
    i = 0;
    while i < 64 {
        pad[i] = k[i] ^ 0x5c;
        i += 1;
    }
    let mut outer = Sha256::new();
    outer.update(&pad);
    outer.update(&ih);
    outer.finalize()
}

/// HMAC-SHA-512 over the concatenation of `parts`.
pub fn hmac_sha512(key: &[u8], parts: &[&[u8]]) -> [u8; 64] {
    let mut k = [0u8; 128];
    if key.len() > 128 {
        let d = sha512(key);
        let mut i = 0;
        while i < 64 {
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
    let mut pad = [0u8; 128];
    let mut i = 0;
    while i < 128 {
        pad[i] = k[i] ^ 0x36;
        i += 1;
    }
    let mut inner = Sha512::new();
    inner.update(&pad);
    i = 0;
    while i < parts.len() {
        inner.update(parts[i]);
        i += 1;
    }
    let ih = inner.finalize();
    i = 0;
    while i < 128 {
        pad[i] = k[i] ^ 0x5c;
        i += 1;
    }
    let mut outer = Sha512::new();
    outer.update(&pad);
    outer.update(&ih);
    outer.finalize()
}

/// MGF1 with SHA-256: fills `out` from `seed`.
pub fn mgf1_sha256(seed: &[u8], out: &mut [u8]) {
    let mut counter = 0u32;
    let mut done = 0;
    while done < out.len() {
        let c = [(counter >> 24) as u8, (counter >> 16) as u8, (counter >> 8) as u8, counter as u8];
        let mut h = Sha256::new();
        h.update(seed);
        h.update(&c);
        let d = h.finalize();
        let mut i = 0;
        while i < 32 && done < out.len() {
            out[done] = d[i];
            done += 1;
            i += 1;
        }
        counter += 1;
    }
}

/// MGF1 with SHA-512: fills `out` from `seed`.
pub fn mgf1_sha512(seed: &[u8], out: &mut [u8]) {
    let mut counter = 0u32;
    let mut done = 0;
    while done < out.len() {
        let c = [(counter >> 24) as u8, (counter >> 16) as u8, (counter >> 8) as u8, counter as u8];
        let mut h = Sha512::new();
        h.update(seed);
        h.update(&c);
        let d = h.finalize();
        let mut i = 0;
        while i < 64 && done < out.len() {
            out[done] = d[i];
            done += 1;
            i += 1;
        }
        counter += 1;
    }
}
