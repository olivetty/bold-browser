// Copyright 2026 olivetty (https://github.com/olivetty)
// SPDX-License-Identifier: AGPL-3.0-only

//! The signatures lector checks: on certificates, on TLS 1.3's CertificateVerify and on TLS 1.2's ServerKeyExchange.

use crate::ecdsa;
use crate::rsa;
use crate::sha256::sha256;
use crate::sha512::{sha384, sha512};

#[derive(Clone, Copy, PartialEq)]
pub enum Hash {
    Sha256,
    Sha384,
    Sha512,
}

pub fn digest(hash: Hash, data: &[u8]) -> Vec<u8> {
    match hash {
        Hash::Sha256 => sha256(data).to_vec(),
        Hash::Sha384 => sha384(data),
        Hash::Sha512 => sha512(data).to_vec(),
    }
}

pub fn length(hash: Hash) -> usize {
    match hash {
        Hash::Sha256 => 32,
        Hash::Sha384 => 48,
        Hash::Sha512 => 64,
    }
}

/// A public key: RSA's modulus and exponent, or an uncompressed point.
#[derive(Clone)]
pub enum Key {
    Rsa(Vec<u8>, Vec<u8>),
    P256(Vec<u8>),
    P384(Vec<u8>),
    /// ML-DSA (FIPS 204): the parameter set (44, 65 or 87) and the encoded public key.
    MlDsa(u8, Vec<u8>),
}

#[derive(Clone, Copy, PartialEq)]
pub enum Scheme {
    Pkcs1(Hash),
    Pss(Hash),
    Ecdsa(Hash),
    /// Pure ML-DSA with an empty context, as X.509 (RFC 9881) and TLS (draft-ietf-tls-mldsa) use it.
    MlDsa(u8),
}

/// The ML-DSA parameters of a set, and the length of its public key.
fn mldsa_params(set: u8) -> Option<(mldsa::Params, usize)> {
    match set {
        44 => Some((mldsa::MLDSA44, 1312)),
        65 => Some((mldsa::MLDSA65, 1952)),
        87 => Some((mldsa::MLDSA87, 2592)),
        _ => None,
    }
}

pub fn verify(key: &Key, scheme: Scheme, message: &[u8], sig: &[u8]) -> bool {
    match key {
        Key::Rsa(n, e) => match scheme {
            Scheme::Pkcs1(h) => rsa::verify_pkcs1(n, e, h, message, sig),
            Scheme::Pss(h) => rsa::verify_pss(n, e, h, message, sig),
            _ => false,
        },
        Key::P256(point) => match scheme {
            Scheme::Ecdsa(h) => match ecdsa::p256() {
                Some(c) => ecdsa::verify(&c, point, &digest(h, message), sig),
                None => false,
            },
            _ => false,
        },
        Key::P384(point) => match scheme {
            Scheme::Ecdsa(h) => match ecdsa::p384() {
                Some(c) => ecdsa::verify(&c, point, &digest(h, message), sig),
                None => false,
            },
            _ => false,
        },
        Key::MlDsa(set, pk) => match scheme {
            Scheme::MlDsa(s) if s == *set => match mldsa_params(*set) {
                Some((params, length)) => pk.len() == length && mldsa::verify(&params, pk, message, b"", sig),
                None => false,
            },
            _ => false,
        },
    }
}

pub fn describe(key: &Key) -> String {
    match key {
        Key::Rsa(n, _) => {
            let mut start = 0;
            while start < n.len() && n[start] == 0 {
                start += 1;
            }
            format!("RSA {}", 8 * (n.len() - start))
        }
        Key::P256(_) => String::from("ECDSA P-256"),
        Key::P384(_) => String::from("ECDSA P-384"),
        Key::MlDsa(set, _) => format!("ML-DSA-{}", set),
    }
}
