// Copyright 2026 olivetty (https://github.com/olivetty)
// SPDX-License-Identifier: AGPL-3.0-only

//! X25519 (RFC 7748), the key exchange of TLS 1.3, alone and inside X25519MLKEM768.
//!
//! An element of GF(2^255 - 19) is five limbs of 51 bits in u64, multiplied through u128: the radix of
//! curve25519-donna-c64 (Adam Langley, public domain, https://github.com/agl/curve25519-donna) and of
//! curve25519-dalek's u64 backend (BSD-3-Clause, backend/serial/u64/field.rs). The products, the carries and the
//! bounds below follow dalek's, whose comments prove them; the ladder is RFC 7748's, section 5; the chain of the
//! inversion is donna-c64's `crecip` (from Bernstein's). Thomas Pornin's "On multiplications with unsaturated limbs"
//! (NCC Group, 2023) explains why 51-bit limbs are the fast choice for code without add-with-carry.
//!
//! Every step runs the same way for every secret: no branch and no index depends on the scalar or the point. The
//! arithmetic on limbs is written `wrapping_*` because the bounds below keep it from wrapping; a checked operation
//! would add a branch on a secret value (Valgrind found those in the TweetNaCl version this replaces).
//!
//! Bounds, as in dalek: `mul` and `square` take limbs under 2^54 and give limbs under 2^(51 + e), e < 1e-10;
//! `sub` takes a first operand under 2^64 - 2^55 and a second at most 2^55 - 304, and gives limbs under 2^(51 + e);
//! `add` of two limbs under 2^(51 + e) gives limbs under 2^53, which `mul` and `square` accept.

type Fe = [u64; 5];

const MASK: u64 = (1 << 51) - 1;

/// 16p in radix 2^51, added before a subtraction so that no limb goes below zero.
const SIXTEEN_P: Fe = [(1 << 55) - 304, (1 << 55) - 16, (1 << 55) - 16, (1 << 55) - 16, (1 << 55) - 16];

fn m(x: u64, y: u64) -> u128 {
    (x as u128).wrapping_mul(y as u128)
}

/// Weak reduction: limbs under 2^64 become limbs under 2^(51 + e). The largest carry out is under 2^13, and the
/// carry into limb 0 is at most 19 * 2^13.
fn reduce(l: Fe) -> Fe {
    [
        (l[0] & MASK).wrapping_add((l[4] >> 51).wrapping_mul(19)),
        (l[1] & MASK).wrapping_add(l[0] >> 51),
        (l[2] & MASK).wrapping_add(l[1] >> 51),
        (l[3] & MASK).wrapping_add(l[2] >> 51),
        (l[4] & MASK).wrapping_add(l[3] >> 51),
    ]
}

fn add(a: &Fe, b: &Fe) -> Fe {
    [
        a[0].wrapping_add(b[0]),
        a[1].wrapping_add(b[1]),
        a[2].wrapping_add(b[2]),
        a[3].wrapping_add(b[3]),
        a[4].wrapping_add(b[4]),
    ]
}

fn sub(a: &Fe, b: &Fe) -> Fe {
    reduce([
        a[0].wrapping_add(SIXTEEN_P[0]).wrapping_sub(b[0]),
        a[1].wrapping_add(SIXTEEN_P[1]).wrapping_sub(b[1]),
        a[2].wrapping_add(SIXTEEN_P[2]).wrapping_sub(b[2]),
        a[3].wrapping_add(SIXTEEN_P[3]).wrapping_sub(b[3]),
        a[4].wrapping_add(SIXTEEN_P[4]).wrapping_sub(b[4]),
    ])
}

/// The carries after a product. Each c[i] is under 2^(108.27 + 2b) for limbs under 2^(51 + b), b < 3, so every
/// carry fits in 64 bits; the last one is under 2^59.33, so limb 0 plus 19 times it stays under 2^63.58.
fn carry(c0: u128, c1: u128, c2: u128, c3: u128, c4: u128) -> Fe {
    let c1 = c1.wrapping_add(((c0 >> 51) as u64) as u128);
    let c2 = c2.wrapping_add(((c1 >> 51) as u64) as u128);
    let c3 = c3.wrapping_add(((c2 >> 51) as u64) as u128);
    let c4 = c4.wrapping_add(((c3 >> 51) as u64) as u128);
    let top = (c4 >> 51) as u64;
    let o0 = ((c0 as u64) & MASK).wrapping_add(top.wrapping_mul(19));
    [o0 & MASK, ((c1 as u64) & MASK).wrapping_add(o0 >> 51), (c2 as u64) & MASK, (c3 as u64) & MASK, (c4 as u64) & MASK]
}

