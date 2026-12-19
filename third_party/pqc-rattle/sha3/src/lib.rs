// Keccak-f[1600], SHA3-256, SHA3-512, SHAKE128 and SHAKE256 (FIPS 202), and
// the older Keccak-256.
//
// Plain loops and fixed-size arrays only, so the file builds with both
// rustc and the Rattle Rust dialect.

const RC: [u64; 24] = [
    0x0000000000000001,
    0x0000000000008082,
    0x800000000000808a,
    0x8000000080008000,
    0x000000000000808b,
    0x0000000080000001,
    0x8000000080008081,
    0x8000000000008009,
    0x000000000000008a,
    0x0000000000000088,
    0x0000000080008009,
    0x000000008000000a,
    0x000000008000808b,
    0x800000000000008b,
    0x8000000000008089,
    0x8000000000008003,
    0x8000000000008002,
    0x8000000000000080,
    0x000000000000800a,
    0x800000008000000a,
    0x8000000080008081,
    0x8000000000008080,
    0x0000000080000001,
    0x8000000080008008,
];

// Rotation offsets and lane order for the combined rho and pi steps.
const RHO: [u32; 24] = [
    1, 3, 6, 10, 15, 21, 28, 36, 45, 55, 2, 14, 27, 41, 56, 8, 25, 43, 62, 18, 39, 61, 20, 44,
];
const PI: [usize; 24] = [
    10, 7, 11, 17, 18, 3, 5, 16, 8, 21, 24, 4, 15, 23, 19, 13, 12, 2, 20, 14, 22, 9, 6, 1,
];

fn rotl64(x: u64, n: u32) -> u64 {
    (x << n) | (x >> (64 - n))
}

pub fn keccak_f1600(s: &mut [u64; 25]) {
    let mut round = 0;
    while round < 24 {
        // theta
        let mut c = [0u64; 5];
        let mut x = 0;
        while x < 5 {
            c[x] = s[x] ^ s[x + 5] ^ s[x + 10] ^ s[x + 15] ^ s[x + 20];
            x += 1;
        }
        x = 0;
        while x < 5 {
            let d = c[(x + 4) % 5] ^ rotl64(c[(x + 1) % 5], 1);
            let mut y = 0;
            while y < 25 {
                s[y + x] ^= d;
                y += 5;
            }
            x += 1;
        }
        // rho and pi
        let mut t = s[1];
        let mut i = 0;
        while i < 24 {
            let j = PI[i];
            let next = s[j];
            s[j] = rotl64(t, RHO[i]);
            t = next;
            i += 1;
        }
        // chi
        let mut y = 0;
        while y < 25 {
            let a0 = s[y];
            let a1 = s[y + 1];
            let a2 = s[y + 2];
            let a3 = s[y + 3];
            let a4 = s[y + 4];
            s[y] = a0 ^ (!a1 & a2);
            s[y + 1] = a1 ^ (!a2 & a3);
            s[y + 2] = a2 ^ (!a3 & a4);
            s[y + 3] = a3 ^ (!a4 & a0);
            s[y + 4] = a4 ^ (!a0 & a1);
            y += 5;
        }
        // iota
        s[0] ^= RC[round];
        round += 1;
    }
}

/// A sponge over Keccak-f[1600]. Absorb, then squeeze any number of times.
#[derive(Clone, Copy)]
pub struct Sponge {
    s: [u64; 25],
    rate: usize,
    pos: usize,
    suffix: u8,
    squeezing: bool,
}

impl Sponge {
    pub fn new(rate: usize, suffix: u8) -> Sponge {
        Sponge { s: [0u64; 25], rate: rate, pos: 0, suffix: suffix, squeezing: false }
    }

    pub fn shake128() -> Sponge {
        Sponge::new(168, 0x1f)
    }

    pub fn shake256() -> Sponge {
        Sponge::new(136, 0x1f)
    }

    pub fn sha3_256() -> Sponge {
        Sponge::new(136, 0x06)
    }

    pub fn sha3_512() -> Sponge {
        Sponge::new(72, 0x06)
    }

    /// Keccak-256 as Ethereum uses it: SHA3-256 with the padding from before
    /// the standard.
    pub fn keccak_256() -> Sponge {
        Sponge::new(136, 0x01)
    }

    fn xor_byte(&mut self, at: usize, b: u8) {
        self.s[at / 8] ^= (b as u64) << (8 * (at % 8) as u32);
    }

    pub fn absorb(&mut self, data: &[u8]) {
        let mut i = 0;
        while i < data.len() {
            self.xor_byte(self.pos, data[i]);
            self.pos += 1;
            if self.pos == self.rate {
                keccak_f1600(&mut self.s);
                self.pos = 0;
            }
            i += 1;
        }
    }

    fn finish(&mut self) {
        self.xor_byte(self.pos, self.suffix);
        self.xor_byte(self.rate - 1, 0x80);
        keccak_f1600(&mut self.s);
        self.pos = 0;
        self.squeezing = true;
    }

    pub fn squeeze(&mut self, out: &mut [u8]) {
        if !self.squeezing {
            self.finish();
        }
        let mut i = 0;
        while i < out.len() {
            if self.pos == self.rate {
                keccak_f1600(&mut self.s);
                self.pos = 0;
            }
            out[i] = (self.s[self.pos / 8] >> (8 * (self.pos % 8) as u32)) as u8;
            self.pos += 1;
            i += 1;
        }
    }
}

pub fn shake128(input: &[u8], out: &mut [u8]) {
    let mut sp = Sponge::shake128();
    sp.absorb(input);
    sp.squeeze(out);
}

pub fn shake256(input: &[u8], out: &mut [u8]) {
    let mut sp = Sponge::shake256();
    sp.absorb(input);
    sp.squeeze(out);
}

pub fn sha3_256(input: &[u8]) -> [u8; 32] {
    let mut sp = Sponge::sha3_256();
    sp.absorb(input);
    let mut out = [0u8; 32];
    sp.squeeze(&mut out);
    out
}

pub fn sha3_512(input: &[u8]) -> [u8; 64] {
    let mut sp = Sponge::sha3_512();
    sp.absorb(input);
    let mut out = [0u8; 64];
    sp.squeeze(&mut out);
    out
}

pub fn keccak_256(input: &[u8]) -> [u8; 32] {
    let mut sp = Sponge::keccak_256();
    sp.absorb(input);
    let mut out = [0u8; 32];
    sp.squeeze(&mut out);
    out
}
