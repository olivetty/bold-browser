// ML-KEM (FIPS 203): key generation, encapsulation and decapsulation for
// ML-KEM-512, ML-KEM-768 and ML-KEM-1024.
//
// Ported from the algorithms in FIPS 203. The functions are the
// "internal" derandomized ones: the caller supplies the seeds d, z and m.
// Kyber of round 3, which ML-KEM replaced, is in kyber.rs.
//
// Plain loops and fixed-size arrays only, so the file builds with both
// rustc and the Rattle Rust dialect.

pub mod kyber;

use sha3::Sponge;

const N: usize = 256;
const Q: u32 = 3329;
const KMAX: usize = 4;

type Poly = [u32; N];
type PolyVec = [Poly; KMAX];

#[derive(Clone, Copy)]
pub struct Params {
    pub k: usize,
    pub eta1: usize,
    pub eta2: usize,
    pub du: usize,
    pub dv: usize,
}

pub const MLKEM512: Params = Params { k: 2, eta1: 3, eta2: 2, du: 10, dv: 4 };
pub const MLKEM768: Params = Params { k: 3, eta1: 2, eta2: 2, du: 10, dv: 4 };
pub const MLKEM1024: Params = Params { k: 4, eta1: 2, eta2: 2, du: 11, dv: 5 };

impl Params {
    pub fn ek_len(&self) -> usize {
        384 * self.k + 32
    }

    pub fn dk_len(&self) -> usize {
        768 * self.k + 96
    }

    pub fn ct_len(&self) -> usize {
        32 * (self.du * self.k + self.dv)
    }
}

// 17^bitrev7(i) mod q, and 17^(2 bitrev7(i) + 1) mod q.
const ZETAS: [u32; 128] = [
    1, 1729, 2580, 3289, 2642, 630, 1897, 848, 1062, 1919, 193, 797,
    2786, 3260, 569, 1746, 296, 2447, 1339, 1476, 3046, 56, 2240, 1333,
    1426, 2094, 535, 2882, 2393, 2879, 1974, 821, 289, 331, 3253, 1756,
    1197, 2304, 2277, 2055, 650, 1977, 2513, 632, 2865, 33, 1320, 1915,
    2319, 1435, 807, 452, 1438, 2868, 1534, 2402, 2647, 2617, 1481, 648,
    2474, 3110, 1227, 910, 17, 2761, 583, 2649, 1637, 723, 2288, 1100,
    1409, 2662, 3281, 233, 756, 2156, 3015, 3050, 1703, 1651, 2789, 1789,
    1847, 952, 1461, 2687, 939, 2308, 2437, 2388, 733, 2337, 268, 641,
    1584, 2298, 2037, 3220, 375, 2549, 2090, 1645, 1063, 319, 2773, 757,
    2099, 561, 2466, 2594, 2804, 1092, 403, 1026, 1143, 2150, 2775, 886,
    1722, 1212, 1874, 1029, 2110, 2935, 885, 2154,
];

const GAMMAS: [u32; 128] = [
    17, 3312, 2761, 568, 583, 2746, 2649, 680, 1637, 1692, 723, 2606,
    2288, 1041, 1100, 2229, 1409, 1920, 2662, 667, 3281, 48, 233, 3096,
    756, 2573, 2156, 1173, 3015, 314, 3050, 279, 1703, 1626, 1651, 1678,
    2789, 540, 1789, 1540, 1847, 1482, 952, 2377, 1461, 1868, 2687, 642,
    939, 2390, 2308, 1021, 2437, 892, 2388, 941, 733, 2596, 2337, 992,
    268, 3061, 641, 2688, 1584, 1745, 2298, 1031, 2037, 1292, 3220, 109,
    375, 2954, 2549, 780, 2090, 1239, 1645, 1684, 1063, 2266, 319, 3010,
    2773, 556, 757, 2572, 2099, 1230, 561, 2768, 2466, 863, 2594, 735,
    2804, 525, 1092, 2237, 403, 2926, 1026, 2303, 1143, 2186, 2150, 1179,
    2775, 554, 886, 2443, 1722, 1607, 1212, 2117, 1874, 1455, 1029, 2300,
    2110, 1219, 2935, 394, 885, 2444, 2154, 1175,
];

