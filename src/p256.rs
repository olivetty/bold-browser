// Copyright 2026 olivetty (https://github.com/olivetty)
// SPDX-License-Identifier: AGPL-3.0-only

//! ECDH on P-256 (secp256r1), the key exchange some servers want instead of X25519: in TLS 1.3 they ask for it
//! with a HelloRetryRequest, in TLS 1.2 they choose it in their ServerKeyExchange.
//!
//! Field elements are eight 32-bit limbs, least significant first, kept in Montgomery form (times 2^256 mod p) and
//! multiplied by CIOS Montgomery multiplication; since p ends in 32 one bits, -1/p mod 2^32 is 1. Points are
//! projective, added and doubled by the complete formulas for a = -3 of Renes, Costello and Batina
//! (https://eprint.iacr.org/2015/1060, Algorithms 4 and 6, as written in RustCrypto's primeorder crate), which have
//! no special case for the point at infinity or for adding a point to itself. The scalar multiplication doubles and
//! adds at every bit and picks the result with a mask, so its steps do not depend on the secret.
//! Constants: RFC 5903 section 3.1; tests: RFC 5903 section 8.1.

type Fe = [u32; 8];

const P: Fe = [0xffffffff, 0xffffffff, 0xffffffff, 0, 0, 0, 1, 0xffffffff];
/// The group's order n.
const N: Fe = [0xfc632551, 0xf3b9cac2, 0xa7179e84, 0xbce6faad, 0xffffffff, 0xffffffff, 0, 0xffffffff];
/// 2^512 mod p, to bring a number into Montgomery form.
const RR: Fe = [3, 0, 0xffffffff, 0xfffffffb, 0xfffffffe, 0xffffffff, 0xfffffffd, 4];
/// 1 in Montgomery form (2^256 mod p).
const ONE: Fe = [1, 0, 0, 0xffffffff, 0xffffffff, 0xffffffff, 0xfffffffe, 0];
/// b in Montgomery form.
const B: Fe = [0x29c4bddf, 0xd89cdf62, 0x78843090, 0xacf005cd, 0xf7212ed6, 0xe5a220ab, 0x04874834, 0xdc30061d];
const GX: [u8; 32] = [
    0x6b, 0x17, 0xd1, 0xf2, 0xe1, 0x2c, 0x42, 0x47, 0xf8, 0xbc, 0xe6, 0xe5, 0x63, 0xa4, 0x40, 0xf2, 0x77, 0x03, 0x7d,
    0x81, 0x2d, 0xeb, 0x33, 0xa0, 0xf4, 0xa1, 0x39, 0x45, 0xd8, 0x98, 0xc2, 0x96,
];
const GY: [u8; 32] = [
    0x4f, 0xe3, 0x42, 0xe2, 0xfe, 0x1a, 0x7f, 0x9b, 0x8e, 0xe7, 0xeb, 0x4a, 0x7c, 0x0f, 0x9e, 0x16, 0x2b, 0xce, 0x33,
    0x57, 0x6b, 0x31, 0x5e, 0xce, 0xcb, 0xb6, 0x40, 0x68, 0x37, 0xbf, 0x51, 0xf5,
];

const LOW: u64 = 0xffffffff;

/// `t` minus p if that is not negative, else `t`; `t` is below 2p, with `top` its ninth limb (0 or 1).
fn reduce(t: &[u64; 8], top: u64) -> Fe {
    let mut r = [0u64; 8];
    let mut borrow = 0u64;
    let mut j = 0;
    while j < 8 {
        let d = t[j].wrapping_sub(P[j] as u64).wrapping_sub(borrow);
        r[j] = d & LOW;
        borrow = d >> 63;
        j += 1;
    }
    let keep = top.wrapping_sub(borrow) >> 63;
    let mask = 0u64.wrapping_sub(keep);
    let mut out = [0u32; 8];
    j = 0;
    while j < 8 {
        out[j] = (((t[j] & mask) | (r[j] & !mask)) & LOW) as u32;
        j += 1;
    }
    out
}

fn add(a: &Fe, b: &Fe) -> Fe {
    let mut t = [0u64; 8];
    let mut carry = 0u64;
    let mut j = 0;
    while j < 8 {
        let s = (a[j] as u64) + (b[j] as u64) + carry;
        t[j] = s & LOW;
        carry = s >> 32;
        j += 1;
    }
    reduce(&t, carry)
}

fn sub(a: &Fe, b: &Fe) -> Fe {
    let mut t = [0u64; 8];
    let mut borrow = 0u64;
    let mut j = 0;
    while j < 8 {
        let d = (a[j] as u64).wrapping_sub(b[j] as u64).wrapping_sub(borrow);
        t[j] = d & LOW;
        borrow = d >> 63;
        j += 1;
    }
    // Below zero: add p back.
    let mask = 0u64.wrapping_sub(borrow);
    let mut out = [0u32; 8];
    let mut carry = 0u64;
    j = 0;
    while j < 8 {
        let s = t[j] + ((P[j] as u64) & mask) + carry;
        out[j] = (s & LOW) as u32;
        carry = s >> 32;
        j += 1;
    }
    out
}

