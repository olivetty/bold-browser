// AES-128 and AES-256 block encryption (FIPS 197), without tables.
//
// The state is bitsliced: plane j holds bit j of 64 bytes, which are four
// blocks side by side. The S-box is the 113-gate circuit of Boyar and
// Peralta (2010), so no memory access or branch depends on the key or the
// data. Only encryption is here, since nothing in this repository needs
// the inverse.
//
// Plain loops and fixed-size arrays only, so the file builds with both
// rustc and the Rattle Rust dialect.

type Planes = [u64; 8];

/// Swaps rows and columns of an 8 by 8 bit matrix, one row per byte.
fn transpose(x: u64) -> u64 {
    let mut x = x;
    let mut t = (x ^ (x >> 7)) & 0x00aa00aa00aa00aa;
    x ^= t ^ (t << 7);
    t = (x ^ (x >> 14)) & 0x0000cccc0000cccc;
    x ^= t ^ (t << 14);
    t = (x ^ (x >> 28)) & 0x00000000f0f0f0f0;
    x ^ t ^ (t << 28)
}

fn load(bytes: &[u8; 64]) -> Planes {
    let mut q = [0u64; 8];
    let mut i = 0;
    while i < 8 {
        let mut row = 0u64;
        let mut j = 0;
        while j < 8 {
            row |= (bytes[8 * i + j] as u64) << (8 * j) as u32;
            j += 1;
        }
        row = transpose(row);
        j = 0;
        while j < 8 {
            q[j] |= ((row >> (8 * j) as u32) & 255) << (8 * i) as u32;
            j += 1;
        }
        i += 1;
    }
    q
}

fn store(q: &Planes, bytes: &mut [u8; 64]) {
    let mut i = 0;
    while i < 8 {
        let mut row = 0u64;
        let mut j = 0;
        while j < 8 {
            row |= ((q[j] >> (8 * i) as u32) & 255) << (8 * j) as u32;
            j += 1;
        }
        row = transpose(row);
        j = 0;
        while j < 8 {
            bytes[8 * i + j] = (row >> (8 * j) as u32) as u8;
            j += 1;
        }
        i += 1;
    }
}