/// Floor of n / q, for n < 2^26, without a division instruction.
fn div_q(n: u32) -> u32 {
    let est = (((n as u64) * 20158) >> 26) as u32;
    let r = n - est * Q;
    // est is the quotient or one less, so r < 2q.
    est + ((Q - 1).wrapping_sub(r) >> 31)
}

/// n mod q, for n < 2^26.
fn reduce(n: u32) -> u32 {
    n - div_q(n) * Q
}

fn add_q(a: u32, b: u32) -> u32 {
    let s = a + b;
    // Subtract q when s >= q, without a branch.
    let over = (Q - 1).wrapping_sub(s) >> 31;
    s - over * Q
}

fn sub_q(a: u32, b: u32) -> u32 {
    add_q(a, Q - b)
}

fn mul_q(a: u32, b: u32) -> u32 {
    reduce(a * b)
}

fn ntt(f: &mut Poly) {
    let mut i = 1;
    let mut len = 128;
    while len >= 2 {
        let mut start = 0;
        while start < N {
            let zeta = ZETAS[i];
            i += 1;
            let mut j = start;
            while j < start + len {
                let t = mul_q(zeta, f[j + len]);
                f[j + len] = sub_q(f[j], t);
                f[j] = add_q(f[j], t);
                j += 1;
            }
            start += 2 * len;
        }
        len /= 2;
    }
}

fn inv_ntt(f: &mut Poly) {
    let mut i = 127;
    let mut len = 2;
    while len <= 128 {
        let mut start = 0;
        while start < N {
            let zeta = ZETAS[i];
            i -= 1;
            let mut j = start;
            while j < start + len {
                let t = f[j];
                f[j] = add_q(t, f[j + len]);
                f[j + len] = mul_q(zeta, sub_q(f[j + len], t));
                j += 1;
            }
            start += 2 * len;
        }
        len *= 2;
    }
    let mut j = 0;
    while j < N {
        f[j] = mul_q(f[j], 3303);
        j += 1;
    }
}

/// acc += f * g in the NTT domain.
fn mul_add(acc: &mut Poly, f: &Poly, g: &Poly) {
    let mut i = 0;
    while i < 128 {
        let a0 = f[2 * i];
        let a1 = f[2 * i + 1];
        let b0 = g[2 * i];
        let b1 = g[2 * i + 1];
        let c0 = add_q(mul_q(a0, b0), mul_q(mul_q(a1, b1), GAMMAS[i]));
        let c1 = add_q(mul_q(a0, b1), mul_q(a1, b0));
        acc[2 * i] = add_q(acc[2 * i], c0);
        acc[2 * i + 1] = add_q(acc[2 * i + 1], c1);
        i += 1;
    }
}

fn poly_add(a: &mut Poly, b: &Poly) {
    let mut i = 0;
    while i < N {
        a[i] = add_q(a[i], b[i]);
        i += 1;
    }
}

fn compress(x: u32, d: usize) -> u32 {
    div_q((x << d as u32) + 1664) & ((1u32 << d as u32) - 1)
}

fn decompress(y: u32, d: usize) -> u32 {
    (y * Q + (1u32 << (d as u32 - 1))) >> d as u32
}

/// Packs 256 values of d bits each into out[..32 * d].
fn byte_encode(f: &Poly, d: usize, out: &mut [u8]) {
    let mut acc = 0u32;
    let mut bits = 0;
    let mut at = 0;
    let mut i = 0;
    while i < N {
        acc |= f[i] << bits as u32;
        bits += d;
        while bits >= 8 {
            out[at] = acc as u8;
            at += 1;
            acc >>= 8;
            bits -= 8;
        }
        i += 1;
    }
}

/// Unpacks 256 values of d bits each. For d = 12 the values are not reduced.
fn byte_decode(bytes: &[u8], d: usize) -> Poly {
    let mut f = [0u32; N];
    let mask = (1u32 << d as u32) - 1;
    let mut acc = 0u32;
    let mut bits = 0;
    let mut at = 0;
    let mut i = 0;
    while i < N {
        while bits < d {
            acc |= (bytes[at] as u32) << bits as u32;
            at += 1;
            bits += 8;
        }
        f[i] = acc & mask;
        acc >>= d as u32;
        bits -= d;
        i += 1;
    }
    f
}

