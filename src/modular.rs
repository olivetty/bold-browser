// Copyright 2026 olivetty (https://github.com/olivetty)
// SPDX-License-Identifier: AGPL-3.0-only

//! Arithmetic modulo an odd number of any size, for checking signatures: RSA (2048 to 8192 bits) and ECDSA on P-256
//! and P-384. A number is a little-endian vector of 32-bit limbs, as long as the modulus. Products use Montgomery's
//! method (CIOS, as src/p256.rs does for P-256 alone). Everything here is public data, so nothing tries to run in
//! constant time.

pub struct Modulus {
    pub m: Vec<u32>,
    /// -m⁻¹ mod 2³².
    n0: u32,
    /// R² mod m, where R = 2^(32·limbs).
    rr: Vec<u32>,
    /// R mod m: 1 in Montgomery form.
    pub one: Vec<u32>,
}

/// A big-endian number as `limbs` limbs, or None if it does not fit.
pub fn from_be(bytes: &[u8], limbs: usize) -> Option<Vec<u32>> {
    let mut start = 0;
    while start < bytes.len() && bytes[start] == 0 {
        start += 1;
    }
    if bytes.len() - start > 4 * limbs {
        return None;
    }
    let mut out = vec![0u32; limbs];
    let mut i = 0;
    while i < bytes.len() - start {
        let byte = bytes[bytes.len() - 1 - i] as u32;
        out[i / 4] |= byte << (8 * (i % 4));
        i += 1;
    }
    Some(out)
}

/// The low `len` bytes of a number, big-endian.
pub fn to_be(a: &[u32], len: usize) -> Vec<u8> {
    let mut out = vec![0u8; len];
    let mut i = 0;
    while i < len && i < 4 * a.len() {
        out[len - 1 - i] = (a[i / 4] >> (8 * (i % 4))) as u8;
        i += 1;
    }
    out
}

/// a < b, for numbers of the same length.
pub fn below(a: &[u32], b: &[u32]) -> bool {
    let mut i = a.len();
    while i > 0 {
        i -= 1;
        if a[i] != b[i] {
            return a[i] < b[i];
        }
    }
    false
}

pub fn is_zero(a: &[u32]) -> bool {
    let mut i = 0;
    while i < a.len() {
        if a[i] != 0 {
            return false;
        }
        i += 1;
    }
    true
}

pub fn equal(a: &[u32], b: &[u32]) -> bool {
    if a.len() != b.len() {
        return false;
    }
    let mut i = 0;
    while i < a.len() {
        if a[i] != b[i] {
            return false;
        }
        i += 1;
    }
    true
}

/// a -= b, returning the borrow.
fn sub_in_place(a: &mut [u32], b: &[u32]) -> u32 {
    let mut borrow = 0u64;
    let mut i = 0;
    while i < a.len() {
        let d = (a[i] as u64).wrapping_sub(b[i] as u64).wrapping_sub(borrow);
        a[i] = d as u32;
        borrow = (d >> 63) & 1;
        i += 1;
    }
    borrow as u32
}

/// a += b, returning the carry.
fn add_in_place(a: &mut [u32], b: &[u32]) -> u32 {
    let mut carry = 0u64;
    let mut i = 0;
    while i < a.len() {
        let s = a[i] as u64 + b[i] as u64 + carry;
        a[i] = s as u32;
        carry = s >> 32;
        i += 1;
    }
    carry as u32
}

impl Modulus {
    /// The modulus given big-endian; None unless it is odd and above 1.
    pub fn new(bytes: &[u8]) -> Option<Modulus> {
        let mut start = 0;
        while start < bytes.len() && bytes[start] == 0 {
            start += 1;
        }
        let size = bytes.len() - start;
        if size == 0 {
            return None;
        }
        let limbs = (size + 3) / 4;
        let m = from_be(&bytes[start..], limbs)?;
        if m[0] & 1 == 0 || (limbs == 1 && m[0] == 1) {
            return None;
        }
        // Newton's iteration doubles the correct low bits of m⁻¹ mod 2³² each time: 3, 6, 12, 24, 48.
        let mut x = m[0];
        let mut k = 0;
        while k < 4 {
            x = x.wrapping_mul(2u32.wrapping_sub(m[0].wrapping_mul(x)));
            k += 1;
        }
        let mut modulus = Modulus { m, n0: x.wrapping_neg(), rr: Vec::new(), one: Vec::new() };
        // R mod m: 2^(bits-1) is below m, and a few doublings modulo m take it to 2^(32·limbs).
        let bits = modulus.bits();
        let mut r = vec![0u32; limbs];
        r[(bits - 1) / 32] = 1 << ((bits - 1) % 32);
        let mut step = 0;
        while step < 32 * limbs - bits + 1 {
            modulus.double(&mut r);
            step += 1;
        }
        modulus.one = r.clone();
        // R² mod m is 2^(32·limbs) in Montgomery form: 2 in that form is 2R mod m, raised to the power 32·limbs by
        // Montgomery products, which need neither R² nor anything else not yet known.
        modulus.double(&mut r);
        let exponent = ((32 * limbs) as u32).to_be_bytes();
        modulus.rr = modulus.pow(&r, &exponent);
        Some(modulus)
    }

