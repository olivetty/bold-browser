// Copyright 2026 olivetty (https://github.com/olivetty)
// SPDX-License-Identifier: AGPL-3.0-only

//! RSA signature verification (RFC 8017): PKCS#1 v1.5 (8.2.2) and PSS (8.1.2) with MGF1 and a salt as long as the
//! hash, as TLS 1.3 requires (RFC 8446 4.2.3). Keys of 2048 to 8192 bits, public exponents from 3 to 2³³-1 and odd,
//! the limits of rustls-webpki and ring.

use crate::modular::{below, from_be, to_be, Modulus};
use crate::signature::{digest, length, Hash};

/// The DER prefix of DigestInfo for each hash (RFC 8017 9.2, Note 1).
fn digest_info(hash: Hash) -> &'static [u8] {
    match hash {
        Hash::Sha256 => &[0x30, 0x31, 0x30, 0x0d, 0x06, 0x09, 0x60, 0x86, 0x48, 0x01, 0x65, 0x03, 0x04, 0x02, 0x01, 0x05, 0x00, 0x04, 0x20],
        Hash::Sha384 => &[0x30, 0x41, 0x30, 0x0d, 0x06, 0x09, 0x60, 0x86, 0x48, 0x01, 0x65, 0x03, 0x04, 0x02, 0x02, 0x05, 0x00, 0x04, 0x30],
        Hash::Sha512 => &[0x30, 0x51, 0x30, 0x0d, 0x06, 0x09, 0x60, 0x86, 0x48, 0x01, 0x65, 0x03, 0x04, 0x02, 0x03, 0x05, 0x00, 0x04, 0x40],
    }
}

fn acceptable_exponent(e: &[u8]) -> bool {
    let mut start = 0;
    while start < e.len() && e[start] == 0 {
        start += 1;
    }
    let e = &e[start..];
    if e.is_empty() || e.len() > 5 || e[e.len() - 1] & 1 == 0 {
        return false;
    }
    // Below 2³³, and at least 3.
    if e.len() == 5 && e[0] > 1 {
        return false;
    }
    !(e.len() == 1 && e[0] < 3)
}

/// s^e mod n as k bytes, k the length of n, with the modulus's size in bits; None for a key outside the limits or a
/// signature that is not k bytes of a number below n (RFC 8017 8.2.2 steps 1 and 2).
fn open(n: &[u8], e: &[u8], sig: &[u8]) -> Option<(Vec<u8>, usize)> {
    let m = Modulus::new(n)?;
    let bits = m.bits();
    if bits < 2048 || bits > 8192 || !acceptable_exponent(e) {
        return None;
    }
    let k = (bits + 7) / 8;
    if sig.len() != k {
        return None;
    }
    let s = from_be(sig, m.limbs())?;
    if !below(&s, &m.m) {
        return None;
    }
    let r = m.leave(&m.pow(&m.enter(&s), e));
    Some((to_be(&r, k), bits))
}

/// RSAES-PKCS1-v1_5-ENCRYPT (RFC 8017, 7.2.1) of `message` under the key (n, e), with `pad` giving the nonzero padding
/// bytes it needs (at least k - 3 - the message's length); None for a key outside the limits, a message too long, or
/// padding that is short or holds a zero.
pub fn encrypt_pkcs1(n: &[u8], e: &[u8], message: &[u8], pad: &[u8]) -> Option<Vec<u8>> {
    let m = Modulus::new(n)?;
    let bits = m.bits();
    if bits < 2048 || bits > 8192 || !acceptable_exponent(e) {
        return None;
    }
    let k = (bits + 7) / 8;
    if message.len() + 11 > k {
        return None;
    }
    let fill = k - 3 - message.len();
    if pad.len() < fill {
        return None;
    }
    // EM = 0x00 || 0x02 || PS || 0x00 || M, which is below n since n has more than 8(k - 1) bits.
    let mut em = vec![0u8, 2];
    let mut i = 0;
    while i < fill {
        if pad[i] == 0 {
            return None;
        }
        em.push(pad[i]);
        i += 1;
    }
    em.push(0);
    em.extend_from_slice(message);
    let x = from_be(&em, m.limbs())?;
    let c = m.leave(&m.pow(&m.enter(&x), e));
    Some(to_be(&c, k))
}

/// RSASSA-PKCS1-v1_5-VERIFY: the expected block is built and compared whole (8.2.2 step 3 and 4), so nothing in the
/// opened signature is parsed.
pub fn verify_pkcs1(n: &[u8], e: &[u8], hash: Hash, message: &[u8], sig: &[u8]) -> bool {
    let (em, _) = match open(n, e, sig) {
        Some(v) => v,
        None => return false,
    };
    let k = em.len();
    let prefix = digest_info(hash);
    let h = digest(hash, message);
    let t = prefix.len() + h.len();
    if k < t + 11 {
        return false;
    }
    let mut expected = vec![0xffu8; k];
    expected[0] = 0;
    expected[1] = 1;
    expected[k - t - 1] = 0;
    let mut i = 0;
    while i < prefix.len() {
        expected[k - t + i] = prefix[i];
        i += 1;
    }
    i = 0;
    while i < h.len() {
        expected[k - h.len() + i] = h[i];
        i += 1;
    }
    em == expected
}

/// MGF1 (RFC 8017 B.2.1).
fn mgf1(hash: Hash, seed: &[u8], size: usize) -> Vec<u8> {
    let mut out = Vec::new();
    let mut counter = 0u32;
    while out.len() < size {
        let mut input = seed.to_vec();
        input.extend_from_slice(&counter.to_be_bytes());
        out.extend_from_slice(&digest(hash, &input));
        counter += 1;
    }
    out.truncate(size);
    out
}

/// RSASSA-PSS-VERIFY (8.1.2) with EMSA-PSS-VERIFY (9.1.2), MGF1 of the same hash, a salt as long as the hash.
pub fn verify_pss(n: &[u8], e: &[u8], hash: Hash, message: &[u8], sig: &[u8]) -> bool {
    let (full, bits) = match open(n, e, sig) {
        Some(v) => v,
        None => return false,
    };
    let em_bits = bits - 1;
    let em_len = (em_bits + 7) / 8;
    // I2OSP(m, emLen): when emLen is one byte shorter than the modulus, that byte must be zero.
    let em: &[u8] = if em_len < full.len() {
        if full[0] != 0 {
            return false;
        }
        &full[1..]
    } else {
        &full
    };
    let h_len = length(hash);
    let s_len = h_len;
    if em_len < h_len + s_len + 2 || em[em_len - 1] != 0xbc {
        return false;
    }
    let db_len = em_len - h_len - 1;
    let masked = &em[..db_len];
    let h = &em[db_len..em_len - 1];
    let unused = 8 * em_len - em_bits;
    let top = ((0xff00u32 >> unused) & 0xff) as u8;
    if masked[0] & top != 0 {
        return false;
    }
    let mask = mgf1(hash, h, db_len);
    let mut db = vec![0u8; db_len];
    let mut i = 0;
    while i < db_len {
        db[i] = masked[i] ^ mask[i];
        i += 1;
    }
    db[0] &= !top;
    let zeros = em_len - h_len - s_len - 2;
    i = 0;
    while i < zeros {
        if db[i] != 0 {
            return false;
        }
        i += 1;
    }
    if db[zeros] != 1 {
        return false;
    }
    let mut m2 = vec![0u8; 8];
    m2.extend_from_slice(&digest(hash, message));
    m2.extend_from_slice(&db[db_len - s_len..]);
    digest(hash, &m2) == h.to_vec()
}