/// Algorithm 7: a uniform element of T_q from rho, j and i.
fn sample_ntt(rho: &[u8], j: u8, i: u8) -> Poly {
    let mut xof = Sponge::shake128();
    xof.absorb(rho);
    xof.absorb(&[j, i]);
    let mut a = [0u32; N];
    let mut n = 0;
    let mut buf = [0u8; 168];
    while n < N {
        xof.squeeze(&mut buf);
        let mut p = 0;
        while p < 168 && n < N {
            let d1 = (buf[p] as u32) | (((buf[p + 1] as u32) & 15) << 8);
            let d2 = ((buf[p + 1] as u32) >> 4) | ((buf[p + 2] as u32) << 4);
            if d1 < Q {
                a[n] = d1;
                n += 1;
            }
            if d2 < Q && n < N {
                a[n] = d2;
                n += 1;
            }
            p += 3;
        }
    }
    a
}

fn bit(bytes: &[u8], i: usize) -> u32 {
    ((bytes[i / 8] >> (i % 8) as u32) & 1) as u32
}

/// Algorithm 8 on PRF_eta(seed, nonce).
fn sample_cbd(seed: &[u8], nonce: u8, eta: usize) -> Poly {
    let mut buf = [0u8; 192];
    let mut prf = Sponge::shake256();
    prf.absorb(seed);
    prf.absorb(&[nonce]);
    prf.squeeze(&mut buf[..64 * eta]);
    let mut f = [0u32; N];
    let mut i = 0;
    while i < N {
        let mut x = 0;
        let mut y = 0;
        let mut j = 0;
        while j < eta {
            x += bit(&buf, 2 * i * eta + j);
            y += bit(&buf, 2 * i * eta + eta + j);
            j += 1;
        }
        f[i] = sub_q(x, y);
        i += 1;
    }
    f
}

fn zero_vec() -> PolyVec {
    [[0u32; N]; KMAX]
}

fn g(parts: &[&[u8]]) -> [u8; 64] {
    let mut h = Sponge::sha3_512();
    let mut i = 0;
    while i < parts.len() {
        h.absorb(parts[i]);
        i += 1;
    }
    let mut out = [0u8; 64];
    h.squeeze(&mut out);
    out
}

fn expand_a(p: &Params, rho: &[u8]) -> [PolyVec; KMAX] {
    let mut a = [zero_vec(); KMAX];
    let mut i = 0;
    while i < p.k {
        let mut j = 0;
        while j < p.k {
            a[i][j] = sample_ntt(rho, j as u8, i as u8);
            j += 1;
        }
        i += 1;
    }
    a
}

/// Algorithm 13, from the hash of its seed on. Returns (ek, dk_pke).
fn pke_keygen(p: &Params, gs: &[u8; 64]) -> (Vec<u8>, Vec<u8>) {
    let rho = &gs[0..32];
    let sigma = &gs[32..64];
    let a = expand_a(p, rho);
    let mut s = zero_vec();
    let mut e = zero_vec();
    let mut nonce = 0u8;
    let mut i = 0;
    while i < p.k {
        s[i] = sample_cbd(sigma, nonce, p.eta1);
        nonce += 1;
        i += 1;
    }
    i = 0;
    while i < p.k {
        e[i] = sample_cbd(sigma, nonce, p.eta1);
        nonce += 1;
        i += 1;
    }
    i = 0;
    while i < p.k {
        ntt(&mut s[i]);
        ntt(&mut e[i]);
        i += 1;
    }
    let mut ek = vec![0u8; p.ek_len()];
    let mut dk = vec![0u8; 384 * p.k];
    i = 0;
    while i < p.k {
        let mut t = e[i];
        let mut j = 0;
        while j < p.k {
            mul_add(&mut t, &a[i][j], &s[j]);
            j += 1;
        }
        byte_encode(&t, 12, &mut ek[384 * i..384 * (i + 1)]);
        byte_encode(&s[i], 12, &mut dk[384 * i..384 * (i + 1)]);
        i += 1;
    }
    i = 0;
    while i < 32 {
        ek[384 * p.k + i] = rho[i];
        i += 1;
    }
    (ek, dk)
}

