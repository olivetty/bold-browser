// Copyright 2026 olivetty (https://github.com/olivetty)
// SPDX-License-Identifier: AGPL-3.0-only

//! ECDSA verification (SEC 1 v2, 4.1.4) on P-256 and P-384, whose parameters come from RFC 5903 3.1 and 3.2. Both
//! curves have a = -3, so the complete formulas of Renes, Costello and Batina serve both (as in src/p256.rs).
//! Signatures are DER (RFC 3279 2.2.3), read strictly.

use crate::der::{unsigned, Der, INTEGER, SEQUENCE};
use crate::modular::{below, equal, from_be, is_zero, Modulus};

pub struct Curve {
    p: Modulus,
    n: Modulus,
    /// b, Gx and Gy in Montgomery form.
    b: Vec<u32>,
    gx: Vec<u32>,
    gy: Vec<u32>,
    /// The size of a coordinate in bytes.
    size: usize,
}

const P256_P: [u8; 32] = [
    0xff, 0xff, 0xff, 0xff, 0x00, 0x00, 0x00, 0x01, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
    0x00, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff,
];
const P256_B: [u8; 32] = [
    0x5a, 0xc6, 0x35, 0xd8, 0xaa, 0x3a, 0x93, 0xe7, 0xb3, 0xeb, 0xbd, 0x55, 0x76, 0x98, 0x86, 0xbc, 0x65, 0x1d, 0x06,
    0xb0, 0xcc, 0x53, 0xb0, 0xf6, 0x3b, 0xce, 0x3c, 0x3e, 0x27, 0xd2, 0x60, 0x4b,
];
const P256_N: [u8; 32] = [
    0xff, 0xff, 0xff, 0xff, 0x00, 0x00, 0x00, 0x00, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xbc, 0xe6, 0xfa,
    0xad, 0xa7, 0x17, 0x9e, 0x84, 0xf3, 0xb9, 0xca, 0xc2, 0xfc, 0x63, 0x25, 0x51,
];
const P256_GX: [u8; 32] = [
    0x6b, 0x17, 0xd1, 0xf2, 0xe1, 0x2c, 0x42, 0x47, 0xf8, 0xbc, 0xe6, 0xe5, 0x63, 0xa4, 0x40, 0xf2, 0x77, 0x03, 0x7d,
    0x81, 0x2d, 0xeb, 0x33, 0xa0, 0xf4, 0xa1, 0x39, 0x45, 0xd8, 0x98, 0xc2, 0x96,
];
const P256_GY: [u8; 32] = [
    0x4f, 0xe3, 0x42, 0xe2, 0xfe, 0x1a, 0x7f, 0x9b, 0x8e, 0xe7, 0xeb, 0x4a, 0x7c, 0x0f, 0x9e, 0x16, 0x2b, 0xce, 0x33,
    0x57, 0x6b, 0x31, 0x5e, 0xce, 0xcb, 0xb6, 0x40, 0x68, 0x37, 0xbf, 0x51, 0xf5,
];

const P384_P: [u8; 48] = [
    0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff,
    0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xfe, 0xff, 0xff, 0xff, 0xff, 0x00, 0x00,
    0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0xff, 0xff, 0xff, 0xff,
];
const P384_B: [u8; 48] = [
    0xb3, 0x31, 0x2f, 0xa7, 0xe2, 0x3e, 0xe7, 0xe4, 0x98, 0x8e, 0x05, 0x6b, 0xe3, 0xf8, 0x2d, 0x19, 0x18, 0x1d, 0x9c,
    0x6e, 0xfe, 0x81, 0x41, 0x12, 0x03, 0x14, 0x08, 0x8f, 0x50, 0x13, 0x87, 0x5a, 0xc6, 0x56, 0x39, 0x8d, 0x8a, 0x2e,
    0xd1, 0x9d, 0x2a, 0x85, 0xc8, 0xed, 0xd3, 0xec, 0x2a, 0xef,
];
const P384_N: [u8; 48] = [
    0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff,
    0xff, 0xff, 0xff, 0xff, 0xff, 0xc7, 0x63, 0x4d, 0x81, 0xf4, 0x37, 0x2d, 0xdf, 0x58, 0x1a, 0x0d, 0xb2, 0x48, 0xb0,
    0xa7, 0x7a, 0xec, 0xec, 0x19, 0x6a, 0xcc, 0xc5, 0x29, 0x73,
];
const P384_GX: [u8; 48] = [
    0xaa, 0x87, 0xca, 0x22, 0xbe, 0x8b, 0x05, 0x37, 0x8e, 0xb1, 0xc7, 0x1e, 0xf3, 0x20, 0xad, 0x74, 0x6e, 0x1d, 0x3b,
    0x62, 0x8b, 0xa7, 0x9b, 0x98, 0x59, 0xf7, 0x41, 0xe0, 0x82, 0x54, 0x2a, 0x38, 0x55, 0x02, 0xf2, 0x5d, 0xbf, 0x55,
    0x29, 0x6c, 0x3a, 0x54, 0x5e, 0x38, 0x72, 0x76, 0x0a, 0xb7,
];
const P384_GY: [u8; 48] = [
    0x36, 0x17, 0xde, 0x4a, 0x96, 0x26, 0x2c, 0x6f, 0x5d, 0x9e, 0x98, 0xbf, 0x92, 0x92, 0xdc, 0x29, 0xf8, 0xf4, 0x1d,
    0xbd, 0x28, 0x9a, 0x14, 0x7c, 0xe9, 0xda, 0x31, 0x13, 0xb5, 0xf0, 0xb8, 0xc0, 0x0a, 0x60, 0xb1, 0xce, 0x1d, 0x7e,
    0x81, 0x9d, 0x7a, 0x43, 0x1d, 0x7c, 0x90, 0xea, 0x0e, 0x5f,
];