/// The S-box on all 64 bytes at once.
fn sub_bytes(q: &mut Planes) {
    let x0 = q[7];
    let x1 = q[6];
    let x2 = q[5];
    let x3 = q[4];
    let x4 = q[3];
    let x5 = q[2];
    let x6 = q[1];
    let x7 = q[0];
    // The linear layer on top.
    let y14 = x3 ^ x5;
    let y13 = x0 ^ x6;
    let y9 = x0 ^ x3;
    let y8 = x0 ^ x5;
    let t0 = x1 ^ x2;
    let y1 = t0 ^ x7;
    let y4 = y1 ^ x3;
    let y12 = y13 ^ y14;
    let y2 = y1 ^ x0;
    let y5 = y1 ^ x6;
    let y3 = y5 ^ y8;
    let t1 = x4 ^ y12;
    let y15 = t1 ^ x5;
    let y20 = t1 ^ x1;
    let y6 = y15 ^ x7;
    let y10 = y15 ^ t0;
    let y11 = y20 ^ y9;
    let y7 = x7 ^ y11;
    let y17 = y10 ^ y11;
    let y19 = y10 ^ y8;
    let y16 = t0 ^ y11;
    let y21 = y13 ^ y16;
    let y18 = x0 ^ y16;
    // The nonlinear layer.
    let t2 = y12 & y15;
    let t4 = (y3 & y6) ^ t2;
    let t6 = (y4 & x7) ^ t2;
    let t7 = y13 & y16;
    let t9 = (y5 & y1) ^ t7;
    let t11 = (y2 & y7) ^ t7;
    let t12 = y9 & y11;
    let t14 = (y14 & y17) ^ t12;
    let t16 = (y8 & y10) ^ t12;
    let t21 = t4 ^ t14 ^ y20;
    let t22 = t6 ^ t16 ^ y19;
    let t23 = t9 ^ t14 ^ y21;
    let t24 = t11 ^ t16 ^ y18;
    let t25 = t21 ^ t22;
    let t26 = t21 & t23;
    let t27 = t24 ^ t26;
    let t29 = (t25 & t27) ^ t22;
    let t30 = t23 ^ t24;
    let t31 = t22 ^ t26;
    let t33 = (t31 & t30) ^ t24;
    let t34 = t23 ^ t33;
    let t35 = t27 ^ t33;
    let t36 = t24 & t35;
    let t37 = t36 ^ t34;
    let t38 = t27 ^ t36;
    let t40 = t25 ^ (t29 & t38);
    let t41 = t40 ^ t37;
    let t42 = t29 ^ t33;
    let t43 = t29 ^ t40;
    let t44 = t33 ^ t37;
    let t45 = t42 ^ t41;
    let z0 = t44 & y15;
    let z1 = t37 & y6;
    let z2 = t33 & x7;
    let z3 = t43 & y16;
    let z4 = t40 & y1;
    let z5 = t29 & y7;
    let z6 = t42 & y11;
    let z7 = t45 & y17;
    let z8 = t41 & y10;
    let z9 = t44 & y12;
    let z10 = t37 & y3;
    let z11 = t33 & y4;
    let z12 = t43 & y13;
    let z13 = t40 & y5;
    let z14 = t29 & y2;
    let z15 = t42 & y9;
    let z16 = t45 & y14;
    let z17 = t41 & y8;
    // The linear layer at the bottom.
    let t46 = z15 ^ z16;
    let t47 = z10 ^ z11;
    let t48 = z5 ^ z13;
    let t49 = z9 ^ z10;
    let t50 = z2 ^ z12;
    let t51 = z2 ^ z5;
    let t52 = z7 ^ z8;
    let t53 = z0 ^ z3;
    let t54 = z6 ^ z7;
    let t55 = z16 ^ z17;
    let t56 = z12 ^ t48;
    let t57 = t50 ^ t53;
    let t58 = z4 ^ t46;
    let t59 = z3 ^ t54;
    let t60 = t46 ^ t57;
    let t61 = z14 ^ t57;
    let t62 = t52 ^ t58;
    let t63 = t49 ^ t58;
    let t64 = z4 ^ t59;
    let t65 = t61 ^ t62;
    let t66 = z1 ^ t63;
    let t67 = t64 ^ t65;
    let s3 = t53 ^ t66;
    q[7] = t59 ^ t63;
    q[6] = t64 ^ !s3;
    q[5] = t55 ^ !t67;
    q[4] = s3;
    q[3] = t51 ^ t66;
    q[2] = t47 ^ t65;
    q[1] = t56 ^ !t62;
    q[0] = t48 ^ !t60;
}

/// Byte 4c + r of a block is row r of column c. Row r moves left by r.
fn shift_rows(q: &mut Planes) {
    let mut j = 0;
    while j < 8 {
        let x = q[j];
        q[j] = (x & 0x1111111111111111)
            | ((x & 0x2220222022202220) >> 4)
            | ((x & 0x0002000200020002) << 12)
            | ((x & 0x4400440044004400) >> 8)
            | ((x & 0x0044004400440044) << 8)
            | ((x & 0x8000800080008000) >> 12)
            | ((x & 0x0888088808880888) << 4);
        j += 1;
    }
}

fn mix_columns(q: &mut Planes) {
    // With a' the next byte down the column, the result is
    // 2 (a ^ a') ^ a' ^ a'' ^ a'''.
    let mut d = [0u64; 8];
    let mut rest = [0u64; 8];
    let mut j = 0;
    while j < 8 {
        let x = q[j];
        let one = ((x >> 1) & 0x7777777777777777) | ((x & 0x1111111111111111) << 3);
        let two = ((x >> 2) & 0x3333333333333333) | ((x & 0x3333333333333333) << 2);
        let three = ((x >> 3) & 0x1111111111111111) | ((x & 0x7777777777777777) << 1);
        d[j] = x ^ one;
        rest[j] = one ^ two ^ three;
        j += 1;
    }
    q[0] = rest[0] ^ d[7];
    q[1] = rest[1] ^ d[0] ^ d[7];
    q[2] = rest[2] ^ d[1];
    q[3] = rest[3] ^ d[2] ^ d[7];
    q[4] = rest[4] ^ d[3] ^ d[7];
    q[5] = rest[5] ^ d[4];
    q[6] = rest[6] ^ d[5];
    q[7] = rest[7] ^ d[6];
}

