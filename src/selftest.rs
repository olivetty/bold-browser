// Copyright 2026 olivetty (https://github.com/olivetty)
// SPDX-License-Identifier: AGPL-3.0-only

//! `lector --selftest`: the cryptography against the test vectors published with each standard.

use crate::aes::{Aes128, AesGcm};
use crate::chacha;
use crate::gzip;
use crate::p256;
use crate::sha256::{hkdf_expand, hkdf_extract, hmac, prf, sha256};
use crate::x25519::{public_key, x25519};

fn hex(s: &str) -> Vec<u8> {
    let b = s.as_bytes();
    let mut out = Vec::new();
    let mut i = 0;
    while i + 1 < b.len() {
        let hi = digit(b[i]);
        let lo = digit(b[i + 1]);
        out.push(hi * 16 + lo);
        i += 2;
    }
    out
}

fn digit(c: u8) -> u8 {
    if c >= b'0' && c <= b'9' {
        c - b'0'
    } else if c >= b'a' && c <= b'f' {
        c - b'a' + 10
    } else {
        0
    }
}

fn arr32(v: &[u8]) -> [u8; 32] {
    let mut a = [0u8; 32];
    let mut i = 0;
    while i < 32 && i < v.len() {
        a[i] = v[i];
        i += 1;
    }
    a
}

fn arr16(v: &[u8]) -> [u8; 16] {
    let mut a = [0u8; 16];
    let mut i = 0;
    while i < 16 && i < v.len() {
        a[i] = v[i];
        i += 1;
    }
    a
}

fn arr12(v: &[u8]) -> [u8; 12] {
    let mut a = [0u8; 12];
    let mut i = 0;
    while i < 12 && i < v.len() {
        a[i] = v[i];
        i += 1;
    }
    a
}

