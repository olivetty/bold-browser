// Copyright 2026 olivetty (https://github.com/olivetty)
// SPDX-License-Identifier: AGPL-3.0-only

//! Runs each function of lector that handles secrets, with its secret inputs marked undefined for Valgrind's
//! memcheck (VALGRIND_MAKE_MEM_UNDEFINED, valgrind/memcheck.h). memcheck then reports "Conditional jump or move
//! depends on uninitialised value(s)" for a branch on a secret, and "Use of uninitialised value" for an address made
//! from one: the two ways a secret leaks through time on a cache. Outputs are marked defined before they are read.
//! The method is Adam Langley's ctgrind (https://github.com/agl/ctgrind, 2010), which memcheck's client requests
//! now allow without a patch. rustc's LLVM builds this, not Rattle's: the check is on the same source, not the same
//! machine code.

#[path = "../../../src/chacha.rs"]
mod chacha;
#[path = "../../../src/der.rs"]
mod der;
#[path = "../../../src/ecdsa.rs"]
mod ecdsa;
#[path = "../../../src/gcm.rs"]
mod gcm;
#[path = "../../../src/kdf.rs"]
mod kdf;
#[path = "../../../src/modular.rs"]
mod modular;
#[path = "../../../src/p256.rs"]
mod p256;
#[path = "../../../src/rsa.rs"]
mod rsa;
#[path = "../../../src/sha256.rs"]
mod sha256;
#[path = "../../../src/sha512.rs"]
mod sha512;
#[path = "../../../src/signature.rs"]
mod signature;
#[path = "../../../src/x25519.rs"]
mod x25519;

use signature::Hash;
use std::hint::black_box;

/// Valgrind's client request on x86-64 (valgrind.h, VALGRIND_DO_CLIENT_REQUEST_EXPR): a no-op outside Valgrind.
fn client_request(request: usize, address: usize, size: usize) -> usize {
    let args: [usize; 6] = [request, address, size, 0, 0, 0];
    let mut result: usize = 0;
    unsafe {
        std::arch::asm!(
            "rol rdi, 3",
            "rol rdi, 13",
            "rol rdi, 61",
            "rol rdi, 51",
            "xchg rbx, rbx",
            inout("rdx") result,
            in("rax") args.as_ptr(),
            out("rdi") _,
        );
    }
    result
}

/// VG_USERREQ__MAKE_MEM_UNDEFINED and _DEFINED: VG_USERREQ_TOOL_BASE('M', 'C') + 1 and + 2.
const UNDEFINED: usize = 0x4d43_0001;
const DEFINED: usize = 0x4d43_0002;

fn secret(b: &[u8]) {
    client_request(UNDEFINED, b.as_ptr() as usize, b.len());
}

fn public(b: &[u8]) {
    client_request(DEFINED, b.as_ptr() as usize, b.len());
}

fn report(name: &str, out: &[u8]) {
    public(out);
    let mut x: u8 = 0;
    for b in out {
        x ^= *b;
    }
    eprintln!("ct: {} done ({} bytes, xor {:02x})", name, out.len(), x);
}

fn main() {
    if std::env::args().nth(1).as_deref() == Some("control") {
        // A check of the check: a branch and a table index on a secret, which memcheck must report.
        let s = std::hint::black_box([0x42u8; 4]);
        secret(&s);
        let table = std::hint::black_box([3u8; 256]);
        let mut x = table[s[1] as usize];
        if s[0] == 0x42 {
            x = x.wrapping_add(1);
        }
        let out = [x];
        report("control", &out);
        return;
    }
    let key16 = black_box([7u8; 16]);
    let key32 = black_box([9u8; 32]);
    let nonce = black_box([1u8; 12]);
    let message = black_box([0x5au8; 1000]);

    // AES-128-GCM and AES-256-GCM: key and plaintext secret.
    for key in [&key16[..], &key32[..]] {
        let k = key.to_vec();
        secret(&k);
        let mut m = message.to_vec();
        secret(&m);
        let g = gcm::AesGcm::new(&k).unwrap();
        let sealed = g.seal(&nonce, b"aad", &m);
        report(if k.len() == 16 { "AES-128-GCM seal" } else { "AES-256-GCM seal" }, &sealed);
        m[0] ^= 1;
    }

    // ChaCha20-Poly1305: key and plaintext secret.
    let mut k = key32;
    secret(&k);
    let m = message.to_vec();
    secret(&m);
    let sealed = chacha::seal(&k, &nonce, b"aad", &m);
    report("ChaCha20-Poly1305 seal", &sealed);
    k[0] ^= 1;

    // X25519: the scalar secret, the peer's point public.
    let s = black_box([0x42u8; 32]);
    secret(&s);
    report("X25519 public key", &x25519::public_key(&s));
    let peer = black_box([9u8; 32]);
    report("X25519 shared secret", &x25519::x25519(&s, &peer));

    // P-256: the scalar secret.
    let mut ps = black_box([0x11u8; 32]);
    ps[0] = 0x3f;
    let peer_key = p256::public_key(&[0x22u8; 32]);
    secret(&ps);
    report("P-256 public key", &p256::public_key(&ps));
    match p256::shared(&ps, &peer_key) {
        Some(z) => report("P-256 shared secret", &z),
        None => eprintln!("ct: P-256 shared secret refused"),
    }

    // HMAC, HKDF and the TLS 1.2 PRF: the key secret.
    let ikm = black_box([0x33u8; 48]);
    secret(&ikm);
    for hash in [Hash::Sha256, Hash::Sha384] {
        report("HMAC", &kdf::hmac(hash, &ikm, b"message"));
        let prk = kdf::hkdf_extract(hash, b"salt", &ikm);
        report("HKDF", &kdf::hkdf_expand(hash, &prk, b"info", 64));
        report("TLS 1.2 PRF", &kdf::prf(hash, &ikm, b"master secret", b"seed", 48));
    }

    // ML-KEM-768: the seeds secret for key generation; the secret parts of the decapsulation key for decapsulation.
    // Key generation derives the public seed rho from d, so its sampling of the public matrix A is reported too.
    let d = black_box([0x44u8; 32]);
    let z = black_box([0x55u8; 32]);
    secret(&d);
    secret(&z);
    let (ek, dk) = mlkem::keygen(&mlkem::MLKEM768, &d, &z);
    public(&ek);
    report("ML-KEM-768 key generation (dk)", &dk);
    let mut dk2 = dk.clone();
    public(&dk2);
    let mm = [0x66u8; 32];
    let (c, _) = mlkem::encaps(&mlkem::MLKEM768, &ek, &mm).unwrap();
    // dk = dk_PKE || ek || H(ek) || z (FIPS 203, Algorithm 16): ek and its hash are public, the rest secret.
    secret(&dk2[..384 * 3]);
    let zl = dk2.len() - 32;
    secret(&dk2[zl..]);
    match mlkem::decaps(&mlkem::MLKEM768, &dk2, &c) {
        Some(k) => report("ML-KEM-768 decapsulation", &k),
        None => eprintln!("ct: ML-KEM-768 decapsulation refused"),
    }
    let mut bad = c.clone();
    bad[5] ^= 1;
    match mlkem::decaps(&mlkem::MLKEM768, &dk2, &bad) {
        Some(k) => report("ML-KEM-768 decapsulation of a damaged ciphertext", &k),
        None => eprintln!("ct: ML-KEM-768 decapsulation refused"),
    }
    dk2[0] ^= 0;
}