fn add_key(q: &mut Planes, k: &Planes) {
    let mut j = 0;
    while j < 8 {
        q[j] ^= k[j];
        j += 1;
    }
}

/// An expanded key.
pub struct Aes {
    keys: [Planes; 15],
    rounds: usize,
}

impl Aes {
    /// The key has 16 bytes for AES-128 or 32 for AES-256.
    pub fn new(key: &[u8]) -> Aes {
        let nk = key.len() / 4;
        if key.len() != 16 && key.len() != 32 {
            panic!("an AES key has 16 or 32 bytes");
        }
        let rounds = nk + 6;
        let mut w = [0u8; 240];
        let mut i = 0;
        while i < key.len() {
            w[i] = key[i];
            i += 1;
        }
        let mut rcon = 1u8;
        i = nk;
        while i < 4 * (rounds + 1) {
            let mut t = [0u8; 4];
            let mut j = 0;
            while j < 4 {
                t[j] = w[4 * i - 4 + j];
                j += 1;
            }
            if i % nk == 0 {
                let first = t[0];
                t = sub_word(&[t[1], t[2], t[3], first]);
                t[0] ^= rcon;
                // The last constants are 0x1b and 0x36.
                rcon = if rcon == 0x80 { 0x1b } else { rcon << 1 };
            } else if nk == 8 && i % nk == 4 {
                t = sub_word(&t);
            }
            j = 0;
            while j < 4 {
                w[4 * i + j] = w[4 * (i - nk) + j] ^ t[j];
                j += 1;
            }
            i += 1;
        }
        let mut keys = [[0u64; 8]; 15];
        let mut r = 0;
        while r <= rounds {
            let mut four = [0u8; 64];
            i = 0;
            while i < 64 {
                four[i] = w[16 * r + i % 16];
                i += 1;
            }
            keys[r] = load(&four);
            r += 1;
        }
        Aes { keys: keys, rounds: rounds }
    }

    /// Encrypts four blocks in place.
    pub fn encrypt4(&self, blocks: &mut [u8; 64]) {
        let mut q = load(blocks);
        add_key(&mut q, &self.keys[0]);
        let mut r = 1;
        while r < self.rounds {
            sub_bytes(&mut q);
            shift_rows(&mut q);
            mix_columns(&mut q);
            add_key(&mut q, &self.keys[r]);
            r += 1;
        }
        sub_bytes(&mut q);
        shift_rows(&mut q);
        add_key(&mut q, &self.keys[self.rounds]);
        store(&q, blocks);
    }

    pub fn encrypt(&self, block: &[u8; 16]) -> [u8; 16] {
        let mut four = [0u8; 64];
        let mut i = 0;
        while i < 16 {
            four[i] = block[i];
            i += 1;
        }
        self.encrypt4(&mut four);
        let mut out = [0u8; 16];
        i = 0;
        while i < 16 {
            out[i] = four[i];
            i += 1;
        }
        out
    }

    /// Fills `out` with the counter-mode key stream for a zero nonce. The
    /// counter is the last four bytes of the block, big-endian.
    pub fn ctr(&self, out: &mut [u8]) {
        let mut block = 0u32;
        let mut at = 0;
        while at < out.len() {
            let mut four = [0u8; 64];
            let mut i = 0;
            while i < 4 {
                let n = block + i as u32;
                four[16 * i + 12] = (n >> 24) as u8;
                four[16 * i + 13] = (n >> 16) as u8;
                four[16 * i + 14] = (n >> 8) as u8;
                four[16 * i + 15] = n as u8;
                i += 1;
            }
            self.encrypt4(&mut four);
            i = 0;
            while i < 64 && at < out.len() {
                out[at] = four[i];
                at += 1;
                i += 1;
            }
            block += 4;
        }
    }
}

fn sub_word(t: &[u8; 4]) -> [u8; 4] {
    let mut four = [0u8; 64];
    let mut i = 0;
    while i < 4 {
        four[i] = t[i];
        i += 1;
    }
    let mut q = load(&four);
    sub_bytes(&mut q);
    store(&q, &mut four);
    [four[0], four[1], four[2], four[3]]
}
