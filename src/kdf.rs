// Copyright 2026 olivetty (https://github.com/olivetty)
// SPDX-License-Identifier: AGPL-3.0-only

//! HMAC (RFC 2104), HKDF (RFC 5869), HKDF-Expand-Label (RFC 8446, 7.1) and the PRF of TLS 1.2 (RFC 5246, 5) over
//! SHA-256 or SHA-384, for the cipher suites that name either.

use crate::sha256::Sha256;
use crate::sha512::Sha512;
use crate::signature::{digest, length, Hash};

/// The block size of the hash, which HMAC pads its key to.
fn block(hash: Hash) -> usize {
    if hash == Hash::Sha256 {
        64
    } else {
        128
    }
}

fn hash_parts(hash: Hash, first: &[u8], second: &[u8]) -> Vec<u8> {
    match hash {
        Hash::Sha256 => {
            let mut h = Sha256::new();
            h.update(first);
            h.update(second);
            h.finish().to_vec()
        }
        Hash::Sha384 => {
            let mut h = Sha512::new384();
            h.update(first);
            h.update(second);
            h.finish()[..48].to_vec()
        }
        Hash::Sha512 => {
            let mut h = Sha512::new();
            h.update(first);
            h.update(second);
            h.finish().to_vec()
        }
    }
}

pub fn hmac(hash: Hash, key: &[u8], message: &[u8]) -> Vec<u8> {
    let size = block(hash);
    let mut k = vec![0u8; size];
    if key.len() > size {
        let d = digest(hash, key);
        let mut i = 0;
        while i < d.len() && i < size {
            k[i] = d[i];
            i += 1;
        }
    } else {
        let mut i = 0;
        while i < key.len() {
            k[i] = key[i];
            i += 1;
        }
    }
    let mut inner_pad = vec![0u8; size];
    let mut outer_pad = vec![0u8; size];
    let mut i = 0;
    while i < size {
        inner_pad[i] = k[i] ^ 0x36;
        outer_pad[i] = k[i] ^ 0x5c;
        i += 1;
    }
    let inner = hash_parts(hash, &inner_pad, message);
    hash_parts(hash, &outer_pad, &inner)
}

pub fn hkdf_extract(hash: Hash, salt: &[u8], input: &[u8]) -> Vec<u8> {
    hmac(hash, salt, input)
}

pub fn hkdf_expand(hash: Hash, prk: &[u8], info: &[u8], size: usize) -> Vec<u8> {
    let mut out = Vec::new();
    let mut previous: Vec<u8> = Vec::new();
    let mut counter: u8 = 1;
    while out.len() < size {
        let mut m = previous.clone();
        m.extend_from_slice(info);
        m.push(counter);
        let next = hmac(hash, prk, &m);
        out.extend_from_slice(&next);
        previous = next;
        counter = counter.wrapping_add(1);
    }
    out.truncate(size);
    out
}

/// HKDF-Expand-Label of RFC 8446, section 7.1.
pub fn expand_label(hash: Hash, secret: &[u8], label: &[u8], context: &[u8], size: usize) -> Vec<u8> {
    let mut info = Vec::new();
    info.push(((size >> 8) & 0xff) as u8);
    info.push((size & 0xff) as u8);
    info.push(((6 + label.len()) & 0xff) as u8);
    info.extend_from_slice(b"tls13 ");
    info.extend_from_slice(label);
    info.push((context.len() & 0xff) as u8);
    info.extend_from_slice(context);
    hkdf_expand(hash, secret, &info, size)
}

/// The PRF of TLS 1.2 (RFC 5246, section 5): P_hash(secret, label + seed), cut to `size`. The suite names the hash;
/// SHA-256 unless it says SHA-384.
pub fn prf(hash: Hash, secret: &[u8], label: &[u8], seed: &[u8], size: usize) -> Vec<u8> {
    let mut label_seed = label.to_vec();
    label_seed.extend_from_slice(seed);
    let mut out = Vec::new();
    // A(1) = HMAC(secret, A(0)), with A(0) the label and seed.
    let mut a = hmac(hash, secret, &label_seed);
    while out.len() < size {
        let mut m = a.clone();
        m.extend_from_slice(&label_seed);
        out.extend_from_slice(&hmac(hash, secret, &m));
        a = hmac(hash, secret, &a);
    }
    out.truncate(size);
    out
}

/// The length of the hash's output.
pub fn size(hash: Hash) -> usize {
    length(hash)
}
