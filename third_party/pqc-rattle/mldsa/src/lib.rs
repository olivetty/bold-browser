// ML-DSA (FIPS 204): key generation, signing and verification for
// ML-DSA-44, ML-DSA-65 and ML-DSA-87.
//
// Ported from the algorithms in FIPS 204; the branch-free Decompose
// follows the pq-crystals Dilithium reference (public domain / CC0).
// Randomness is supplied by the caller: `xi` for key generation and `rnd`
// for signing (all zeros gives the deterministic variant).
//
// Plain loops and fixed-size arrays only, so the file builds with both
// rustc and the Rattle Rust dialect.

use sha3::Sponge;

const N: usize = 256;
const Q: u32 = 8380417;
const D: u32 = 13;
const KMAX: usize = 8;
const LMAX: usize = 7;

type Poly = [u32; N];
type VecL = [Poly; LMAX];

#[derive(Clone, Copy)]
pub struct Params {
    pub k: usize,
    pub l: usize,
    pub eta: u32,
    pub tau: usize,
    pub beta: u32,
    pub gamma1: u32,
    pub gamma2: u32,
    pub omega: usize,
    pub ctilde: usize,
}

pub const MLDSA44: Params = Params {
    k: 4,
    l: 4,
    eta: 2,
    tau: 39,
    beta: 78,
    gamma1: 1 << 17,
    gamma2: (Q - 1) / 88,
    omega: 80,
    ctilde: 32,
};

pub const MLDSA65: Params = Params {
    k: 6,
    l: 5,
    eta: 4,
    tau: 49,
    beta: 196,
    gamma1: 1 << 19,
    gamma2: (Q - 1) / 32,
    omega: 55,
    ctilde: 48,
};

pub const MLDSA87: Params = Params {
    k: 8,
    l: 7,
    eta: 2,
    tau: 60,
    beta: 120,
    gamma1: 1 << 19,
    gamma2: (Q - 1) / 32,
    omega: 75,
    ctilde: 64,
};

impl Params {
    fn eta_bits(&self) -> usize {
        if self.eta == 2 {
            3
        } else {
            4
        }
    }

    fn z_bits(&self) -> usize {
        if self.gamma1 == (1 << 17) {
            18
        } else {
            20
        }
    }

    fn w1_bits(&self) -> usize {
        if self.gamma2 == (Q - 1) / 88 {
            6
        } else {
            4
        }
    }

    pub fn pk_len(&self) -> usize {
        32 + 320 * self.k
    }

    pub fn sk_len(&self) -> usize {
        128 + 32 * ((self.l + self.k) * self.eta_bits() + 13 * self.k)
    }

    pub fn sig_len(&self) -> usize {
        self.ctilde + self.l * 32 * self.z_bits() + self.omega + self.k
    }
}