fn curve(p: &[u8], b: &[u8], n: &[u8], gx: &[u8], gy: &[u8]) -> Option<Curve> {
    let pm = Modulus::new(p)?;
    let nm = Modulus::new(n)?;
    let limbs = pm.limbs();
    let b = pm.enter(&from_be(b, limbs)?);
    let gx = pm.enter(&from_be(gx, limbs)?);
    let gy = pm.enter(&from_be(gy, limbs)?);
    Some(Curve { p: pm, n: nm, b, gx, gy, size: p.len() })
}

pub fn p256() -> Option<Curve> {
    curve(&P256_P, &P256_B, &P256_N, &P256_GX, &P256_GY)
}

pub fn p384() -> Option<Curve> {
    curve(&P384_P, &P384_B, &P384_N, &P384_GX, &P384_GY)
}

/// A point in projective coordinates, Montgomery form; Z = 0 is the point at infinity.
struct Point {
    x: Vec<u32>,
    y: Vec<u32>,
    z: Vec<u32>,
}

fn three(c: &Curve, a: &[u32]) -> Vec<u32> {
    c.p.add(&c.p.add(a, a), a)
}

/// The complete addition for a = -3 (Renes, Costello and Batina, Algorithm 4).
fn add(c: &Curve, p: &Point, q: &Point) -> Point {
    let f = &c.p;
    let xx = f.mul(&p.x, &q.x);
    let yy = f.mul(&p.y, &q.y);
    let zz = f.mul(&p.z, &q.z);
    let xy = f.sub(&f.mul(&f.add(&p.x, &p.y), &f.add(&q.x, &q.y)), &f.add(&xx, &yy));
    let yz = f.sub(&f.mul(&f.add(&p.y, &p.z), &f.add(&q.y, &q.z)), &f.add(&yy, &zz));
    let xz = f.sub(&f.mul(&f.add(&p.x, &p.z), &f.add(&q.x, &q.z)), &f.add(&xx, &zz));
    let bzz3 = three(c, &f.sub(&xz, &f.mul(&c.b, &zz)));
    let yy_m = f.sub(&yy, &bzz3);
    let yy_p = f.add(&yy, &bzz3);
    let zz3 = three(c, &zz);
    let bxz3 = three(c, &f.sub(&f.mul(&c.b, &xz), &f.add(&zz3, &xx)));
    let xx3_m_zz3 = f.sub(&three(c, &xx), &zz3);
    Point {
        x: f.sub(&f.mul(&yy_p, &xy), &f.mul(&yz, &bxz3)),
        y: f.add(&f.mul(&yy_p, &yy_m), &f.mul(&xx3_m_zz3, &bxz3)),
        z: f.add(&f.mul(&yy_m, &yz), &f.mul(&xy, &xx3_m_zz3)),
    }
}

/// Doubling for a = -3 (Renes, Costello and Batina, Algorithm 6), cheaper than adding a point to itself.
fn double(c: &Curve, p: &Point) -> Point {
    let f = &c.p;
    let xx = f.mul(&p.x, &p.x);
    let yy = f.mul(&p.y, &p.y);
    let zz = f.mul(&p.z, &p.z);
    let xy = f.mul(&p.x, &p.y);
    let xy2 = f.add(&xy, &xy);
    let xz = f.mul(&p.x, &p.z);
    let xz2 = f.add(&xz, &xz);
    let bzz3 = three(c, &f.sub(&f.mul(&c.b, &zz), &xz2));
    let yy_m = f.sub(&yy, &bzz3);
    let yy_p = f.add(&yy, &bzz3);
    let y_frag = f.mul(&yy_p, &yy_m);
    let x_frag = f.mul(&yy_m, &xy2);
    let zz3 = three(c, &zz);
    let bxz6 = three(c, &f.sub(&f.mul(&c.b, &xz2), &f.add(&zz3, &xx)));
    let xx3_m_zz3 = f.sub(&three(c, &xx), &zz3);
    let yz = f.mul(&p.y, &p.z);
    let yz2 = f.add(&yz, &yz);
    let yz2yy = f.mul(&yz2, &yy);
    let twice = f.add(&yz2yy, &yz2yy);
    Point {
        x: f.sub(&x_frag, &f.mul(&bxz6, &yz2)),
        y: f.add(&y_frag, &f.mul(&xx3_m_zz3, &bxz6)),
        z: f.add(&twice, &twice),
    }
}