/// a * b / 2^256 mod p.
fn mul(a: &Fe, b: &Fe) -> Fe {
    let mut t = [0u64; 10];
    let mut i = 0;
    while i < 8 {
        let bi = b[i] as u64;
        let mut c = 0u64;
        let mut j = 0;
        while j < 8 {
            // At most (2^32 - 1) + (2^32 - 1)^2 + (2^32 - 1) = 2^64 - 1.
            let s = t[j] + (a[j] as u64) * bi + c;
            t[j] = s & LOW;
            c = s >> 32;
            j += 1;
        }
        let s = t[8] + c;
        t[8] = s & LOW;
        t[9] = s >> 32;
        let m = t[0];
        let s = t[0] + m * (P[0] as u64);
        c = s >> 32;
        j = 1;
        while j < 8 {
            let s = t[j] + m * (P[j] as u64) + c;
            t[j - 1] = s & LOW;
            c = s >> 32;
            j += 1;
        }
        let s = t[8] + c;
        t[7] = s & LOW;
        t[8] = t[9] + (s >> 32);
        i += 1;
    }
    let low = [t[0], t[1], t[2], t[3], t[4], t[5], t[6], t[7]];
    reduce(&low, t[8])
}

fn square(a: &Fe) -> Fe {
    mul(a, a)
}

/// a to the power p - 2, its inverse (0 for 0). The exponent is public, so the branch on its bits gives nothing away.
fn invert(a: &Fe) -> Fe {
    let mut e = P;
    e[0] = 0xfffffffd;
    let mut r = ONE;
    let mut i = 0;
    while i < 256 {
        let bit = 255 - i;
        r = square(&r);
        if (e[bit / 32] >> (bit % 32)) & 1 == 1 {
            r = mul(&r, a);
        }
        i += 1;
    }
    r
}

fn from_bytes(b: &[u8; 32]) -> Fe {
    let mut out = [0u32; 8];
    let mut k = 0;
    while k < 8 {
        let at = 28 - 4 * k;
        out[k] = ((b[at] as u32) << 24) | ((b[at + 1] as u32) << 16) | ((b[at + 2] as u32) << 8) | (b[at + 3] as u32);
        k += 1;
    }
    out
}

fn to_bytes(a: &Fe) -> [u8; 32] {
    let mut out = [0u8; 32];
    let mut k = 0;
    while k < 8 {
        let at = 28 - 4 * k;
        out[at] = ((a[k] >> 24) & 0xff) as u8;
        out[at + 1] = ((a[k] >> 16) & 0xff) as u8;
        out[at + 2] = ((a[k] >> 8) & 0xff) as u8;
        out[at + 3] = (a[k] & 0xff) as u8;
        k += 1;
    }
    out
}

/// Whether a < m, both plain numbers.
fn below(a: &Fe, m: &Fe) -> bool {
    let mut borrow = 0u64;
    let mut j = 0;
    while j < 8 {
        let d = (a[j] as u64).wrapping_sub(m[j] as u64).wrapping_sub(borrow);
        borrow = d >> 63;
        j += 1;
    }
    borrow == 1
}

fn equal(a: &Fe, b: &Fe) -> bool {
    let mut diff = 0u32;
    let mut j = 0;
    while j < 8 {
        diff |= a[j] ^ b[j];
        j += 1;
    }
    diff == 0
}

struct Point {
    x: Fe,
    y: Fe,
    z: Fe,
}

fn three(a: &Fe) -> Fe {
    add(&add(a, a), a)
}

/// The complete addition for a = -3 (Renes, Costello and Batina, Algorithm 4).
fn point_add(p: &Point, q: &Point) -> Point {
    let xx = mul(&p.x, &q.x);
    let yy = mul(&p.y, &q.y);
    let zz = mul(&p.z, &q.z);
    let xy = sub(&mul(&add(&p.x, &p.y), &add(&q.x, &q.y)), &add(&xx, &yy));
    let yz = sub(&mul(&add(&p.y, &p.z), &add(&q.y, &q.z)), &add(&yy, &zz));
    let xz = sub(&mul(&add(&p.x, &p.z), &add(&q.x, &q.z)), &add(&xx, &zz));
    let bzz3 = three(&sub(&xz, &mul(&B, &zz)));
    let yy_m = sub(&yy, &bzz3);
    let yy_p = add(&yy, &bzz3);
    let zz3 = three(&zz);
    let bxz3 = three(&sub(&mul(&B, &xz), &add(&zz3, &xx)));
    let xx3_m_zz3 = sub(&three(&xx), &zz3);
    Point {
        x: sub(&mul(&yy_p, &xy), &mul(&yz, &bxz3)),
        y: add(&mul(&yy_p, &yy_m), &mul(&xx3_m_zz3, &bxz3)),
        z: add(&mul(&yy_m, &yz), &mul(&xy, &xx3_m_zz3)),
    }
}