    /// a = 2a mod m, for a below m.
    fn double(&self, a: &mut Vec<u32>) {
        let mut carry = 0u32;
        let mut i = 0;
        while i < a.len() {
            let next = a[i] >> 31;
            a[i] = (a[i] << 1) | carry;
            carry = next;
            i += 1;
        }
        if carry != 0 || !below(a, &self.m) {
            sub_in_place(a, &self.m);
        }
    }

    pub fn limbs(&self) -> usize {
        self.m.len()
    }

    pub fn bits(&self) -> usize {
        let top = self.m[self.m.len() - 1];
        32 * (self.m.len() - 1) + (32 - top.leading_zeros() as usize)
    }

    /// a·b·R⁻¹ mod m, for a and b below m (CIOS).
    pub fn mul(&self, a: &[u32], b: &[u32]) -> Vec<u32> {
        let k = self.m.len();
        let mut t = vec![0u32; k + 2];
        let mut i = 0;
        while i < k {
            let mut c = 0u64;
            let mut j = 0;
            while j < k {
                let s = t[j] as u64 + (a[j] as u64) * (b[i] as u64) + c;
                t[j] = s as u32;
                c = s >> 32;
                j += 1;
            }
            let s = t[k] as u64 + c;
            t[k] = s as u32;
            t[k + 1] = (s >> 32) as u32;
            let q = t[0].wrapping_mul(self.n0);
            let s = t[0] as u64 + (q as u64) * (self.m[0] as u64);
            let mut c = s >> 32;
            j = 1;
            while j < k {
                let s = t[j] as u64 + (q as u64) * (self.m[j] as u64) + c;
                t[j - 1] = s as u32;
                c = s >> 32;
                j += 1;
            }
            let s = t[k] as u64 + c;
            t[k - 1] = s as u32;
            t[k] = t[k + 1] + (s >> 32) as u32;
            t[k + 1] = 0;
            i += 1;
        }
        let high = t[k];
        t.truncate(k);
        if high != 0 || !below(&t, &self.m) {
            sub_in_place(&mut t, &self.m);
        }
        t
    }

    /// Into Montgomery form: a·R mod m.
    pub fn enter(&self, a: &[u32]) -> Vec<u32> {
        self.mul(a, &self.rr)
    }

    /// Out of Montgomery form: a·R⁻¹ mod m.
    pub fn leave(&self, a: &[u32]) -> Vec<u32> {
        let mut unit = vec![0u32; self.m.len()];
        unit[0] = 1;
        self.mul(a, &unit)
    }

    pub fn add(&self, a: &[u32], b: &[u32]) -> Vec<u32> {
        let mut s = a.to_vec();
        let carry = add_in_place(&mut s, b);
        if carry != 0 || !below(&s, &self.m) {
            sub_in_place(&mut s, &self.m);
        }
        s
    }

    pub fn sub(&self, a: &[u32], b: &[u32]) -> Vec<u32> {
        let mut d = a.to_vec();
        if sub_in_place(&mut d, b) != 0 {
            add_in_place(&mut d, &self.m);
        }
        d
    }

    /// a mod m, for a below 2m.
    pub fn reduce_once(&self, a: &[u32]) -> Vec<u32> {
        let mut r = a.to_vec();
        if !below(&r, &self.m) {
            sub_in_place(&mut r, &self.m);
        }
        r
    }

    /// base^exp, base in Montgomery form and the result too; exp big-endian.
    pub fn pow(&self, base: &[u32], exp: &[u8]) -> Vec<u32> {
        let mut r = self.one.clone();
        let mut i = 0;
        while i < exp.len() {
            let mut bit = 8;
            while bit > 0 {
                bit -= 1;
                r = self.mul(&r, &r);
                if (exp[i] >> bit) & 1 == 1 {
                    r = self.mul(&r, base);
                }
            }
            i += 1;
        }
        r
    }

    /// a⁻¹ = a^(m-2), for a prime m; a and the result in Montgomery form.
    pub fn invert(&self, a: &[u32]) -> Vec<u32> {
        let mut e = self.m.clone();
        let mut two = vec![0u32; e.len()];
        two[0] = 2;
        sub_in_place(&mut e, &two);
        let bytes = to_be(&e, 4 * e.len());
        self.pow(a, &bytes)
    }
}