/// a·P + b·Q in one pass from the top bit (Shamir's trick), with P + Q computed once. The scalars are public, so the
/// time may depend on them.
fn twice_times(c: &Curve, a: &[u32], p: &Point, b: &[u32], q: &Point) -> Point {
    let limbs = c.p.limbs();
    let pq = add(c, p, q);
    let mut r = Point { x: vec![0u32; limbs], y: c.p.one.clone(), z: vec![0u32; limbs] };
    let mut i = a.len();
    while i > 0 {
        i -= 1;
        let mut bit = 32;
        while bit > 0 {
            bit -= 1;
            r = double(c, &r);
            let x = (a[i] >> bit) & 1 == 1;
            let y = (b[i] >> bit) & 1 == 1;
            if x && y {
                r = add(c, &r, &pq);
            } else if x {
                r = add(c, &r, p);
            } else if y {
                r = add(c, &r, q);
            }
        }
    }
    r
}

/// The two integers of an ECDSA-Sig-Value, each of at most `size` bytes.
fn signature(sig: &[u8], size: usize) -> Option<(&[u8], &[u8])> {
    let mut outer = Der::new(sig);
    let body = outer.read(SEQUENCE)?;
    if !outer.done() {
        return None;
    }
    let mut inner = Der::new(body);
    let r = unsigned(inner.read(INTEGER)?)?;
    let s = unsigned(inner.read(INTEGER)?)?;
    if !inner.done() || r.len() > size || s.len() > size {
        return None;
    }
    Some((r, s))
}

/// Whether `sig` is a valid signature of the message whose hash is `hash`, by the key `point` (uncompressed: 04, X, Y).
pub fn verify(c: &Curve, point: &[u8], hash: &[u8], sig: &[u8]) -> bool {
    let size = c.size;
    let limbs = c.p.limbs();
    if point.len() != 1 + 2 * size || point[0] != 4 {
        return false;
    }
    let (x, y) = match (from_be(&point[1..1 + size], limbs), from_be(&point[1 + size..], limbs)) {
        (Some(x), Some(y)) => (x, y),
        _ => return false,
    };
    if !below(&x, &c.p.m) || !below(&y, &c.p.m) {
        return false;
    }
    // The key must be on the curve: y² = x³ - 3x + b.
    let f = &c.p;
    let xm = f.enter(&x);
    let ym = f.enter(&y);
    let right = f.add(&f.sub(&f.mul(&f.mul(&xm, &xm), &xm), &three(c, &xm)), &c.b);
    if !equal(&f.mul(&ym, &ym), &right) {
        return false;
    }
    // Step 1: r and s in [1, n-1].
    let (rb, sb) = match signature(sig, size) {
        Some(v) => v,
        None => return false,
    };
    let (r, s) = match (from_be(rb, limbs), from_be(sb, limbs)) {
        (Some(r), Some(s)) => (r, s),
        _ => return false,
    };
    if is_zero(&r) || is_zero(&s) || !below(&r, &c.n.m) || !below(&s, &c.n.m) {
        return false;
    }
    // Step 3: e from the leftmost bits of the hash; n has 8·size bits for both curves, so whole bytes.
    let left = if hash.len() > size { &hash[..size] } else { hash };
    let e = match from_be(left, limbs) {
        Some(e) => c.n.reduce_once(&e),
        None => return false,
    };
    // Step 4: u1 = e/s and u2 = r/s mod n. w is 1/s in Montgomery form, so a product with it leaves that form.
    let w = c.n.invert(&c.n.enter(&s));
    let u1 = c.n.mul(&e, &w);
    let u2 = c.n.mul(&r, &w);
    // Step 5: R = u1·G + u2·Q, not the point at infinity.
    let g = Point { x: c.gx.clone(), y: c.gy.clone(), z: f.one.clone() };
    let q = Point { x: xm, y: ym, z: f.one.clone() };
    let big_r = twice_times(c, &u1, &g, &u2, &q);
    if is_zero(&big_r.z) {
        return false;
    }
    // Steps 6 to 8: v = x_R mod n, which must be r. x_R is below p, and p < 2n for both curves.
    let x_r = f.leave(&f.mul(&big_r.x, &f.invert(&big_r.z)));
    equal(&c.n.reduce_once(&x_r), &r)
}