/// Algorithm 14.
fn pke_encrypt(p: &Params, ek: &[u8], m: &[u8], r: &[u8]) -> Vec<u8> {
    let mut t = zero_vec();
    let mut i = 0;
    while i < p.k {
        t[i] = byte_decode(&ek[384 * i..384 * (i + 1)], 12);
        // ML-KEM has refused larger numbers by now, and Kyber allows them.
        let mut n = 0;
        while n < N {
            t[i][n] = reduce(t[i][n]);
            n += 1;
        }
        i += 1;
    }
    let rho = &ek[384 * p.k..384 * p.k + 32];
    let a = expand_a(p, rho);
    let mut y = zero_vec();
    let mut e1 = zero_vec();
    let mut nonce = 0u8;
    i = 0;
    while i < p.k {
        y[i] = sample_cbd(r, nonce, p.eta1);
        nonce += 1;
        i += 1;
    }
    i = 0;
    while i < p.k {
        e1[i] = sample_cbd(r, nonce, p.eta2);
        nonce += 1;
        i += 1;
    }
    let e2 = sample_cbd(r, nonce, p.eta2);
    i = 0;
    while i < p.k {
        ntt(&mut y[i]);
        i += 1;
    }
    let mut c = vec![0u8; p.ct_len()];
    let ulen = 32 * p.du;
    i = 0;
    while i < p.k {
        let mut u = [0u32; N];
        let mut j = 0;
        while j < p.k {
            mul_add(&mut u, &a[j][i], &y[j]);
            j += 1;
        }
        inv_ntt(&mut u);
        poly_add(&mut u, &e1[i]);
        let mut n = 0;
        while n < N {
            u[n] = compress(u[n], p.du);
            n += 1;
        }
        byte_encode(&u, p.du, &mut c[ulen * i..ulen * (i + 1)]);
        i += 1;
    }
    let mut v = [0u32; N];
    i = 0;
    while i < p.k {
        mul_add(&mut v, &t[i], &y[i]);
        i += 1;
    }
    inv_ntt(&mut v);
    poly_add(&mut v, &e2);
    let mu = byte_decode(m, 1);
    let mut n = 0;
    while n < N {
        v[n] = compress(add_q(v[n], decompress(mu[n], 1)), p.dv);
        n += 1;
    }
    let start = ulen * p.k;
    byte_encode(&v, p.dv, &mut c[start..start + 32 * p.dv]);
    c
}

/// Algorithm 15.
fn pke_decrypt(p: &Params, dk: &[u8], c: &[u8]) -> [u8; 32] {
    let ulen = 32 * p.du;
    let mut w = [0u32; N];
    let mut i = 0;
    while i < p.k {
        let mut u = byte_decode(&c[ulen * i..ulen * (i + 1)], p.du);
        let mut n = 0;
        while n < N {
            u[n] = decompress(u[n], p.du);
            n += 1;
        }
        ntt(&mut u);
        let mut s = byte_decode(&dk[384 * i..384 * (i + 1)], 12);
        n = 0;
        while n < N {
            s[n] = reduce(s[n]);
            n += 1;
        }
        mul_add(&mut w, &s, &u);
        i += 1;
    }
    inv_ntt(&mut w);
    let start = ulen * p.k;
    let v = byte_decode(&c[start..start + 32 * p.dv], p.dv);
    let mut n = 0;
    while n < N {
        w[n] = compress(sub_q(decompress(v[n], p.dv), w[n]), 1);
        n += 1;
    }
    let mut m = [0u8; 32];
    byte_encode(&w, 1, &mut m);
    m
}

/// The modulus check of FIPS 203 section 7.2: ek has the right length and
/// every coefficient is below q.
pub fn check_ek(p: &Params, ek: &[u8]) -> bool {
    if ek.len() != p.ek_len() {
        return false;
    }
    let mut ok = true;
    let mut i = 0;
    while i < p.k {
        let f = byte_decode(&ek[384 * i..384 * (i + 1)], 12);
        let mut n = 0;
        while n < N {
            if f[n] >= Q {
                ok = false;
            }
            n += 1;
        }
        i += 1;
    }
    ok
}