fn mul(a: &Fe, b: &Fe) -> Fe {
    let b1 = b[1].wrapping_mul(19);
    let b2 = b[2].wrapping_mul(19);
    let b3 = b[3].wrapping_mul(19);
    let b4 = b[4].wrapping_mul(19);
    let c0 = m(a[0], b[0]).wrapping_add(m(a[4], b1)).wrapping_add(m(a[3], b2)).wrapping_add(m(a[2], b3)).wrapping_add(m(a[1], b4));
    let c1 = m(a[1], b[0]).wrapping_add(m(a[0], b[1])).wrapping_add(m(a[4], b2)).wrapping_add(m(a[3], b3)).wrapping_add(m(a[2], b4));
    let c2 = m(a[2], b[0]).wrapping_add(m(a[1], b[1])).wrapping_add(m(a[0], b[2])).wrapping_add(m(a[4], b3)).wrapping_add(m(a[3], b4));
    let c3 = m(a[3], b[0]).wrapping_add(m(a[2], b[1])).wrapping_add(m(a[1], b[2])).wrapping_add(m(a[0], b[3])).wrapping_add(m(a[4], b4));
    let c4 = m(a[4], b[0]).wrapping_add(m(a[3], b[1])).wrapping_add(m(a[2], b[2])).wrapping_add(m(a[1], b[3])).wrapping_add(m(a[0], b[4]));
    carry(c0, c1, c2, c3, c4)
}

fn square(a: &Fe) -> Fe {
    let a3 = a[3].wrapping_mul(19);
    let a4 = a[4].wrapping_mul(19);
    let c0 = m(a[0], a[0]).wrapping_add(m(a[1], a4).wrapping_add(m(a[2], a3)).wrapping_mul(2));
    let c1 = m(a[3], a3).wrapping_add(m(a[0], a[1]).wrapping_add(m(a[2], a4)).wrapping_mul(2));
    let c2 = m(a[1], a[1]).wrapping_add(m(a[0], a[2]).wrapping_add(m(a[4], a3)).wrapping_mul(2));
    let c3 = m(a[4], a4).wrapping_add(m(a[0], a[3]).wrapping_add(m(a[1], a[2])).wrapping_mul(2));
    let c4 = m(a[2], a[2]).wrapping_add(m(a[0], a[4]).wrapping_add(m(a[1], a[3])).wrapping_mul(2));
    carry(c0, c1, c2, c3, c4)
}

/// `a` squared `k` times, k at least 1.
fn square_times(a: &Fe, k: u32) -> Fe {
    let mut r = square(a);
    let mut i = 1;
    while i < k {
        r = square(&r);
        i += 1;
    }
    r
}

/// `a` times 121665 (RFC 7748's a24): every limb product is under 2^(51 + e + 17), and the carries as in `carry`.
fn mul_a24(a: &Fe) -> Fe {
    carry(m(a[0], 121665), m(a[1], 121665), m(a[2], 121665), m(a[3], 121665), m(a[4], 121665))
}

/// `z` to the power p - 2 = 2^255 - 21, its inverse: donna-c64's chain, 254 squarings and 11 products.
fn invert(z: &Fe) -> Fe {
    let z2 = square(z); // 2
    let t = square_times(&z2, 2); // 8
    let z9 = mul(&t, z); // 9
    let z11 = mul(&z9, &z2); // 11
    let t = square(&z11); // 22
    let z5 = mul(&t, &z9); // 2^5 - 2^0
    let t = square_times(&z5, 5); // 2^10 - 2^5
    let z10 = mul(&t, &z5); // 2^10 - 2^0
    let t = square_times(&z10, 10); // 2^20 - 2^10
    let z20 = mul(&t, &z10); // 2^20 - 2^0
    let t = square_times(&z20, 20); // 2^40 - 2^20
    let t = mul(&t, &z20); // 2^40 - 2^0
    let t = square_times(&t, 10); // 2^50 - 2^10
    let z50 = mul(&t, &z10); // 2^50 - 2^0
    let t = square_times(&z50, 50); // 2^100 - 2^50
    let z100 = mul(&t, &z50); // 2^100 - 2^0
    let t = square_times(&z100, 100); // 2^200 - 2^100
    let t = mul(&t, &z100); // 2^200 - 2^0
    let t = square_times(&t, 50); // 2^250 - 2^50
    let t = mul(&t, &z50); // 2^250 - 2^0
    let t = square_times(&t, 5); // 2^255 - 2^5
    mul(&t, &z11) // 2^255 - 21
}