// 1753^bitrev8(i) mod q.
const ZETAS: [u32; 256] = [
    1, 4808194, 3765607, 3761513, 5178923, 5496691, 5234739, 5178987,
    7778734, 3542485, 2682288, 2129892, 3764867, 7375178, 557458, 7159240,
    5010068, 4317364, 2663378, 6705802, 4855975, 7946292, 676590, 7044481,
    5152541, 1714295, 2453983, 1460718, 7737789, 4795319, 2815639, 2283733,
    3602218, 3182878, 2740543, 4793971, 5269599, 2101410, 3704823, 1159875,
    394148, 928749, 1095468, 4874037, 2071829, 4361428, 3241972, 2156050,
    3415069, 1759347, 7562881, 4805951, 3756790, 6444618, 6663429, 4430364,
    5483103, 3192354, 556856, 3870317, 2917338, 1853806, 3345963, 1858416,
    3073009, 1277625, 5744944, 3852015, 4183372, 5157610, 5258977, 8106357,
    2508980, 2028118, 1937570, 4564692, 2811291, 5396636, 7270901, 4158088,
    1528066, 482649, 1148858, 5418153, 7814814, 169688, 2462444, 5046034,
    4213992, 4892034, 1987814, 5183169, 1736313, 235407, 5130263, 3258457,
    5801164, 1787943, 5989328, 6125690, 3482206, 4197502, 7080401, 6018354,
    7062739, 2461387, 3035980, 621164, 3901472, 7153756, 2925816, 3374250,
    1356448, 5604662, 2683270, 5601629, 4912752, 2312838, 7727142, 7921254,
    348812, 8052569, 1011223, 6026202, 4561790, 6458164, 6143691, 1744507,
    1753, 6444997, 5720892, 6924527, 2660408, 6600190, 8321269, 2772600,
    1182243, 87208, 636927, 4415111, 4423672, 6084020, 5095502, 4663471,
    8352605, 822541, 1009365, 5926272, 6400920, 1596822, 4423473, 4620952,
    6695264, 4969849, 2678278, 4611469, 4829411, 635956, 8129971, 5925040,
    4234153, 6607829, 2192938, 6653329, 2387513, 4768667, 8111961, 5199961,
    3747250, 2296099, 1239911, 4541938, 3195676, 2642980, 1254190, 8368000,
    2998219, 141835, 8291116, 2513018, 7025525, 613238, 7070156, 6161950,
    7921677, 6458423, 4040196, 4908348, 2039144, 6500539, 7561656, 6201452,
    6757063, 2105286, 6006015, 6346610, 586241, 7200804, 527981, 5637006,
    6903432, 1994046, 2491325, 6987258, 507927, 7192532, 7655613, 6545891,
    5346675, 8041997, 2647994, 3009748, 5767564, 4148469, 749577, 4357667,
    3980599, 2569011, 6764887, 1723229, 1665318, 2028038, 1163598, 5011144,
    3994671, 8368538, 7009900, 3020393, 3363542, 214880, 545376, 7609976,
    3105558, 7277073, 508145, 7826699, 860144, 3430436, 140244, 6866265,
    6195333, 3123762, 2358373, 6187330, 5365997, 6663603, 2926054, 7987710,
    8077412, 3531229, 4405932, 4606686, 1900052, 7598542, 1054478, 7648983,
];

/// 1 if a >= b, else 0, for a < 2^31 and 0 < b < 2^31, without a branch.
fn at_least(a: u32, b: u32) -> u32 {
    (b - 1).wrapping_sub(a) >> 31
}

/// Subtracts q when t >= q, for t < 2^31, without a branch.
fn cond_sub(t: u32) -> u32 {
    let over = (Q - 1).wrapping_sub(t) >> 31;
    t - over * Q
}

/// x mod q for x < 2^46, using 2^23 = 2^13 - 1 (mod q).
fn reduce(x: u64) -> u32 {
    let mut t = (x & 0x7fffff) + (x >> 23) * 8191;
    t = (t & 0x7fffff) + (t >> 23) * 8191;
    t = (t & 0x7fffff) + (t >> 23) * 8191;
    cond_sub(t as u32)
}

fn add_q(a: u32, b: u32) -> u32 {
    cond_sub(a + b)
}

fn sub_q(a: u32, b: u32) -> u32 {
    cond_sub(a + Q - b)
}

fn mul_q(a: u32, b: u32) -> u32 {
    reduce((a as u64) * (b as u64))
}

/// The value in (-q/2, q/2] that a stands for, as an absolute value.
fn abs_q(a: u32) -> u32 {
    // mask is all ones when a > (q - 1) / 2.
    let mask = (((Q - 1) / 2).wrapping_sub(a) >> 31).wrapping_neg();
    (a & !mask) | ((Q - a) & mask)
}

/// Algorithm 41.
fn ntt(w: &mut Poly) {
    let mut m = 0;
    let mut len = 128;
    while len >= 1 {
        let mut start = 0;
        while start < N {
            m += 1;
            let z = ZETAS[m];
            let mut j = start;
            while j < start + len {
                let t = mul_q(z, w[j + len]);
                w[j + len] = sub_q(w[j], t);
                w[j] = add_q(w[j], t);
                j += 1;
            }
            start += 2 * len;
        }
        len /= 2;
    }
}

