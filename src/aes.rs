// Copyright 2026 olivetty (https://github.com/olivetty)
// SPDX-License-Identifier: AGPL-3.0-only

//! AES-128 (FIPS 197) and GCM (NIST SP 800-38D), the cipher suite TLS_AES_128_GCM_SHA256 of TLS 1.3.
//! The S-box is computed, not typed in. Its table lookups depend on the data, so this AES is not constant time:
//! see README.md.

fn times2(x: u8) -> u8 {
    let doubled = ((x as u32) << 1) & 0xff;
    let reduce = if x & 0x80 != 0 { 0x1b } else { 0 };
    (doubled as u8) ^ reduce
}

fn rotl8(x: u8, n: u32) -> u8 {
    let v = x as u32;
    (((v << n) | (v >> (8 - n))) & 0xff) as u8
}

/// The S-box, from the multiplicative inverse in GF(2^8) and the affine map.
fn sbox() -> [u8; 256] {
    let mut s = [0u8; 256];
    let mut p: u8 = 1;
    let mut q: u8 = 1;
    loop {
        // p times 3.
        p = p ^ times2(p);
        // q divided by 3.
        q ^= ((q as u32) << 1 & 0xff) as u8;
        q ^= ((q as u32) << 2 & 0xff) as u8;
        q ^= ((q as u32) << 4 & 0xff) as u8;
        if q & 0x80 != 0 {
            q ^= 0x09;
        }
        let x = q ^ rotl8(q, 1) ^ rotl8(q, 2) ^ rotl8(q, 3) ^ rotl8(q, 4);
        s[p as usize] = x ^ 0x63;
        if p == 1 {
            break;
        }
    }
    s[0] = 0x63;
    s
}

pub struct Aes128 {
    sbox: [u8; 256],
    round_keys: [u8; 176],
}

impl Aes128 {
    pub fn new(key: &[u8; 16]) -> Aes128 {
        let s = sbox();
        let mut rk = [0u8; 176];
        let mut i = 0;
        while i < 16 {
            rk[i] = key[i];
            i += 1;
        }
        let mut rcon: u8 = 1;
        let mut word = 4;
        while word < 44 {
            let mut t = [rk[4 * word - 4], rk[4 * word - 3], rk[4 * word - 2], rk[4 * word - 1]];
            if word % 4 == 0 {
                t = [s[t[1] as usize] ^ rcon, s[t[2] as usize], s[t[3] as usize], s[t[0] as usize]];
                rcon = times2(rcon);
            }
            let mut k = 0;
            while k < 4 {
                rk[4 * word + k] = rk[4 * word - 16 + k] ^ t[k];
                k += 1;
            }
            word += 1;
        }
        Aes128 { sbox: s, round_keys: rk }
    }

    fn add_round_key(&self, state: &mut [u8; 16], round: usize) {
        let mut i = 0;
        while i < 16 {
            state[i] ^= self.round_keys[16 * round + i];
            i += 1;
        }
    }

    fn sub_shift(&self, state: &mut [u8; 16]) {
        let old = *state;
        let mut c = 0;
        while c < 4 {
            let mut r = 0;
            while r < 4 {
                state[r + 4 * c] = self.sbox[old[r + 4 * ((c + r) % 4)] as usize];
                r += 1;
            }
            c += 1;
        }
    }

    pub fn encrypt(&self, input: &[u8; 16]) -> [u8; 16] {
        let mut s = *input;
        self.add_round_key(&mut s, 0);
        let mut round = 1;
        while round < 10 {
            self.sub_shift(&mut s);
            let mut c = 0;
            while c < 4 {
                let a0 = s[4 * c];
                let a1 = s[4 * c + 1];
                let a2 = s[4 * c + 2];
                let a3 = s[4 * c + 3];
                s[4 * c] = times2(a0) ^ times2(a1) ^ a1 ^ a2 ^ a3;
                s[4 * c + 1] = a0 ^ times2(a1) ^ times2(a2) ^ a2 ^ a3;
                s[4 * c + 2] = a0 ^ a1 ^ times2(a2) ^ times2(a3) ^ a3;
                s[4 * c + 3] = times2(a0) ^ a0 ^ a1 ^ a2 ^ times2(a3);
                c += 1;
            }
            self.add_round_key(&mut s, round);
            round += 1;
        }
        self.sub_shift(&mut s);
        self.add_round_key(&mut s, 10);
        s
    }
}

/// Multiplication in GF(2^128) with GCM's bit order.
fn gmul(x: u128, y: u128) -> u128 {
    let mut z: u128 = 0;
    let mut v = y;
    let mut i: u32 = 0;
    while i < 128 {
        if (x >> (127 - i)) & 1 == 1 {
            z ^= v;
        }
        if v & 1 == 1 {
            v = (v >> 1) ^ (0xE1u128 << 120);
        } else {
            v >>= 1;
        }
        i += 1;
    }
    z
}

fn block_at(data: &[u8], off: usize) -> u128 {
    let mut b = [0u8; 16];
    let mut k = 0;
    while k < 16 && off + k < data.len() {
        b[k] = data[off + k];
        k += 1;
    }
    u128::from_be_bytes(b)
}

pub struct AesGcm {
    aes: Aes128,
    h: u128,
}

impl AesGcm {
    pub fn new(key: &[u8; 16]) -> AesGcm {
        let aes = Aes128::new(key);
        let h = u128::from_be_bytes(aes.encrypt(&[0u8; 16]));
        AesGcm { aes, h }
    }

    fn ghash(&self, aad: &[u8], ciphertext: &[u8]) -> u128 {
        let mut y: u128 = 0;
        let mut off = 0;
        while off < aad.len() {
            y = gmul(y ^ block_at(aad, off), self.h);
            off += 16;
        }
        off = 0;
        while off < ciphertext.len() {
            y = gmul(y ^ block_at(ciphertext, off), self.h);
            off += 16;
        }
        let lengths = (((aad.len() as u128) * 8) << 64) | ((ciphertext.len() as u128) * 8);
        gmul(y ^ lengths, self.h)
    }

    fn counter_block(nonce: &[u8; 12], counter: u32) -> [u8; 16] {
        let mut b = [0u8; 16];
        let mut k = 0;
        while k < 12 {
            b[k] = nonce[k];
            k += 1;
        }
        let c = counter.to_be_bytes();
        b[12] = c[0];
        b[13] = c[1];
        b[14] = c[2];
        b[15] = c[3];
        b
    }

    fn ctr(&self, nonce: &[u8; 12], data: &mut [u8]) {
        let mut counter: u32 = 2;
        let mut off = 0;
        while off < data.len() {
            let ks = self.aes.encrypt(&AesGcm::counter_block(nonce, counter));
            let mut k = 0;
            while k < 16 && off + k < data.len() {
                data[off + k] ^= ks[k];
                k += 1;
            }
            off += k;
            counter = counter.wrapping_add(1);
        }
    }

    fn tag(&self, nonce: &[u8; 12], aad: &[u8], ciphertext: &[u8]) -> [u8; 16] {
        let s = self.ghash(aad, ciphertext);
        let e = u128::from_be_bytes(self.aes.encrypt(&AesGcm::counter_block(nonce, 1)));
        (s ^ e).to_be_bytes()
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
