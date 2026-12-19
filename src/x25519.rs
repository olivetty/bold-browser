// Copyright 2026 olivetty (https://github.com/olivetty)
// SPDX-License-Identifier: AGPL-3.0-only

//! X25519 (RFC 7748), the key exchange of TLS 1.3. The field arithmetic follows TweetNaCl (public domain): an
//! element of GF(2^255 - 19) is sixteen signed limbs of 16 bits. Every step runs the same way for every secret.

type Gf = [i64; 16];

fn carry(o: &mut Gf) {
    let mut i = 0;
    while i < 16 {
        o[i] += 1 << 16;
        let c = o[i] >> 16;
        if i < 15 {
            o[i + 1] += c - 1;
        } else {
            o[0] += 38 * (c - 1);
        }
        o[i] -= c * 65536;
        i += 1;
    }
}

/// Swaps `p` and `q` when `b` is 1, and leaves them when it is 0, without a branch.
fn select(p: &mut Gf, q: &mut Gf, b: i64) {
    let c = !(b - 1);
    let mut i = 0;
    while i < 16 {
        let t = c & (p[i] ^ q[i]);
        p[i] ^= t;
        q[i] ^= t;
        i += 1;
    }
}

fn pack(n: &Gf) -> [u8; 32] {
    let mut t = *n;
    carry(&mut t);
    carry(&mut t);
    carry(&mut t);
    let mut m: Gf = [0; 16];
    let mut round = 0;
    while round < 2 {
        m[0] = t[0] - 0xffed;
        let mut i = 1;
        while i < 15 {
            m[i] = t[i] - 0xffff - ((m[i - 1] >> 16) & 1);
            m[i - 1] &= 0xffff;
            i += 1;
        }
        m[15] = t[15] - 0x7fff - ((m[14] >> 16) & 1);
        let b = (m[15] >> 16) & 1;
        m[14] &= 0xffff;
        select(&mut t, &mut m, 1 - b);
        round += 1;
    }
    let mut o = [0u8; 32];
    let mut i = 0;
    while i < 16 {
        o[2 * i] = (t[i] & 0xff) as u8;
        o[2 * i + 1] = ((t[i] >> 8) & 0xff) as u8;
        i += 1;
    }
    o
}

fn unpack(n: &[u8; 32]) -> Gf {
    let mut o: Gf = [0; 16];
    let mut i = 0;
    while i < 16 {
        o[i] = (n[2 * i] as i64) + ((n[2 * i + 1] as i64) << 8);
        i += 1;
    }
    o[15] &= 0x7fff;
    o
}

fn add(a: &Gf, b: &Gf) -> Gf {
    let mut o: Gf = [0; 16];
    let mut i = 0;
    while i < 16 {
        o[i] = a[i] + b[i];
        i += 1;
    }
    o
}

fn sub(a: &Gf, b: &Gf) -> Gf {
    let mut o: Gf = [0; 16];
    let mut i = 0;
    while i < 16 {
        o[i] = a[i] - b[i];
        i += 1;
    }
    o
}

fn mul(a: &Gf, b: &Gf) -> Gf {
    let mut t = [0i64; 31];
    let mut i = 0;
    while i < 16 {
        let mut j = 0;
        while j < 16 {
            t[i + j] += a[i] * b[j];
            j += 1;
        }
        i += 1;
    }
    i = 0;
    while i < 15 {
        t[i] += 38 * t[i + 16];
        i += 1;
    }
    let mut o: Gf = [0; 16];
    i = 0;
    while i < 16 {
        o[i] = t[i];
        i += 1;
    }
    carry(&mut o);
    carry(&mut o);
    o
}

fn square(a: &Gf) -> Gf {
    mul(a, a)
}

/// `i` to the power p - 2, which is its inverse.
fn invert(i: &Gf) -> Gf {
    let mut c = *i;
    let mut a: i32 = 253;
    while a >= 0 {
        c = square(&c);
        if a != 2 && a != 4 {
            c = mul(&c, i);
        }
        a -= 1;
    }
    c
}

pub fn x25519(scalar: &[u8; 32], point: &[u8; 32]) -> [u8; 32] {
    let mut z = *scalar;
    z[31] = (z[31] & 127) | 64;
    z[0] &= 248;
    let x = unpack(point);
    let mut a: Gf = [0; 16];
    let mut b: Gf = x;
    let mut c: Gf = [0; 16];
    let mut d: Gf = [0; 16];
    a[0] = 1;
    d[0] = 1;
    let mut a24: Gf = [0; 16];
    a24[0] = 0xDB41;
    a24[1] = 1;
    let mut i: i32 = 254;
    while i >= 0 {
        let byte = z[(i / 8) as usize];
        let r = ((byte >> ((i % 8) as u32)) & 1) as i64;
        select(&mut a, &mut b, r);
        select(&mut c, &mut d, r);
        let mut e = add(&a, &c);
        a = sub(&a, &c);
        c = add(&b, &d);
        b = sub(&b, &d);
        d = square(&e);
        let f = square(&a);
        a = mul(&c, &a);
        c = mul(&b, &e);
        e = add(&a, &c);
        a = sub(&a, &c);
        b = square(&a);
        c = sub(&d, &f);
        a = mul(&c, &a24);
        a = add(&a, &d);
        c = mul(&c, &a);
        a = mul(&d, &f);
        d = mul(&b, &x);
        b = square(&e);
        select(&mut a, &mut b, r);
        select(&mut c, &mut d, r);
        i -= 1;
    }
    let inverse = invert(&c);
    let result = mul(&a, &inverse);
    pack(&result)
}

pub fn public_key(secret: &[u8; 32]) -> [u8; 32] {
    let mut base = [0u8; 32];
    base[0] = 9;
    x25519(secret, &base)
}