/// Algorithm 42.
fn inv_ntt(w: &mut Poly) {
    let mut m = 256;
    let mut len = 1;
    while len < N {
        let mut start = 0;
        while start < N {
            m -= 1;
            let z = Q - ZETAS[m];
            let mut j = start;
            while j < start + len {
                let t = w[j];
                w[j] = add_q(t, w[j + len]);
                w[j + len] = mul_q(z, sub_q(t, w[j + len]));
                j += 1;
            }
            start += 2 * len;
        }
        len *= 2;
    }
    let mut j = 0;
    while j < N {
        w[j] = mul_q(w[j], 8347681);
        j += 1;
    }
}

/// acc += a * b, coefficient by coefficient (NTT domain).
fn mul_add(acc: &mut Poly, a: &Poly, b: &Poly) {
    let mut i = 0;
    while i < N {
        acc[i] = add_q(acc[i], mul_q(a[i], b[i]));
        i += 1;
    }
}

fn zero() -> Poly {
    [0u32; N]
}

/// Algorithm 35. Returns (r1, r0) with r0 in (-2^12, 2^12] mod q.
fn power2round(r: u32) -> (u32, u32) {
    let r1 = (r + (1 << (D - 1)) - 1) >> D;
    let r0 = sub_q(r, r1 << D);
    (r1, r0)
}

/// Algorithm 36, without branches. Returns (r1, r0), r0 centered.
fn decompose(p: &Params, r: u32) -> (i32, i32) {
    let a = r as i32;
    let mut a1 = (a + 127) >> 7;
    if p.gamma2 == (Q - 1) / 32 {
        a1 = (a1 * 1025 + (1 << 21)) >> 22;
        a1 &= 15;
    } else {
        a1 = (a1 * 11275 + (1 << 23)) >> 24;
        a1 ^= ((43 - a1) >> 31) & a1;
    }
    let mut a0 = a - a1 * 2 * (p.gamma2 as i32);
    a0 -= ((((Q - 1) / 2) as i32 - a0) >> 31) & (Q as i32);
    (a1, a0)
}

fn high_bits(p: &Params, r: u32) -> u32 {
    let (r1, _) = decompose(p, r);
    r1 as u32
}

/// Algorithm 40.
fn use_hint(p: &Params, h: u32, r: u32) -> u32 {
    let (r1, r0) = decompose(p, r);
    if h == 0 {
        return r1 as u32;
    }
    if p.gamma2 == (Q - 1) / 32 {
        if r0 > 0 {
            ((r1 + 1) & 15) as u32
        } else {
            ((r1 - 1) & 15) as u32
        }
    } else if r0 > 0 {
        if r1 == 43 {
            0
        } else {
            (r1 + 1) as u32
        }
    } else if r1 == 0 {
        43
    } else {
        (r1 - 1) as u32
    }
}

/// Appends 256 values of `bits` bits each.
fn pack(out: &mut Vec<u8>, f: &Poly, bits: usize) {
    let mut acc = 0u64;
    let mut have = 0;
    let mut i = 0;
    while i < N {
        acc |= (f[i] as u64) << have as u32;
        have += bits;
        while have >= 8 {
            out.push(acc as u8);
            acc >>= 8;
            have -= 8;
        }
        i += 1;
    }
}

/// Reads 256 values of `bits` bits each from the start of `bytes`.
fn unpack(bytes: &[u8], bits: usize) -> Poly {
    let mut f = zero();
    let mask = (1u64 << bits as u32) - 1;
    let mut acc = 0u64;
    let mut have = 0;
    let mut at = 0;
    let mut i = 0;
    while i < N {
        while have < bits {
            acc |= (bytes[at] as u64) << have as u32;
            at += 1;
            have += 8;
        }
        f[i] = (acc & mask) as u32;
        acc >>= bits as u32;
        have -= bits;
        i += 1;
    }
    f
}

/// BitPack(f, a, b) with b = top: stores top - f.
fn pack_signed(out: &mut Vec<u8>, f: &Poly, top: u32, bits: usize) {
    let mut t = zero();
    let mut i = 0;
    while i < N {
        t[i] = sub_q(top, f[i]);
        i += 1;
    }
    pack(out, &t, bits);
}