/// Doubling for a = -3 (Renes, Costello and Batina, Algorithm 6).
fn point_double(p: &Point) -> Point {
    let xx = square(&p.x);
    let yy = square(&p.y);
    let zz = square(&p.z);
    let xy = mul(&p.x, &p.y);
    let xy2 = add(&xy, &xy);
    let xz = mul(&p.x, &p.z);
    let xz2 = add(&xz, &xz);
    let bzz3 = three(&sub(&mul(&B, &zz), &xz2));
    let yy_m = sub(&yy, &bzz3);
    let yy_p = add(&yy, &bzz3);
    let y_frag = mul(&yy_p, &yy_m);
    let x_frag = mul(&yy_m, &xy2);
    let zz3 = three(&zz);
    let bxz6 = three(&sub(&mul(&B, &xz2), &add(&zz3, &xx)));
    let xx3_m_zz3 = sub(&three(&xx), &zz3);
    let yz = mul(&p.y, &p.z);
    let yz2 = add(&yz, &yz);
    let yz2yy = mul(&yz2, &yy);
    let twice = add(&yz2yy, &yz2yy);
    Point {
        x: sub(&x_frag, &mul(&bxz6, &yz2)),
        y: add(&y_frag, &mul(&xx3_m_zz3, &bxz6)),
        z: add(&twice, &twice),
    }
}

/// `a` where `pick` is 0, `b` where it is all ones.
fn choose(a: &Fe, b: &Fe, pick: u32) -> Fe {
    let mut out = [0u32; 8];
    let mut j = 0;
    while j < 8 {
        out[j] = (a[j] & !pick) | (b[j] & pick);
        j += 1;
    }
    out
}

/// k times `p`, with k the 32 bytes big-endian.
fn times(k: &[u8; 32], p: &Point) -> Point {
    let mut r = Point { x: [0; 8], y: ONE, z: [0; 8] };
    let mut i = 0;
    while i < 256 {
        let bit = ((k[i / 8] >> (7 - (i % 8))) & 1) as u32;
        let pick = 0u32.wrapping_sub(bit);
        let d = point_double(&r);
        let s = point_add(&d, p);
        r = Point { x: choose(&d.x, &s.x, pick), y: choose(&d.y, &s.y, pick), z: choose(&d.z, &s.z, pick) };
        i += 1;
    }
    r
}

/// The affine x and y, plain; `None` for the point at infinity.
fn affine(p: &Point) -> Option<(Fe, Fe)> {
    if equal(&p.z, &[0; 8]) {
        return None;
    }
    let zi = invert(&p.z);
    let one = [1u32, 0, 0, 0, 0, 0, 0, 0];
    Some((mul(&mul(&p.x, &zi), &one), mul(&mul(&p.y, &zi), &one)))
}

/// Whether the 32 bytes are a usable secret: not 0 and below n. Random bytes are not, about once in 2^32.
pub fn valid_secret(k: &[u8; 32]) -> bool {
    let v = from_bytes(k);
    !equal(&v, &[0; 8]) && below(&v, &N)
}

fn encode(x: &Fe, y: &Fe) -> [u8; 65] {
    let mut out = [0u8; 65];
    out[0] = 4;
    let xb = to_bytes(x);
    let yb = to_bytes(y);
    let mut i = 0;
    while i < 32 {
        out[1 + i] = xb[i];
        out[33 + i] = yb[i];
        i += 1;
    }
    out
}

/// The public key of `secret`, uncompressed: 4, then x and y.
pub fn public_key(secret: &[u8; 32]) -> [u8; 65] {
    let g = Point { x: mul(&from_bytes(&GX), &RR), y: mul(&from_bytes(&GY), &RR), z: ONE };
    match affine(&times(secret, &g)) {
        Some((x, y)) => encode(&x, &y),
        None => [0u8; 65],
    }
}

/// The shared secret with the peer's uncompressed public key: the x of secret times that point. `None` if the key is
/// not a point of the curve (NIST SP 800-56A rev. 3, 5.6.2.3.4) or the result is the point at infinity.
pub fn shared(secret: &[u8; 32], peer: &[u8]) -> Option<[u8; 32]> {
    if peer.len() != 65 || peer[0] != 4 {
        return None;
    }
    let mut xb = [0u8; 32];
    let mut yb = [0u8; 32];
    let mut i = 0;
    while i < 32 {
        xb[i] = peer[1 + i];
        yb[i] = peer[33 + i];
        i += 1;
    }
    let x = from_bytes(&xb);
    let y = from_bytes(&yb);
    if !below(&x, &P) || !below(&y, &P) {
        return None;
    }
    let xm = mul(&x, &RR);
    let ym = mul(&y, &RR);
    // y^2 = x^3 - 3x + b
    let right = add(&sub(&mul(&square(&xm), &xm), &three(&xm)), &B);
    if !equal(&square(&ym), &right) {
        return None;
    }
    let point = Point { x: xm, y: ym, z: ONE };
    match affine(&times(secret, &point)) {
        Some((sx, _)) => Some(to_bytes(&sx)),
        None => None,
    }
}