fn same(a: &[u8], b: &[u8]) -> bool {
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

fn check(name: &str, ok: bool, passed: &mut usize, failed: &mut usize) {
    if ok {
        *passed += 1;
        println!("  ok    {}", name);
    } else {
        *failed += 1;
        println!("  FAIL  {}", name);
    }
}

pub fn run() -> bool {
    let mut p = 0;
    let mut f = 0;
    println!("lector --selftest");

    check("SHA-256 \"abc\" (FIPS 180-4)", same(&sha256(b"abc"), &hex("ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad")), &mut p, &mut f);
    check("SHA-256 empty", same(&sha256(b""), &hex("e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855")), &mut p, &mut f);
    check(
        "SHA-256 two blocks (FIPS 180-4)",
        same(
            &sha256(b"abcdbcdecdefdefgefghfghighijhijkijkljklmklmnlmnomnopnopq"),
            &hex("248d6a61d20638b8e5c026930c3e6039a33ce45964ff2167f6ecedd419db06c1"),
        ),
        &mut p,
        &mut f,
    );
    let million = vec![b'a'; 1_000_000];
    check("SHA-256 a million 'a'", same(&sha256(&million), &hex("cdc76e5c9914fb9281a1c7e284d73e67f1809a48a497200e046d39ccc7112cd0")), &mut p, &mut f);
    check(
        "HMAC-SHA-256 (RFC 4231, case 2)",
        same(&hmac(b"Jefe", b"what do ya want for nothing?"), &hex("5bdcc146bf60754e6a042426089575c75a003f089d2739839dec58b964ec3843")),
        &mut p,
        &mut f,
    );
    let ikm = vec![0x0bu8; 22];
    let prk = hkdf_extract(&hex("000102030405060708090a0b0c"), &ikm);
    check("HKDF-Extract (RFC 5869, case 1)", same(&prk, &hex("077709362c2e32df0ddc3f0dc47bba6390b6c73bb50f9c3122ec844ad7c2b3e5")), &mut p, &mut f);
    check(
        "HKDF-Expand (RFC 5869, case 1)",
        same(
            &hkdf_expand(&prk, &hex("f0f1f2f3f4f5f6f7f8f9"), 42),
            &hex("3cb25f25faacd57a90434f64d0362f2a2d2d0a90cf1a5a4c5db02d56ecc4c5bf34007208d5b887185865"),
        ),
        &mut p,
        &mut f,
    );

    let scalar = arr32(&hex("a546e36bf0527c9d3b16154b82465edd62144c0ac1fc5a18506a2244ba449ac4"));
    let point = arr32(&hex("e6db6867583030db3594c1a424b15f7c726624ec26b3353b10a903a6d0ab1c4c"));
    check(
        "X25519 (RFC 7748, 5.2)",
        same(&x25519(&scalar, &point), &hex("c3da55379de9c6908e94ea4df28d084f32eccf03491c71f754b4075577a28552")),
        &mut p,
        &mut f,
    );
    let alice = arr32(&hex("77076d0a7318a57d3c16c17251b26645df4c2f87ebc0992ab177fba51db92c2a"));
    let bob_public = arr32(&hex("de9edb7d7b7dc1b4d35b61c2ece435373f8343c85b78674dadfc7e146f882b4f"));
    check(
        "X25519 public key (RFC 7748, 6.1)",
        same(&public_key(&alice), &hex("8520f0098930a754748b7ddcb43ef75a0dbf3a0d26381af4eba4a98eaa9b4e6a")),
        &mut p,
        &mut f,
    );
    check(
        "X25519 shared secret (RFC 7748, 6.1)",
        same(&x25519(&alice, &bob_public), &hex("4a5d9d5ba4ce2de1728e3bf480350f25e07e21c947d19e3376f09b3c1e161742")),
        &mut p,
        &mut f,
    );

    let key = arr32(&hex("000102030405060708090a0b0c0d0e0f101112131415161718191a1b1c1d1e1f"));
    let nonce = arr12(&hex("000000090000004a00000000"));
    check(
        "ChaCha20 block (RFC 8439, 2.3.2)",
        same(
            &chacha::block(&key, 1, &nonce),
            &hex("10f1e7e4d13b5915500fdd1fa32071c4c7d1f4c733c068030422aa9ac3d46c4ed2826446079faa0914c2d705d98b02a2b5129cd1de164eb9cbd083e8a2503c4e"),
        ),
        &mut p,
        &mut f,
    );
    let poly_key = arr32(&hex("85d6be7857556d337f4452fe42d506a80103808afb0db2fd4abff6af4149f51b"));
    check(
        "Poly1305 (RFC 8439, 2.5.2)",
        same(&chacha::poly1305(&poly_key, b"Cryptographic Forum Research Group"), &hex("a8061dc1305136c6c22b8baf0c0127a9")),
        &mut p,
        &mut f,
    );
    let aead_key = arr32(&hex("808182838485868788898a8b8c8d8e8f909192939495969798999a9b9c9d9e9f"));
    let aead_nonce = arr12(&hex("070000004041424344454647"));
    let aad = hex("50515253c0c1c2c3c4c5c6c7");
    let plain: &[u8] = b"Ladies and Gentlemen of the class of '99: If I could offer you only one tip for the future, sunscreen would be it.";
    let sealed = chacha::seal(&aead_key, &aead_nonce, &aad, plain);
    let expected = hex(
        "d31a8d34648e60db7b86afbc53ef7ec2a4aded51296e08fea9e2b5a736ee62d63dbea45e8ca9671282fafb69da92728b1a71de0a9e060b2905d6a5b67ecd3b3692ddbd7f2d778b8c9803aee328091b58fab324e4fad675945585808b4831d7bc3ff4def08e4b7a9de576d26586cec64b61161ae10b594f09e26a7e902ecbd0600691",
    );
    check("ChaCha20-Poly1305 seal (RFC 8439, 2.8.2)", same(&sealed, &expected), &mut p, &mut f);
    let opened = chacha::open(&aead_key, &aead_nonce, &aad, &sealed);
    check("ChaCha20-Poly1305 open", opened.is_some() && same(&opened.unwrap_or_default(), plain), &mut p, &mut f);
    let mut tampered = sealed.clone();
    tampered[0] ^= 1;
    check("ChaCha20-Poly1305 refuses a changed byte", chacha::open(&aead_key, &aead_nonce, &aad, &tampered).is_none(), &mut p, &mut f);

    let aes = Aes128::new(&arr16(&hex("000102030405060708090a0b0c0d0e0f")));
    check(
        "AES-128 (FIPS 197, C.1)",
        same(&aes.encrypt(&arr16(&hex("00112233445566778899aabbccddeeff"))), &hex("69c4e0d86a7b0430d8cdb78070b4c55a")),
        &mut p,
        &mut f,
    );
    let gcm = AesGcm::new(&[0u8; 16]);
    check(
        "AES-128-GCM (GCM spec, case 2)",
        same(&gcm.seal(&[0u8; 12], b"", &[0u8; 16]), &hex("0388dace60b6a392f328c2b971b2fe78ab6e47d42cec13bdf53a67b21257bddf")),
        &mut p,
        &mut f,
    );
    let gcm = AesGcm::new(&arr16(&hex("feffe9928665731c6d6a8f9467308308")));
    let gcm_plain = hex("d9313225f88406e5a55909c5aff5269a86a7a9531534f7da2e4c303d8a318a721c3c0c95956809532fcf0e2449a6b525b16aedf5aa0de657ba637b39");
    let gcm_aad = hex("feedfacedeadbeeffeedfacedeadbeefabaddad2");
    let gcm_nonce = arr12(&hex("cafebabefacedbaddecaf888"));
    let gcm_sealed = gcm.seal(&gcm_nonce, &gcm_aad, &gcm_plain);
    check(
        "AES-128-GCM with AAD (GCM spec, case 4)",
        same(
            &gcm_sealed,
            &hex("42831ec2217774244b7221b784d0d49ce3aa212f2c02a4e035c17e2329aca12e21d514b25466931c7d8f6a5aac84aa051ba30b396a0aac973d58e0915bc94fbc3221a5db94fae95ae7121a47"),
        ),
        &mut p,
        &mut f,
    );
    let gcm_opened = gcm.open(&gcm_nonce, &gcm_aad, &gcm_sealed);
    check("AES-128-GCM open", gcm_opened.is_some() && same(&gcm_opened.unwrap_or_default(), &gcm_plain), &mut p, &mut f);


    // The TLS 1.2 PRF with SHA-256: the vector passed around the IETF TLS list, checked here against Python's hmac.
    check(
        "TLS 1.2 PRF, SHA-256",
        same(
            &prf(&hex("9bbe436ba940f017b17652849a71db35"), b"test label", &hex("a0ba9f936cda311827a6f796ffd5198c"), 100),
            &hex(concat!(
                "e3f229ba727be17b8d122620557cd453c2aab21d07c3d495329b52d4e61edb5a6b301791e90d35c9c9a46b4e14baf9af0fa0",
                "22f7077def17abfd3797c0564bab4fbc91666e9def9b97fce34f796789baa48082d122ee42c5a72e5a5110fff70187347b66"
            )),
        ),
        &mut p,
        &mut f,
    );

    // P-256 ECDH, RFC 5903 section 8.1 (checked against a reference in Python as well).
    let i_secret = arr32(&hex("c88f01f510d9ac3f70a292daa2316de544e9aab8afe84049c62a9c57862d1433"));
    let r_secret = arr32(&hex("c6ef9c5d78ae012a011164acb397ce2088685d8f06bf9be0b283ab46476bee53"));
    let gi = hex(concat!(
        "04dad0b65394221cf9b051e1feca5787d098dfe637fc90b9ef945d0c3772581180",
        "5271a0461cdb8252d61f1c456fa3e59ab1f45b33accf5f58389e0577b8990bb3"
    ));
    let gr = hex(concat!(
        "04d12dfb5289c8d4f81208b70270398c342296970a0bccb74c736fc7554494bf63",
        "56fbf3ca366cc23e8157854c13c58d6aac23f046ada30f8353e74f33039872ab"
    ));
    let gir = hex("d6840f6b42f6edafd13116e0e12565202fef8e9ece7dce03812464d04b9442de");
    check("P-256 public key i (RFC 5903, 8.1)", same(&p256::public_key(&i_secret), &gi), &mut p, &mut f);
    check("P-256 public key r", same(&p256::public_key(&r_secret), &gr), &mut p, &mut f);
    check("P-256 shared secret, i with gr", same(&p256::shared(&i_secret, &gr).unwrap_or_default(), &gir), &mut p, &mut f);
    check("P-256 shared secret, r with gi", same(&p256::shared(&r_secret, &gi).unwrap_or_default(), &gir), &mut p, &mut f);
    let mut off_curve = gr.clone();
    off_curve[64] ^= 1;
    check("P-256 refuses a point off the curve", p256::shared(&i_secret, &off_curve).is_none(), &mut p, &mut f);
    check("P-256 refuses a secret of 0 or n", !p256::valid_secret(&[0u8; 32])
        && !p256::valid_secret(&arr32(&hex("ffffffff00000000ffffffffffffffffbce6faada7179e84f3b9cac2fc632551"))), &mut p, &mut f);


    // gzip and DEFLATE: vectors made by Python's zlib (the reference implementation), one per kind of block.
    check("gzip, a stored block", same(&gzip::gunzip(&hex("1f8b0800000000000403010d00f2ff68656c6c6f2c206c6563746f725d7c3f900d000000")).unwrap_or_default(), b"hello, lector"), &mut p, &mut f);
    check("gzip, a fixed Huffman block", same(&gzip::gunzip(&hex("1f8b0800000000000203cb48cdc9c9d751c840a17252934bf28b00cd78b8a61b000000")).unwrap_or_default(), b"hello, hello, hello, lector"), &mut p, &mut f);
    let unpacked = gzip::gunzip(&hex(concat!("1f8b0800000000000203edcb4b0180201045d12a2f81052ce18202a8082830ca574def8470c9fa9e2b8cc255ec72608ed40236ba", "b1177f2650551199b393ef8395f408d171c71dff8d27c9ce3f9819359b0d365b15a75705387b158afcea347c56a17f56ac030000"))).unwrap_or_default();
    check("gzip, a dynamic Huffman block", unpacked.len() == 940 && same(&sha256(&unpacked)[..8], &hex("eaf313f7f6d4228f")), &mut p, &mut f);
    check("deflate as zlib (RFC 1950)", same(&gzip::undeflate(&hex("789ccb48cdc9c9d751c8494d2ec92fd25148494dcb492c4905005bcb080b")).unwrap_or_default(), b"hello, lector, deflate"), &mut p, &mut f);
    check("deflate, bare", same(&gzip::undeflate(&hex("2b4a2c5748494dcb492c495548ca4fa90400")).unwrap_or_default(), b"raw deflate body"), &mut p, &mut f);
    let mut broken = hex("1f8b0800000000000203cb48cdc9c9d751c840a17252934bf28b00cd78b8a61b000000");
    let n = broken.len();
    broken[n - 8] ^= 1;
    check("gzip refuses a wrong checksum", gzip::gunzip(&broken).is_err(), &mut p, &mut f);

    println!("{} passed, {} failed", p, f);
    f == 0
}