/// BitUnpack with b = top. The result is reduced mod q.
fn unpack_signed(bytes: &[u8], top: u32, bits: usize) -> Poly {
    let mut f = unpack(bytes, bits);
    let mut i = 0;
    while i < N {
        // f[i] < 2^20, so top + q - f[i] stays positive.
        f[i] = cond_sub(top + Q - f[i]);
        i += 1;
    }
    f
}

/// Whether all 256 values stand for coefficients from -eta to eta. Takes the
/// same time for all of them, since they are secret.
fn eta_in_range(p: &Params, bytes: &[u8]) -> bool {
    let f = unpack(bytes, p.eta_bits());
    let mut over = 0;
    let mut i = 0;
    while i < N {
        over |= (2 * p.eta).wrapping_sub(f[i]) >> 31;
        i += 1;
    }
    over == 0
}

/// Algorithm 30, RejNTTPoly on rho || s || r.
fn rej_ntt_poly(rho: &[u8], s: u8, r: u8) -> Poly {
    let mut xof = Sponge::shake128();
    xof.absorb(rho);
    xof.absorb(&[s, r]);
    let mut a = zero();
    let mut n = 0;
    let mut buf = [0u8; 168];
    while n < N {
        xof.squeeze(&mut buf);
        let mut at = 0;
        while at < 168 && n < N {
            let v = (buf[at] as u32) | ((buf[at + 1] as u32) << 8) | (((buf[at + 2] & 0x7f) as u32) << 16);
            if v < Q {
                a[n] = v;
                n += 1;
            }
            at += 3;
        }
    }
    a
}

/// Algorithm 31, RejBoundedPoly on rho' || IntegerToBytes(r, 2).
fn rej_bounded_poly(p: &Params, seed: &[u8], r: usize) -> Poly {
    let mut xof = Sponge::shake256();
    xof.absorb(seed);
    xof.absorb(&[r as u8, (r >> 8) as u8]);
    let mut a = zero();
    let mut n = 0;
    let mut buf = [0u8; 136];
    while n < N {
        xof.squeeze(&mut buf);
        let mut at = 0;
        while at < 136 && n < N {
            let mut half = 0;
            while half < 2 && n < N {
                let z = ((buf[at] >> (4 * half) as u32) & 15) as u32;
                if p.eta == 2 {
                    if z < 15 {
                        // z mod 5 without a division, since z is secret.
                        a[n] = sub_q(2, z - 5 * ((z * 205) >> 10));
                        n += 1;
                    }
                } else if z < 9 {
                    a[n] = sub_q(4, z);
                    n += 1;
                }
                half += 1;
            }
            at += 1;
        }
    }
    a
}

/// Algorithm 32. a[r][s] is in the NTT domain.
fn expand_a(p: &Params, rho: &[u8]) -> [VecL; KMAX] {
    let mut a = [[zero(); LMAX]; KMAX];
    let mut r = 0;
    while r < p.k {
        let mut s = 0;
        while s < p.l {
            a[r][s] = rej_ntt_poly(rho, s as u8, r as u8);
            s += 1;
        }
        r += 1;
    }
    a
}

/// Algorithm 34.
fn expand_mask(p: &Params, seed: &[u8], kappa: usize) -> VecL {
    let bits = p.z_bits();
    let mut y = [zero(); LMAX];
    let mut buf = [0u8; 640];
    let mut r = 0;
    while r < p.l {
        let n = kappa + r;
        let mut xof = Sponge::shake256();
        xof.absorb(seed);
        xof.absorb(&[n as u8, (n >> 8) as u8]);
        xof.squeeze(&mut buf[..32 * bits]);
        y[r] = unpack_signed(&buf, p.gamma1, bits);
        r += 1;
    }
    y
}

/// Algorithm 29.
fn sample_in_ball(p: &Params, ctilde: &[u8]) -> Poly {
    let mut xof = Sponge::shake256();
    xof.absorb(ctilde);
    let mut signs = [0u8; 8];
    xof.squeeze(&mut signs);
    let mut c = zero();
    let mut i = N - p.tau;
    while i < N {
        let mut j = [0u8; 1];
        xof.squeeze(&mut j);
        while (j[0] as usize) > i {
            xof.squeeze(&mut j);
        }
        let at = i + p.tau - N;
        let sign = ((signs[at / 8] >> (at % 8) as u32) & 1) as u32;
        c[i] = c[j[0] as usize];
        // 1 when the bit is clear, q - 1 when it is set.
        c[j[0] as usize] = 1 + sign * (Q - 2);
        i += 1;
    }
    c
}