fn load8(b: &[u8; 32], at: usize) -> u64 {
    let mut v = 0u64;
    let mut i = 0;
    while i < 8 {
        v |= (b[at + i] as u64) << (8 * i);
        i += 1;
    }
    v
}

/// The 255 low bits of `b`, little-endian (RFC 7748, 5: the top bit of a u-coordinate is ignored).
fn unpack(b: &[u8; 32]) -> Fe {
    [
        load8(b, 0) & MASK,
        (load8(b, 6) >> 3) & MASK,
        (load8(b, 12) >> 6) & MASK,
        (load8(b, 19) >> 1) & MASK,
        (load8(b, 24) >> 12) & MASK,
    ]
}

/// The canonical encoding, as dalek's `as_bytes`: after a weak reduction the value is under 2p, so it is at least p
/// exactly when adding 19 carries out of bit 255; then add 19 times that and drop bit 255.
fn pack(a: &Fe) -> [u8; 32] {
    let mut l = reduce(*a);
    let mut q = l[0].wrapping_add(19) >> 51;
    q = l[1].wrapping_add(q) >> 51;
    q = l[2].wrapping_add(q) >> 51;
    q = l[3].wrapping_add(q) >> 51;
    q = l[4].wrapping_add(q) >> 51;
    l[0] = l[0].wrapping_add(q.wrapping_mul(19));
    l[1] = l[1].wrapping_add(l[0] >> 51);
    l[0] &= MASK;
    l[2] = l[2].wrapping_add(l[1] >> 51);
    l[1] &= MASK;
    l[3] = l[3].wrapping_add(l[2] >> 51);
    l[2] &= MASK;
    l[4] = l[4].wrapping_add(l[3] >> 51);
    l[3] &= MASK;
    l[4] &= MASK;
    let words = [l[0] | (l[1] << 51), (l[1] >> 13) | (l[2] << 38), (l[2] >> 26) | (l[3] << 25), (l[3] >> 39) | (l[4] << 12)];
    let mut o = [0u8; 32];
    let mut i = 0;
    while i < 32 {
        o[i] = (words[i / 8] >> (8 * (i % 8))) as u8;
        i += 1;
    }
    o
}

/// Swaps `p` and `q` when `swap` is 1, and leaves them when it is 0, without a branch.
fn cswap(p: &mut Fe, q: &mut Fe, swap: u64) {
    let mask = 0u64.wrapping_sub(swap);
    let mut i = 0;
    while i < 5 {
        let t = mask & (p[i] ^ q[i]);
        p[i] ^= t;
        q[i] ^= t;
        i += 1;
    }
}

pub fn x25519(scalar: &[u8; 32], point: &[u8; 32]) -> [u8; 32] {
    let mut k = *scalar;
    k[0] &= 248;
    k[31] = (k[31] & 127) | 64;
    let x1 = unpack(point);
    let mut x2: Fe = [1, 0, 0, 0, 0];
    let mut z2: Fe = [0; 5];
    let mut x3: Fe = x1;
    let mut z3: Fe = [1, 0, 0, 0, 0];
    let mut swap = 0u64;
    let mut t: i32 = 254;
    while t >= 0 {
        let bit = ((k[(t / 8) as usize] >> ((t % 8) as u32)) & 1) as u64;
        swap ^= bit;
        cswap(&mut x2, &mut x3, swap);
        cswap(&mut z2, &mut z3, swap);
        swap = bit;
        let a = add(&x2, &z2);
        let aa = square(&a);
        let b = sub(&x2, &z2);
        let bb = square(&b);
        let e = sub(&aa, &bb);
        let c = add(&x3, &z3);
        let d = sub(&x3, &z3);
        let da = mul(&d, &a);
        let cb = mul(&c, &b);
        x3 = square(&add(&da, &cb));
        z3 = mul(&x1, &square(&sub(&da, &cb)));
        x2 = mul(&aa, &bb);
        z2 = mul(&e, &add(&aa, &mul_a24(&e)));
        t -= 1;
    }
    cswap(&mut x2, &mut x3, swap);
    cswap(&mut z2, &mut z3, swap);
    pack(&mul(&x2, &invert(&z2)))
}

pub fn public_key(secret: &[u8; 32]) -> [u8; 32] {
    let mut base = [0u8; 32];
    base[0] = 9;
    x25519(secret, &base)
}