/// The checks of FIPS 203 section 7.3 on a decapsulation key: its length
/// and the hash of the encapsulation key that it holds.
pub fn check_dk(p: &Params, dk: &[u8]) -> bool {
    if dk.len() != p.dk_len() {
        return false;
    }
    let ek = &dk[384 * p.k..768 * p.k + 32];
    let h = sha3::sha3_256(ek);
    let mut diff = 0u8;
    let mut i = 0;
    while i < 32 {
        diff |= h[i] ^ dk[768 * p.k + 32 + i];
        i += 1;
    }
    diff == 0
}

/// dk = dk_pke || ek || H(ek) || z.
fn full_dk(dk_pke: &[u8], ek: &[u8], z: &[u8; 32]) -> Vec<u8> {
    let h = sha3::sha3_256(ek);
    let parts: [&[u8]; 4] = [dk_pke, ek, &h, z];
    let mut dk = Vec::new();
    let mut i = 0;
    while i < 4 {
        let mut j = 0;
        while j < parts[i].len() {
            dk.push(parts[i][j]);
            j += 1;
        }
        i += 1;
    }
    dk
}

/// Algorithm 16, ML-KEM.KeyGen_internal. Returns (ek, dk).
pub fn keygen(p: &Params, d: &[u8; 32], z: &[u8; 32]) -> (Vec<u8>, Vec<u8>) {
    let kb = [p.k as u8];
    let parts: [&[u8]; 2] = [d, &kb];
    let (ek, dk_pke) = pke_keygen(p, &g(&parts));
    let dk = full_dk(&dk_pke, &ek, z);
    (ek, dk)
}

/// Algorithm 17, ML-KEM.Encaps_internal, after the checks on ek.
/// Returns (ciphertext, shared key), or None if ek is malformed.
pub fn encaps(p: &Params, ek: &[u8], m: &[u8; 32]) -> Option<(Vec<u8>, [u8; 32])> {
    if !check_ek(p, ek) {
        return None;
    }
    let h = sha3::sha3_256(ek);
    let parts: [&[u8]; 2] = [m, &h];
    let kr = g(&parts);
    let c = pke_encrypt(p, ek, m, &kr[32..64]);
    let mut key = [0u8; 32];
    let mut i = 0;
    while i < 32 {
        key[i] = kr[i];
        i += 1;
    }
    Some((c, key))
}

/// Algorithm 18, ML-KEM.Decaps_internal, after the checks on dk and c.
/// Returns the shared key, or None if dk or c is malformed.
pub fn decaps(p: &Params, dk: &[u8], c: &[u8]) -> Option<[u8; 32]> {
    if c.len() != p.ct_len() || !check_dk(p, dk) {
        return None;
    }
    let dk_pke = &dk[0..384 * p.k];
    let ek = &dk[384 * p.k..768 * p.k + 32];
    let h = &dk[768 * p.k + 32..768 * p.k + 64];
    let z = &dk[768 * p.k + 64..768 * p.k + 96];
    let m = pke_decrypt(p, dk_pke, c);
    let parts: [&[u8]; 2] = [&m, h];
    let kr = g(&parts);
    let mut reject = [0u8; 32];
    let mut j = Sponge::shake256();
    j.absorb(z);
    j.absorb(c);
    j.squeeze(&mut reject);
    let c2 = pke_encrypt(p, ek, &m, &kr[32..64]);
    // Pick the rejection key when the ciphertexts differ, without a branch.
    let mut diff = 0u8;
    let mut i = 0;
    while i < c.len() {
        diff |= c[i] ^ c2[i];
        i += 1;
    }
    // mask is 0xff when diff != 0, and 0 otherwise.
    let mask = (((diff as u32).wrapping_neg() >> 8) & 0xff) as u8;
    let mut key = [0u8; 32];
    i = 0;
    while i < 32 {
        key[i] = (kr[i] & !mask) | (reject[i] & mask);
        i += 1;
    }
    Some(key)
}