fn h64(parts: &[&[u8]]) -> [u8; 64] {
    let mut h = Sponge::shake256();
    let mut i = 0;
    while i < parts.len() {
        h.absorb(parts[i]);
        i += 1;
    }
    let mut out = [0u8; 64];
    h.squeeze(&mut out);
    out
}

fn append(out: &mut Vec<u8>, bytes: &[u8]) {
    let mut i = 0;
    while i < bytes.len() {
        out.push(bytes[i]);
        i += 1;
    }
}

/// Algorithm 6, ML-DSA.KeyGen_internal. Returns (pk, sk).
pub fn keygen(p: &Params, xi: &[u8; 32]) -> (Vec<u8>, Vec<u8>) {
    let mut seed = [0u8; 128];
    let mut h = Sponge::shake256();
    h.absorb(xi);
    h.absorb(&[p.k as u8, p.l as u8]);
    h.squeeze(&mut seed);
    let rho = &seed[0..32];
    let rho1 = &seed[32..96];
    let key = &seed[96..128];
    let a = expand_a(p, rho);
    let mut s1 = [zero(); LMAX];
    let mut s2 = [zero(); KMAX];
    let mut i = 0;
    while i < p.l {
        s1[i] = rej_bounded_poly(p, rho1, i);
        i += 1;
    }
    i = 0;
    while i < p.k {
        s2[i] = rej_bounded_poly(p, rho1, p.l + i);
        i += 1;
    }
    let mut s1h = s1;
    i = 0;
    while i < p.l {
        ntt(&mut s1h[i]);
        i += 1;
    }
    let mut pk = Vec::new();
    append(&mut pk, rho);
    let mut t0 = [zero(); KMAX];
    i = 0;
    while i < p.k {
        let mut t = zero();
        let mut j = 0;
        while j < p.l {
            mul_add(&mut t, &a[i][j], &s1h[j]);
            j += 1;
        }
        inv_ntt(&mut t);
        let mut t1 = zero();
        let mut n = 0;
        while n < N {
            let (hi, lo) = power2round(add_q(t[n], s2[i][n]));
            t1[n] = hi;
            t0[i][n] = lo;
            n += 1;
        }
        pack(&mut pk, &t1, 10);
        i += 1;
    }
    let parts: [&[u8]; 1] = [&pk];
    let tr = h64(&parts);
    let mut sk = Vec::new();
    append(&mut sk, rho);
    append(&mut sk, key);
    append(&mut sk, &tr);
    i = 0;
    while i < p.l {
        pack_signed(&mut sk, &s1[i], p.eta, p.eta_bits());
        i += 1;
    }
    i = 0;
    while i < p.k {
        pack_signed(&mut sk, &s2[i], p.eta, p.eta_bits());
        i += 1;
    }
    i = 0;
    while i < p.k {
        pack_signed(&mut sk, &t0[i], 1 << (D - 1), 13);
        i += 1;
    }
    (pk, sk)
}

/// The message representative mu = H(tr || M').
fn mu_of(tr: &[u8], parts: &[&[u8]]) -> [u8; 64] {
    let mut h = Sponge::shake256();
    h.absorb(tr);
    let mut i = 0;
    while i < parts.len() {
        h.absorb(parts[i]);
        i += 1;
    }
    let mut out = [0u8; 64];
    h.squeeze(&mut out);
    out
}

/// Algorithm 7 from a given mu. Returns None if sk has the wrong length, or
/// if a coefficient of s1 or s2 is out of range.
pub fn sign_mu(p: &Params, sk: &[u8], mu: &[u8; 64], rnd: &[u8; 32]) -> Option<Vec<u8>> {
    if sk.len() != p.sk_len() {
        return None;
    }
    let rho = &sk[0..32];
    let key = &sk[32..64];
    let eb = 32 * p.eta_bits();
    let mut at = 128;
    let mut s1 = [zero(); LMAX];
    let mut s2 = [zero(); KMAX];
    let mut t0 = [zero(); KMAX];
    let mut i = 0;
    while i < p.l {
        if !eta_in_range(p, &sk[at..at + eb]) {
            return None;
        }
        s1[i] = unpack_signed(&sk[at..at + eb], p.eta, p.eta_bits());
        ntt(&mut s1[i]);
        at += eb;
        i += 1;
    }
    i = 0;
    while i < p.k {
        if !eta_in_range(p, &sk[at..at + eb]) {
            return None;
        }
        s2[i] = unpack_signed(&sk[at..at + eb], p.eta, p.eta_bits());
        ntt(&mut s2[i]);
        at += eb;
        i += 1;
    }
    i = 0;
    while i < p.k {
        t0[i] = unpack_signed(&sk[at..at + 416], 1 << (D - 1), 13);
        ntt(&mut t0[i]);
        at += 416;
        i += 1;
    }
    let a = expand_a(p, rho);
    let parts: [&[u8]; 3] = [key, rnd, mu];
    let rho2 = h64(&parts);
    let mut kappa = 0;
    loop {
        let y = expand_mask(p, &rho2, kappa);
        kappa += p.l;
        let mut yh = y;
        i = 0;
        while i < p.l {
            ntt(&mut yh[i]);
            i += 1;
        }
        let mut w = [zero(); KMAX];
        let mut w1 = Vec::new();
        i = 0;
        while i < p.k {
            let mut j = 0;
            while j < p.l {
                mul_add(&mut w[i], &a[i][j], &yh[j]);
                j += 1;
            }
            inv_ntt(&mut w[i]);
            let mut hi = zero();
            let mut n = 0;
            while n < N {
                hi[n] = high_bits(p, w[i][n]);
                n += 1;
            }
            pack(&mut w1, &hi, p.w1_bits());
            i += 1;
        }
        let mut ctilde = [0u8; 64];
        let mut h = Sponge::shake256();
        h.absorb(mu);
        h.absorb(&w1);
        h.squeeze(&mut ctilde[..p.ctilde]);
        // Uses the challenge as indices, also that of a try that fails below and
        // is never shown, as the reference code does.
        let mut c = sample_in_ball(p, &ctilde[..p.ctilde]);
        ntt(&mut c);
        // 1 if a bound below is missed. The values that miss one are secret, so
        // neither they nor their signs may decide a branch.
        let mut bad = 0;
        // z = y + c s1
        let mut z = [zero(); LMAX];
        i = 0;
        while i < p.l {
            let mut cs = zero();
            mul_add(&mut cs, &c, &s1[i]);
            inv_ntt(&mut cs);
            let mut n = 0;
            while n < N {
                z[i][n] = add_q(y[i][n], cs[n]);
                bad |= at_least(abs_q(z[i][n]), p.gamma1 - p.beta);
                n += 1;
            }
            i += 1;
        }
        // r0 = LowBits(w - c s2), then the hint.
        let mut hints = [[0u8; N]; KMAX];
        let mut count = 0;
        i = 0;
        while i < p.k {
            let mut cs = zero();
            mul_add(&mut cs, &c, &s2[i]);
            inv_ntt(&mut cs);
            let mut ct = zero();
            mul_add(&mut ct, &c, &t0[i]);
            inv_ntt(&mut ct);
            let mut n = 0;
            while n < N {
                let r = sub_q(w[i][n], cs[n]);
                let (_, r0) = decompose(p, r);
                let sign = r0 >> 31;
                let mag = (r0 ^ sign).wrapping_sub(sign) as u32;
                bad |= at_least(mag, p.gamma2 - p.beta);
                bad |= at_least(abs_q(ct[n]), p.gamma2);
                // MakeHint(-ct0, w - cs2 + ct0)
                let with = add_q(r, ct[n]);
                let hint = at_least(high_bits(p, with) ^ high_bits(p, r), 1);
                hints[i][n] = hint as u8;
                count += hint as usize;
                n += 1;
            }
            i += 1;
        }
        if bad == 0 && count <= p.omega {
            let mut sig = Vec::new();
            append(&mut sig, &ctilde[..p.ctilde]);
            i = 0;
            while i < p.l {
                pack_signed(&mut sig, &z[i], p.gamma1, p.z_bits());
                i += 1;
            }
            // Algorithm 20, HintBitPack.
            let mut tail = [0u8; 96];
            let mut index = 0;
            i = 0;
            while i < p.k {
                let mut n = 0;
                while n < N {
                    if hints[i][n] != 0 {
                        tail[index] = n as u8;
                        index += 1;
                    }
                    n += 1;
                }
                tail[p.omega + i] = index as u8;
                i += 1;
            }
            append(&mut sig, &tail[..p.omega + p.k]);
            return Some(sig);
        }
    }
}

/// Algorithm 8 from a given mu.
pub fn verify_mu(p: &Params, pk: &[u8], mu: &[u8; 64], sig: &[u8]) -> bool {
    if pk.len() != p.pk_len() || sig.len() != p.sig_len() {
        return false;
    }
    let rho = &pk[0..32];
    let ctilde = &sig[0..p.ctilde];
    let zb = 32 * p.z_bits();
    let mut z = [zero(); LMAX];
    let mut i = 0;
    while i < p.l {
        let from = p.ctilde + i * zb;
        z[i] = unpack_signed(&sig[from..from + zb], p.gamma1, p.z_bits());
        let mut n = 0;
        while n < N {
            if abs_q(z[i][n]) >= p.gamma1 - p.beta {
                return false;
            }
            n += 1;
        }
        ntt(&mut z[i]);
        i += 1;
    }
    // Algorithm 21, HintBitUnpack.
    let y = &sig[p.ctilde + p.l * zb..];
    let mut hints = [[0u8; N]; KMAX];
    let mut index = 0;
    i = 0;
    while i < p.k {
        let end = y[p.omega + i] as usize;
        if end < index || end > p.omega {
            return false;
        }
        let first = index;
        while index < end {
            if index > first && y[index - 1] >= y[index] {
                return false;
            }
            hints[i][y[index] as usize] = 1;
            index += 1;
        }
        i += 1;
    }
    while index < p.omega {
        if y[index] != 0 {
            return false;
        }
        index += 1;
    }
    let a = expand_a(p, rho);
    let mut c = sample_in_ball(p, ctilde);
    ntt(&mut c);
    let mut w1 = Vec::new();
    i = 0;
    while i < p.k {
        let mut t1 = unpack(&pk[32 + 320 * i..32 + 320 * (i + 1)], 10);
        let mut n = 0;
        while n < N {
            t1[n] <<= D;
            n += 1;
        }
        ntt(&mut t1);
        let mut w = zero();
        let mut j = 0;
        while j < p.l {
            mul_add(&mut w, &a[i][j], &z[j]);
            j += 1;
        }
        let mut ct = zero();
        mul_add(&mut ct, &c, &t1);
        n = 0;
        while n < N {
            w[n] = sub_q(w[n], ct[n]);
            n += 1;
        }
        inv_ntt(&mut w);
        let mut hi = zero();
        n = 0;
        while n < N {
            hi[n] = use_hint(p, hints[i][n] as u32, w[n]);
            n += 1;
        }
        pack(&mut w1, &hi, p.w1_bits());
        i += 1;
    }
    let mut want = [0u8; 64];
    let mut h = Sponge::shake256();
    h.absorb(mu);
    h.absorb(&w1);
    h.squeeze(&mut want[..p.ctilde]);
    let mut diff = 0u8;
    i = 0;
    while i < p.ctilde {
        diff |= want[i] ^ ctilde[i];
        i += 1;
    }
    diff == 0
}

/// Algorithm 7, ML-DSA.Sign_internal, on the concatenation of `parts`.
pub fn sign_internal(p: &Params, sk: &[u8], parts: &[&[u8]], rnd: &[u8; 32]) -> Option<Vec<u8>> {
    if sk.len() != p.sk_len() {
        return None;
    }
    let mu = mu_of(&sk[64..128], parts);
    sign_mu(p, sk, &mu, rnd)
}

/// Algorithm 8, ML-DSA.Verify_internal, on the concatenation of `parts`.
pub fn verify_internal(p: &Params, pk: &[u8], parts: &[&[u8]], sig: &[u8]) -> bool {
    if pk.len() != p.pk_len() {
        return false;
    }
    let whole: [&[u8]; 1] = [pk];
    let tr = h64(&whole);
    let mu = mu_of(&tr, parts);
    verify_mu(p, pk, &mu, sig)
}

/// Algorithm 2, ML-DSA.Sign, with the randomness given by the caller.
pub fn sign(p: &Params, sk: &[u8], msg: &[u8], ctx: &[u8], rnd: &[u8; 32]) -> Option<Vec<u8>> {
    if ctx.len() > 255 {
        return None;
    }
    let head = [0u8, ctx.len() as u8];
    let parts: [&[u8]; 3] = [&head, ctx, msg];
    sign_internal(p, sk, &parts, rnd)
}

/// Algorithm 3, ML-DSA.Verify.
pub fn verify(p: &Params, pk: &[u8], msg: &[u8], ctx: &[u8], sig: &[u8]) -> bool {
    if ctx.len() > 255 {
        return false;
    }
    let head = [0u8, ctx.len() as u8];
    let parts: [&[u8]; 3] = [&head, ctx, msg];
    verify_internal(p, pk, &parts, sig)
}

/// The pre-hash functions that HashML-DSA can use here.
pub const PH_SHA256: u8 = 1;
pub const PH_SHA512: u8 = 3;
pub const PH_SHA3_256: u8 = 8;
pub const PH_SHA3_512: u8 = 10;
pub const PH_SHAKE128: u8 = 11;
pub const PH_SHAKE256: u8 = 12;

/// OID || PH(msg). The last byte of each OID under 2.16.840.1.101.3.4.2
/// is the `ph` constant. Returns None for an unknown function.
fn prehash(ph: u8, msg: &[u8]) -> Option<Vec<u8>> {
    let oid = [0x06u8, 0x09, 0x60, 0x86, 0x48, 0x01, 0x65, 0x03, 0x04, 0x02, ph];
    let mut out = Vec::new();
    append(&mut out, &oid);
    if ph == PH_SHA256 {
        append(&mut out, &sha2::sha256(msg));
    } else if ph == PH_SHA512 {
        append(&mut out, &sha2::sha512(msg));
    } else if ph == PH_SHA3_256 {
        append(&mut out, &sha3::sha3_256(msg));
    } else if ph == PH_SHA3_512 {
        append(&mut out, &sha3::sha3_512(msg));
    } else if ph == PH_SHAKE128 {
        let mut d = [0u8; 32];
        sha3::shake128(msg, &mut d);
        append(&mut out, &d);
    } else if ph == PH_SHAKE256 {
        let mut d = [0u8; 64];
        sha3::shake256(msg, &mut d);
        append(&mut out, &d);
    } else {
        return None;
    }
    Some(out)
}

/// Algorithm 4, HashML-DSA.Sign, with the randomness given by the caller.
pub fn sign_prehash(p: &Params, sk: &[u8], msg: &[u8], ctx: &[u8], ph: u8, rnd: &[u8; 32]) -> Option<Vec<u8>> {
    if ctx.len() > 255 {
        return None;
    }
    let digest = match prehash(ph, msg) {
        Some(d) => d,
        None => return None,
    };
    let head = [1u8, ctx.len() as u8];
    let parts: [&[u8]; 3] = [&head, ctx, &digest];
    sign_internal(p, sk, &parts, rnd)
}

/// Algorithm 5, HashML-DSA.Verify.
pub fn verify_prehash(p: &Params, pk: &[u8], msg: &[u8], ctx: &[u8], ph: u8, sig: &[u8]) -> bool {
    if ctx.len() > 255 {
        return false;
    }
    let digest = match prehash(ph, msg) {
        Some(d) => d,
        None => return false,
    };
    let head = [1u8, ctx.len() as u8];
    let parts: [&[u8]; 3] = [&head, ctx, &digest];
    verify_internal(p, pk, &parts, sig)
}
