// Copyright 2026 olivetty (https://github.com/olivetty)
// SPDX-License-Identifier: AGPL-3.0-only

//! `lector --selftest`: the cryptography against the test vectors published with each standard.

use crate::brotli;
use crate::h2;
use crate::zstd;
use crate::http;
use crate::modular::{below, from_be, to_be, Modulus};
use crate::tls;
use crate::tokenizer;
use crate::tree;
use crate::x509;
use crate::signature::{self, Hash, Key, Scheme};
use crate::sha512::{sha384, sha512};
use crate::gcm::AesGcm;
use crate::kdf;
use crate::chacha;
use crate::gzip;
use crate::p256;
use crate::rsa;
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

    check("window icon: the table holds each size once (16, 24, 32, 48, 64, 128), from tools/icon.py", crate::icon::table_is_whole(), &mut p, &mut f);
    check("SHA-256 \"abc\" (FIPS 180-4)", same(&sha256(b"abc"), &hex("ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad")), &mut p, &mut f);
    check("SHA-384 \"abc\" (FIPS 180-4)", same(&sha384(b"abc"), &hex("cb00753f45a35e8bb5a03d699ac65007272c32ab0eded1631a8b605a43ff5bed8086072ba1e7cc2358baeca134c825a7")), &mut p, &mut f);
    check("SHA-512 \"abc\" (FIPS 180-4)", same(&sha512(b"abc"), &hex("ddaf35a193617abacc417349ae20413112e6fa4e89a97ea20a9eeee64b55d39a2192992a274fc1a836ba3c23a3feebbd454d4423643ce80e2a9ac94fa54ca49f")), &mut p, &mut f);
    let a112 = vec![b'a'; 112];
    let a239 = vec![b'a'; 239];
    check("SHA-512, 112 bytes (padding takes a second block)", same(&sha512(&a112), &hex("c01d080efd492776a1c43bd23dd99d0a2e626d481e16782e75d54c2503b5dc32bd05f0f1ba33e568b88fd2d970929b719ecbb152f58f130a407c8830604b70ca")), &mut p, &mut f);
    check("SHA-384, 239 bytes", same(&sha384(&a239), &hex("e247c35f4bc1aa38026f8880c8c97305545d00d3f859e00c57d1c1f0a176b3c6b749c4eb081f08bd0fba500969cd056a")), &mut p, &mut f);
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

    let aes128 = aes::Aes::new(&hex("000102030405060708090a0b0c0d0e0f"));
    check(
        "AES-128 (FIPS 197, C.1)",
        same(&aes128.encrypt(&arr16(&hex("00112233445566778899aabbccddeeff"))), &hex("69c4e0d86a7b0430d8cdb78070b4c55a")),
        &mut p,
        &mut f,
    );
    let aes256 = aes::Aes::new(&hex("000102030405060708090a0b0c0d0e0f101112131415161718191a1b1c1d1e1f"));
    check(
        "AES-256 (FIPS 197, C.3)",
        same(&aes256.encrypt(&arr16(&hex("00112233445566778899aabbccddeeff"))), &hex("8ea2b7ca516745bfeafc49904b496089")),
        &mut p,
        &mut f,
    );
    check(
        "HMAC-SHA-384 (RFC 4231, case 2)",
        same(
            &kdf::hmac(Hash::Sha384, b"Jefe", b"what do ya want for nothing?"),
            &hex("af45d2e376484031617f78d2b58a6b1b9c7ef464f5a01b47e42ec3736322445e8e2240ca5e69e2c78b3239ecfab21649"),
        ),
        &mut p,
        &mut f,
    );
    // RSA key exchange of TLS 1.2: RSAES-PKCS1-v1_5 encryption of a premaster secret with fixed padding, against
    // the same computed by Python's pow(em, 65537, n) for a key made by `openssl genrsa 2048` (2026-12-19).
    {
        let n = hex("a1416b2eb12379904ac31a0da2eb31205718edee835b25bc0cdde4d4886599e884ca55bb38ae25f799aa06fc32b73a68778fd653b66d542f2be9b343321b70897c8e6ff1783fdf65d4a656a6d2bcf3a0e18dce6d3e6ed71a6edb2361fb4311a9399d2d81622af5f52ec27cbd6bc32252170f499e4674c8c438532f9dbd6826429813d5a97d44b2427f51389048945745f7cc986effb5edbd930e61e87b29a044dfd62365f62a058decc44423b51483835b09a25d655ff7d845188f86510cca1bbd51db1a08a934e42c55c99bf977f4c07ace2440a3372195f485fce5989c0f00f3885e4b5e005153caa4b25bde5bc57d7f4e08de627af7893a01482f9d527227");
        let expected = hex("921017e71ee286c1a2f7ffbe4f66d730c207b94b38521b1c01ea22c8b69cf75566353a0dc882bcf5bd3aff9bbfd9d382968b5d7fe27921367a0f054490274fa0b20eb79deda81967af87b730785fbb5acef6a717c72dfe892293a7e87f2119be05a65226a11f559790acd25ab60593ba625cc529c1c1bb6c20795a48a3150a484fba462773f08be7430203251aafd200b7a4a07e9d68bce434987b3f86f9e8711d1c33243eed4e96313769e39200b0b76fafdc17ab41fcc807c5e171378e8c9b856ddbbe37eda01496c0504cffed4650e5faa7bbc97e70cb2d46bab7026418e741e6d532ca310c9f7e33cc60dab2cc98ef1484beae17db76f5f3752680f18ec0");
        let mut message = vec![3u8, 3];
        let mut i = 1;
        while i < 47 {
            message.push(i as u8);
            i += 1;
        }
        let mut pad = Vec::new();
        i = 0;
        while i < 256 - 3 - 48 {
            pad.push(((i * 7) % 255 + 1) as u8);
            i += 1;
        }
        let sealed = rsa::encrypt_pkcs1(&n, &[1, 0, 1], &message, &pad);
        check("RSA PKCS#1 v1.5 encryption, 2048 (premaster secret)", sealed == Some(expected), &mut p, &mut f);
        pad[0] = 0;
        check("RSA PKCS#1 v1.5 encryption: a zero padding byte refused", rsa::encrypt_pkcs1(&n, &[1, 0, 1], &message, &pad).is_none(), &mut p, &mut f);
    }
    // ML-KEM-768 key generation, NIST ACVP-Server case 26 (from pqc-rattle's vectors/mlkem.txt), compared by the
    // SHA-256 of the keys; then an encapsulation and decapsulation that must agree, and a damaged ciphertext that must
    // give another key (implicit rejection, FIPS 203 7.3).
    let (ek, dk) = mlkem::keygen(
        &mlkem::MLKEM768,
        &arr32(&hex("662f991d44c84d2580dd89393968ec2ddd33b905195c3596ec5293cd714f78cb")),
        &arr32(&hex("c843f5583d31b7593c28859da3a127764d124352b6a7cc5b87d74ffc22894e05")),
    );
    check(
        "ML-KEM-768 key generation (ACVP case 26)",
        same(&sha256(&ek), &hex("1d36fae0368a910719b0a7f18524d0c4d4bad9f531a6b83d1b61ad2c37e1b165"))
            && same(&sha256(&dk), &hex("c9080ab64d442e821563837d4212f611ee0f7cdeca271e7f9623a4c7dd2c5a6a")),
        &mut p,
        &mut f,
    );
    let (agreed, rejected) = match mlkem::encaps(&mlkem::MLKEM768, &ek, &[7u8; 32]) {
        Some((c, k)) => {
            let mut bad = c.clone();
            bad[100] ^= 1;
            let back = mlkem::decaps(&mlkem::MLKEM768, &dk, &c);
            let other = mlkem::decaps(&mlkem::MLKEM768, &dk, &bad);
            (back == Some(k), other.is_some() && other != Some(k))
        }
        None => (false, false),
    };
    check("ML-KEM-768 decapsulation finds the encapsulated key", agreed, &mut p, &mut f);
    check("ML-KEM-768 gives another key for a damaged ciphertext", rejected, &mut p, &mut f);
    let zero_key = [0u8; 16];
    let sealed_zero = match AesGcm::new(&zero_key) {
        Some(g) => g.seal(&[0u8; 12], b"", &[0u8; 16]),
        None => Vec::new(),
    };
    check(
        "AES-128-GCM (GCM spec, case 2)",
        same(&sealed_zero, &hex("0388dace60b6a392f328c2b971b2fe78ab6e47d42cec13bdf53a67b21257bddf")),
        &mut p,
        &mut f,
    );
    let gcm = match AesGcm::new(&hex("feffe9928665731c6d6a8f9467308308")) {
        Some(g) => g,
        None => return false,
    };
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
    {
        let key = Key::Rsa(hex("00a2b451a07d0aa5f96e455671513550514a8a5b462ebef717094fa1fee82224e637f9746d3f7cafd31878d80325b6ef5a1700f65903b469429e89d6eac8845097b5ab393189db92512ed8a7711a1253facd20f79c15e8247f3d3e42e46e48c98e254a2fe9765313a03eff8f17e1a029397a1fa26a8dce26f490ed81299615d9814c22da610428e09c7d9658594266f5c021d0fceca08d945a12be82de4d1ece6b4c03145b5d3495d4ed5411eb878daf05fd7afc3e09ada0f1126422f590975a1969816f48698bcbba1b4d9cae79d460d8f9f85e7975005d9bc22c4e5ac0f7c1a45d12569a62807d3b9a02e5a530e773066f453d1f5b4c2e9cf7820283f742b9d5"), hex("010001"));
        let message = Vec::new();
        let mut sig = hex("840f5dac53106dd1f9c57219224cf51289290c42f20466875ba8e830ac5690e541536fcc8ab03b731f82bf66d83f194e7e180b3963ec7a2f3f7904a7ce49aed47da4d4b79421eaf937d301b3e696169297b797c32c076a12be4de0b58e003c5123051a84a10c62f8dac2f42a8640008eb3c7cccd6760ff5b51b689763922582845f048fb8150e5a7a6ca2eccc7bdc85349ad5b26c52137a79fa3fe5c29ab5cd7615013219c1941b6708e9c3c23feff5febaf0c8ebca5750b54e3e6e99a3e876b396f27860b7f3ec4e9191703c6332d944f6f69751167680c79c4f6b57f1cc8755d24b6ec158ccdbacdb23107a33cb6b332516c13274d1f9dccc21dced869e486");
        check("RSA PKCS#1 v1.5 2048, SHA-256, valid (Wycheproof rsa_signature_2048_sha256 #1)", signature::verify(&key, Scheme::Pkcs1(Hash::Sha256), &message, &sig), &mut p, &mut f);
        let last = sig.len() - 1;
        sig[last] ^= 1;
        check("RSA PKCS#1 v1.5 2048, SHA-256, one bit changed: refused", !signature::verify(&key, Scheme::Pkcs1(Hash::Sha256), &message, &sig), &mut p, &mut f);
    }
    {
        let key = Key::Rsa(hex("00a2b451a07d0aa5f96e455671513550514a8a5b462ebef717094fa1fee82224e637f9746d3f7cafd31878d80325b6ef5a1700f65903b469429e89d6eac8845097b5ab393189db92512ed8a7711a1253facd20f79c15e8247f3d3e42e46e48c98e254a2fe9765313a03eff8f17e1a029397a1fa26a8dce26f490ed81299615d9814c22da610428e09c7d9658594266f5c021d0fceca08d945a12be82de4d1ece6b4c03145b5d3495d4ed5411eb878daf05fd7afc3e09ada0f1126422f590975a1969816f48698bcbba1b4d9cae79d460d8f9f85e7975005d9bc22c4e5ac0f7c1a45d12569a62807d3b9a02e5a530e773066f453d1f5b4c2e9cf7820283f742b9d5"), hex("010001"));
        let message = Vec::new();
        let mut sig = hex("4f01e0c12b08625ecac89a69231906edf826380f37c959a96690d046316d68ffce9d5c471694fcebfc6b45534864689256e4fc81c78e583f675d0c94b449647451e81beff01a11a516d5e5ce3f1a910437cb8a3a5096b19fb15f4524a35b23d89cdba12cf5b71aac1047b28c562df7c5542c34ce23a182cf7e0e231934b17294799d44877a1d68ef1b8f073619b7618e6b7c22db20030d98cf591ffc3d4da5f58613ecd5ecfc3b40a1d02f40891ca43695cd4c088b05a8054c89c595a47e274816f35384226f74459ee63e25a1bfc03c360490552ec38343f8ace502f065303b00bc0ec320711b211fde92e57feb9013c3609342495ec0d7cabdec21e54acc38");
        check("RSA-PSS 2048, SHA-256, valid (Wycheproof rsa_pss_2048_sha256_mgf1_32 #1)", signature::verify(&key, Scheme::Pss(Hash::Sha256), &message, &sig), &mut p, &mut f);
        let last = sig.len() - 1;
        sig[last] ^= 1;
        check("RSA-PSS 2048, SHA-256, one bit changed: refused", !signature::verify(&key, Scheme::Pss(Hash::Sha256), &message, &sig), &mut p, &mut f);
    }
    {
        let key = Key::P256(hex("0404aaec73635726f213fb8a9e64da3b8632e41495a944d0045b522eba7240fad587d9315798aaa3a5ba01775787ced05eaaf7b4e09fc81d6d1aa546e8365d525d"));
        let message = Vec::new();
        let mut sig = hex("3045022100b292a619339f6e567a305c951c0dcbcc42d16e47f219f9e98e76e09d8770b34a02200177e60492c5a8242f76f07bfe3661bde59ec2a17ce5bd2dab2abebdf89a62e2");
        check("ECDSA P-256, SHA-256, valid (Wycheproof ecdsa_secp256r1_sha256 #1)", signature::verify(&key, Scheme::Ecdsa(Hash::Sha256), &message, &sig), &mut p, &mut f);
        let last = sig.len() - 1;
        sig[last] ^= 1;
        check("ECDSA P-256, SHA-256, one bit changed: refused", !signature::verify(&key, Scheme::Ecdsa(Hash::Sha256), &message, &sig), &mut p, &mut f);
    }
    {
        let key = Key::P384(hex("0429bdb76d5fa741bfd70233cb3a66cc7d44beb3b0663d92a8136650478bcefb61ef182e155a54345a5e8e5e88f064e5bc9a525ab7f764dad3dae1468c2b419f3b62b9ba917d5e8c4fb1ec47404a3fc76474b2713081be9db4c00e043ada9fc4a3"));
        let message = Vec::new();
        let mut sig = hex("3064023032401249714e9091f05a5e109d5c1216fdc05e98614261aa0dbd9e9cd4415dee29238afbd3b103c1e40ee5c9144aee0f02304326756fb2c4fd726360dd6479b5849478c7a9d054a833a58c1631c33b63c3441336ddf2c7fe0ed129aae6d4ddfeb753");
        check("ECDSA P-384, SHA-384, valid (Wycheproof ecdsa_secp384r1_sha384 #1)", signature::verify(&key, Scheme::Ecdsa(Hash::Sha384), &message, &sig), &mut p, &mut f);
        let last = sig.len() - 1;
        sig[last] ^= 1;
        check("ECDSA P-384, SHA-384, one bit changed: refused", !signature::verify(&key, Scheme::Ecdsa(Hash::Sha384), &message, &sig), &mut p, &mut f);
    }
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

    check("HTML: every numeric character reference gives the UTF-8 of its code point (13.2.5.84)", references(), &mut p, &mut f);
    keyboard(&mut p, &mut f);
    address_bar(&mut p, &mut f);
    println!("{} passed, {} failed", p, f);
    f == 0
}

/// The X protocol's rules for a keysym (chapter 5), on a made-up map: Shift, Caps Lock, a key with one keysym, the
/// keypad with Num Lock, and a second group behind Mode_switch.
fn keyboard(p: &mut usize, f: &mut usize) {
    use crate::keys;
    let per = 4;
    let mut syms = vec![0u32; (108 - 8 + 1) * per];
    let mut set = |code: usize, list: &[u32]| {
        let mut k = 0;
        while k < list.len() {
            syms[(code - 8) * per + k] = list[k];
            k += 1;
        }
    };
    set(38, &[0x61, 0x41]);
    set(10, &[0x31, 0x21]);
    set(24, &[0x71]);
    set(90, &[0xff9e, 0xffb0]);
    set(39, &[0x73, 0x53, 0x1ba, 0x1aa]);
    set(66, &[0xffe5]);
    set(77, &[0xff7f]);
    set(108, &[0xff7e]);
    // Shift, Lock, Control, Mod1 to Mod5, one key each: Lock has Caps_Lock, Mod2 Num_Lock, Mod5 Mode_switch.
    let mods = [50u8, 66, 37, 64, 77, 0, 0, 108];
    let m = keys::Keymap::new(8, per, syms, 1, &mods);
    let (shift, lock, num, group) = (keys::SHIFT, keys::LOCK, 0x10u16, 0x80u16);
    check("keys: a, Shift gives A, Caps Lock gives A", m.keysym(38, 0) == 0x61 && m.keysym(38, shift) == 0x41
        && m.keysym(38, lock) == 0x41 && m.keysym(38, shift | lock) == 0x41, p, f);
    check("keys: 1, Shift gives !, Caps Lock leaves 1", m.keysym(10, 0) == 0x31 && m.keysym(10, shift) == 0x21
        && m.keysym(10, lock) == 0x31, p, f);
    check("keys: a key with only q gives Q with Shift (the second keysym is the first's uppercase)",
        m.keysym(24, 0) == 0x71 && m.keysym(24, shift) == 0x51, p, f);
    check("keys: the keypad gives 0 with Num Lock, Insert without it or with Shift", m.keysym(90, num) == 0xffb0
        && m.keysym(90, 0) == 0xff9e && m.keysym(90, num | shift) == 0xff9e, p, f);
    check("keys: Mode_switch picks the second group (s, then the s with cedilla)", m.keysym(39, 0) == 0x73
        && m.keysym(39, group) == 0x1ba && m.keysym(39, group | shift) == 0x1aa, p, f);
    check("keys: characters of keysyms (Latin-1, Latin-2's a-breve, U+021B, the keypad, the euro; Return none)",
        keys::char_of(0x61) == Some(0x61) && keys::char_of(0x1e3) == Some(0x103) && keys::char_of(0x100021b) == Some(0x21b)
            && keys::char_of(0xffb5) == Some(0x35) && keys::char_of(0x20ac) == Some(0x20ac)
            && keys::char_of(keys::RETURN).is_none(), p, f);
}

/// The address bar's editing: typing over the selected address, characters of several bytes, words, selections,
/// and the fixing-up of a typed address.
fn address_bar(p: &mut usize, f: &mut usize) {
    use crate::field::{address_of, Field};
    let mut a = Field::new(b"https://example.com/");
    a.insert(b"ex");
    check("address bar: typing replaces the address, selected when the bar gets the keyboard", a.text == b"ex" && a.caret == 2, p, f);
    let mut b = Field::new("\u{103}b".as_bytes());
    b.end(false);
    b.backspace(false);
    let one = b.text == "\u{103}".as_bytes();
    b.backspace(false);
    check("address bar: Backspace takes a whole character of two bytes", one && b.text.is_empty(), p, f);
    let mut c = Field::new("https://ro.wikipedia.org/wiki/Bra\u{219}ov".as_bytes());
    c.end(false);
    c.backspace(true);
    check("address bar: Ctrl + Backspace takes the last word", c.text == b"https://ro.wikipedia.org/wiki/", p, f);
    let mut d = Field::new(b"abc");
    d.end(false);
    d.left(true, false);
    d.left(true, false);
    let selected = d.selection() == (1, 3);
    d.insert(b"X");
    check("address bar: Shift + Left selects, and typing replaces the selection", selected && d.text == b"aX", p, f);
    let mut e = Field::new(b"abc");
    e.left(false, false);
    e.insert(b"a\nb\x07c");
    check("address bar: Left puts the caret at the selection's start; a line end becomes a space, a bell goes",
        e.text == b"a bcabc", p, f);
    check("address bar: an address without a scheme gets https://, spaces at its ends go",
        address_of(b"example.com") == Ok(b"https://example.com".to_vec())
            && address_of(b" https://x.ro ") == Ok(b"https://x.ro".to_vec())
            && address_of(b"HTTP://X.RO") == Ok(b"HTTP://X.RO".to_vec()), p, f);
    check("address bar: words with a space, another scheme and nothing are refused",
        address_of(b"two words").is_err() && address_of(b"ftp://x.ro").is_err() && address_of(b"  ").is_err(), p, f);
}

/// Runs signature test vectors, one per line: scheme (pkcs1, pss, p256, p384), hash (sha256, sha384, sha512), key, RSA
/// exponent or "-", message, signature (all hex, "-" for empty), the expected result (valid, invalid, acceptable),
/// and a name. lector's answer must match every valid and invalid one; "acceptable" ones may go either way.
pub fn vectors(path: &str) -> bool {
    let text = match std::fs::read_to_string(path) {
        Ok(t) => t,
        Err(e) => {
            println!("cannot read {}: {}", path, e);
            return false;
        }
    };
    let mut agree = 0;
    let mut disagree = 0;
    let mut acceptable = 0;
    for line in text.lines() {
        let f: Vec<&str> = line.split(' ').collect();
        if f.len() < 8 {
            continue;
        }
        let field = |s: &str| if s == "-" { Vec::new() } else { hex(s) };
        if f[0] == "gcm" || f[0] == "chacha" {
            // AEAD: f[2] key, f[3] nonce, f[4] additional data, f[5] message, f[6] ciphertext and tag.
            let (key, nonce, aad, msg, sealed) = (field(f[2]), field(f[3]), field(f[4]), field(f[5]), field(f[6]));
            let mut n = [0u8; 12];
            let mut k = 0;
            while k < 12 && k < nonce.len() {
                n[k] = nonce[k];
                k += 1;
            }
            let opened = if f[0] == "gcm" {
                match AesGcm::new(&key) {
                    Some(g) => g.open(&n, &aad, &sealed),
                    None => None,
                }
            } else {
                let mut ck = [0u8; 32];
                k = 0;
                while k < 32 && k < key.len() {
                    ck[k] = key[k];
                    k += 1;
                }
                chacha::open(&ck, &n, &aad, &sealed)
            };
            let resealed = match (f[0] == "gcm", AesGcm::new(&key)) {
                (true, Some(g)) => g.seal(&n, &aad, &msg),
                _ => Vec::new(),
            };
            let ok = match &opened {
                Some(m) => same(m, &msg) && (f[0] != "gcm" || same(&resealed, &sealed)),
                None => false,
            };
            if f[7] == "acceptable" {
                acceptable += 1;
            } else if ok == (f[7] == "valid") {
                agree += 1;
            } else {
                disagree += 1;
                if disagree <= 5 {
                    println!("  WRONG {} {} (expected {}, lector said {})", f[0], f[8], f[7], if ok { "valid" } else { "invalid" });
                }
            }
            continue;
        }
        let hash = match f[1] {
            "sha384" => Hash::Sha384,
            "sha512" => Hash::Sha512,
            _ => Hash::Sha256,
        };
        let key = match f[0] {
            "p256" => Key::P256(field(f[2])),
            "p384" => Key::P384(field(f[2])),
            _ => Key::Rsa(field(f[2]), field(f[3])),
        };
        let scheme = match f[0] {
            "pkcs1" => Scheme::Pkcs1(hash),
            "pss" => Scheme::Pss(hash),
            _ => Scheme::Ecdsa(hash),
        };
        let ok = signature::verify(&key, scheme, &field(f[4]), &field(f[5]));
        if f[6] == "acceptable" {
            acceptable += 1;
        } else if ok == (f[6] == "valid") {
            agree += 1;
        } else {
            disagree += 1;
            if disagree <= 5 {
                println!("  WRONG {} {} (expected {}, lector said {})", f[0], f[7], f[6], if ok { "valid" } else { "invalid" });
            }
        }
    }
    println!("{} agree, {} disagree, {} acceptable (either way)", agree, disagree, acceptable);
    disagree == 0 && agree > 0
}

/// `lector --fuzz KIND FILE`: runs one parser on the bytes of FILE, for a fuzzer that watches for panics and hangs.
/// The kinds brotli-out and zstd-out also write what they decode, for tools/decoders.py.
/// "modpow" instead reads lines "m a e" (hex) and prints a^e mod m, to compare with another implementation.
/// Runs the parser of one kind on any bytes, for `lector --fuzz KIND FILE` (fuzz/src/lib.rs does the same for
/// cargo-fuzz). False for a kind that is not a parser.
pub fn exercise(kind: &str, data: &[u8]) -> bool {
    if kind == "gzip" {
        let _ = gzip::gunzip(data);
    } else if kind == "deflate" {
        let _ = gzip::undeflate(data);
    } else if kind == "x509" {
        x509::exercise(data);
    } else if kind == "tls" {
        tls::exercise(data);
    } else if kind == "http" {
        http::exercise(data);
    } else if kind == "h2" {
        h2::exercise(data);
    } else if kind == "brotli" {
        let _ = brotli::decompress(data, 1 << 24);
    } else if kind == "zstd" {
        let _ = zstd::decompress(data, 1 << 24);
    } else {
        return false;
    }
    true
}

pub fn fuzz(kind: &str, path: &str) -> bool {
    let data = match std::fs::read(path) {
        Ok(d) => d,
        Err(e) => {
            println!("cannot read {}: {}", path, e);
            return false;
        }
    };
    if kind == "brotli-out" || kind == "zstd-out" {
        // The decoded bytes on standard output, for tools/decoders.py to compare with the reference decoders.
        let out = if kind == "brotli-out" { brotli::decompress(&data, 1 << 26) } else { zstd::decompress(&data, 1 << 26) };
        return match out {
            Ok(bytes) => std::io::Write::write_all(&mut std::io::stdout(), &bytes).is_ok(),
            Err(e) => {
                eprintln!("{}", e);
                false
            }
        };
    }
    if exercise(kind, &data) {
        // One of the parsers ran.
    } else if kind == "modpow" {
        let text = String::from_utf8_lossy(&data).to_string();
        for line in text.lines() {
            let f: Vec<&str> = line.split(' ').collect();
            if f.len() != 3 {
                continue;
            }
            let answer = match Modulus::new(&hex(f[0])) {
                Some(m) => match from_be(&hex(f[1]), m.limbs()) {
                    Some(a) if below(&a, &m.m) => {
                        let r = m.leave(&m.pow(&m.enter(&a), &hex(f[2])));
                        let bytes = to_be(&r, 4 * m.limbs());
                        let mut s = String::new();
                        let mut i = 0;
                        while i < bytes.len() {
                            s.push_str(&format!("{:02x}", bytes[i]));
                            i += 1;
                        }
                        s
                    }
                    _ => String::from("-"),
                },
                None => String::from("-"),
            };
            println!("{}", answer);
        }
    } else {
        println!("unknown kind {}: gzip, deflate, x509, tls, http, h2, brotli, zstd, brotli-out, zstd-out or modpow", kind);
        return false;
    }
    true
}

/// `lector --limbo FILE`: certificate-path cases of x509-limbo, one per line: id, seconds since 1970, the server's
/// name, the trusted certificates, the intermediates and the server's certificate (hex DER, lists joined by commas,
/// "-" for none). Prints each id with "ok" or lector's reason for refusing; tools/limbo.py compares with the answers.
pub fn limbo(path: &str) -> bool {
    let text = match std::fs::read_to_string(path) {
        Ok(t) => t,
        Err(e) => {
            println!("cannot read {}: {}", path, e);
            return false;
        }
    };
    for line in text.lines() {
        let f: Vec<&str> = line.split(' ').collect();
        if f.len() != 6 {
            continue;
        }
        let list = |s: &str| -> Vec<Vec<u8>> {
            if s == "-" {
                Vec::new()
            } else {
                s.split(',').map(hex).collect()
            }
        };
        let now: i64 = f[1].parse().unwrap_or(0);
        let roots = list(f[3]);
        let mut chain = list(f[5]);
        chain.extend(list(f[4]));
        match x509::check_chain(&chain, f[2], &roots, now) {
            Ok(_) => println!("{} ok", f[0]),
            Err(e) => println!("{} {}", f[0], e),
        }
    }
    true
}

fn to_hex(b: &[u8]) -> String {
    let mut s = String::new();
    for x in b {
        s.push_str(&format!("{:02x}", x));
    }
    s
}

/// Reads html5lib's tokenizer cases as tools/html5lib.py writes them (`id state last-start-tag input`, in hex) and
/// prints the tokens that lector reads from each: `C:` characters, `S:name:self-closing:attributes`, `E:` end tag,
/// `M:` comment, `P:target:data`, `D:name:public:system:quirks` (`~` for a missing one).
pub fn tokens(path: &str) -> bool {
    let text = match std::fs::read_to_string(path) {
        Ok(t) => t,
        Err(e) => {
            println!("cannot read {}: {}", path, e);
            return false;
        }
    };
    for line in text.lines() {
        let f: Vec<&str> = line.split(' ').collect();
        if f.len() != 4 {
            continue;
        }
        let input = tokenizer::newlines(&hex(f[3]));
        let mut t = tokenizer::new();
        t.state = f[1].parse().unwrap_or(0);
        t.last_start = hex(f[2]);
        let mut out = String::from(f[0]);
        // `next` is proved to end; this bound only keeps a wrong build from writing forever.
        for _ in 0..input.len() * 4 + 16 {
            let kind = tokenizer::next(&mut t, &input);
            if !t.text.is_empty() {
                out.push_str(" C:");
                out.push_str(&to_hex(&t.text));
            }
            let has = |bit: u8, b: &[u8]| if t.flags & bit != 0 { to_hex(b) } else { String::from("~") };
            if kind == tokenizer::START_TAG {
                let mut attrs = Vec::new();
                let mut j = 0;
                while j + 2 < t.spans.len() {
                    let (a, b, c) = (t.spans[j], t.spans[j + 1], t.spans[j + 2]);
                    attrs.push(format!("{}={}", to_hex(&t.attrs[a..b]), to_hex(&t.attrs[b..c])));
                    j += 3;
                }
                let closing = if t.flags & tokenizer::SELF_CLOSING != 0 { 1 } else { 0 };
                out.push_str(&format!(" S:{}:{}:{}", to_hex(&t.name), closing, attrs.join(",")));
            } else if kind == tokenizer::END_TAG {
                out.push_str(&format!(" E:{}", to_hex(&t.name)));
            } else if kind == tokenizer::COMMENT_TOKEN {
                out.push_str(&format!(" M:{}", to_hex(&t.data)));
            } else if kind == tokenizer::PI_TOKEN {
                out.push_str(&format!(" P:{}:{}", to_hex(&t.name), to_hex(&t.data)));
            } else if kind == tokenizer::DOCTYPE_TOKEN {
                let quirks = if t.flags & tokenizer::FORCE_QUIRKS != 0 { 1 } else { 0 };
                let (name, public, system) =
                    (has(tokenizer::HAS_NAME, &t.name), has(tokenizer::HAS_PUBLIC, &t.data), has(tokenizer::HAS_SYSTEM, &t.system));
                out.push_str(&format!(" D:{}:{}:{}:{}", name, public, system, quirks));
            } else {
                break;
            }
        }
        println!("{}", out);
    }
    true
}

/// Tokenizes a saved page 50 times and prints its tokens and the speed, for BENCHMARK.md.
pub fn tokenize(path: &str) {
    let bytes = match std::fs::read(path) {
        Ok(b) => b,
        Err(e) => {
            println!("cannot read {}: {}", path, e);
            return;
        }
    };
    let start = std::time::Instant::now();
    let rounds = 50;
    let mut count = 0;
    for _ in 0..rounds {
        let input = tokenizer::newlines(&bytes);
        let mut t = tokenizer::new();
        count = 0;
        while tokenizer::next(&mut t, &input) != tokenizer::EOF_TOKEN {
            count += 1;
        }
    }
    let seconds = start.elapsed().as_secs_f64();
    println!("{} bytes, {} tokens, {:.1} MB/s", bytes.len(), count, (bytes.len() * rounds) as f64 / seconds / 1e6);
}

/// Times tree construction (with the tokenizer under it) on a saved page: 50 rounds, as `tokenize` does.
pub fn parse(path: &str) {
    let bytes = match std::fs::read(path) {
        Ok(b) => b,
        Err(e) => {
            println!("cannot read {}: {}", path, e);
            return;
        }
    };
    let start = std::time::Instant::now();
    let rounds = 50;
    let mut nodes = 0;
    for _ in 0..rounds {
        let input = tokenizer::newlines(&bytes);
        let t = tree::parse(&input);
        nodes = t.n.len() / 16;
    }
    let seconds = start.elapsed().as_secs_f64();
    println!("{} bytes, {} nodes, {:.1} MB/s", bytes.len(), nodes, (bytes.len() * rounds) as f64 / seconds / 1e6);
}

/// Tokenizes `&#xHHHH;` for every code point and compares with the standard's answer: U+FFFD for 0, surrogates and
/// past U+10FFFF, the table for 0x80 to 0x9F, else the code point itself in UTF-8 as Rust's `char` encodes it. The
/// proof of tokenizer.rt shows that no byte overflows, not that the bytes are right; html5lib's tests have no code
/// point between U+0800 and U+0FFF, so this check covers them all.
fn references() -> bool {
    let c1: [u32; 32] = [
        0x20AC, 0x81, 0x201A, 0x0192, 0x201E, 0x2026, 0x2020, 0x2021, 0x02C6, 0x2030, 0x0160, 0x2039, 0x0152, 0x8D,
        0x017D, 0x8F, 0x90, 0x2018, 0x2019, 0x201C, 0x201D, 0x2022, 0x2013, 0x2014, 0x02DC, 0x2122, 0x0161, 0x203A,
        0x0153, 0x9D, 0x017E, 0x0178,
    ];
    let mut t = tokenizer::new();
    for code in 0..0x110001u32 {
        let want = if code == 0 || (code >= 0xD800 && code <= 0xDFFF) || code > 0x10FFFF {
            0xFFFD
        } else if code >= 0x80 && code <= 0x9F {
            c1[(code - 0x80) as usize]
        } else {
            code
        };
        let mut bytes = [0u8; 4];
        let want = char::from_u32(want).map(|c| c.encode_utf8(&mut bytes).as_bytes().to_vec()).unwrap_or_default();
        let input = format!("&#x{:X};", code).into_bytes();
        t.pos = 0;
        t.state = tokenizer::DATA;
        if tokenizer::next(&mut t, &input) != tokenizer::EOF_TOKEN || t.text != want {
            println!("  &#x{:X}; gives {}, not {}", code, to_hex(&t.text), to_hex(&want));
            return false;
        }
    }
    true
}

/// Builds the tree of each case of a file written by tools/wpt_tree.py (lines `id scripting context input`, the
/// context and input in hex, `-` for none) and prints it in the format of the WPT tree tests, after `#case id`.
pub fn trees(path: &str) -> bool {
    let text = match std::fs::read_to_string(path) {
        Ok(t) => t,
        Err(e) => {
            println!("cannot read {}: {}", path, e);
            return false;
        }
    };
    let mut out = String::new();
    for line in text.lines() {
        let f: Vec<&str> = line.split(' ').collect();
        if f.len() != 4 {
            continue;
        }
        let scripting = f[1] == "1";
        let context = if f[2] == "-" { Vec::new() } else { hex(f[2]) };
        let input = if f[3] == "-" { Vec::new() } else { tokenizer::newlines(&hex(f[3])) };
        let (ns, name) = if context.starts_with(b"svg ") {
            (tree::SVG, context[4..].to_vec())
        } else if context.starts_with(b"math ") {
            (tree::MATHML, context[5..].to_vec())
        } else {
            (tree::HTML, context)
        };
        let t = tree::build(&input, scripting, &name, ns);
        out.push_str("#case ");
        out.push_str(f[0]);
        out.push('\n');
        let top = if t.root != 0 { t.root } else { 1 };
        print_children(&t, top, 0, &mut out);
    }
    print!("{}", out);
    true
}

fn bytes_of(t: &tree::Tree, a: u32, b: u32) -> String {
    let (a, b) = (a as usize, b as usize);
    if a <= b && b <= t.b.len() {
        String::from_utf8_lossy(&t.b[a..b]).into_owned()
    } else {
        String::new()
    }
}

fn print_children(t: &tree::Tree, parent: u32, depth: usize, out: &mut String) {
    let mut c = tree::get(t, parent, tree::FIRST);
    let mut fuel = t.n.len();
    while c != 0 && fuel > 0 {
        print_node(t, c, depth, out);
        c = tree::get(t, c, tree::NEXT);
        fuel -= 1;
    }
}

fn print_line(depth: usize, text: &str, out: &mut String) {
    out.push_str("| ");
    for _ in 0..depth {
        out.push_str("  ");
    }
    out.push_str(text);
    out.push('\n');
}

fn print_node(t: &tree::Tree, i: u32, depth: usize, out: &mut String) {
    let kind = tree::get(t, i, tree::KIND);
    let data = bytes_of(t, tree::get(t, i, tree::START), tree::get(t, i, tree::END));
    if kind == tree::TEXT {
        print_line(depth, &format!("\"{}\"", data), out);
    } else if kind == tree::COMMENT_NODE {
        print_line(depth, &format!("<!-- {} -->", data), out);
    } else if kind == tree::PI_NODE {
        let rest = bytes_of(t, tree::get(t, i, tree::START2), tree::get(t, i, tree::END2));
        print_line(depth, &format!("<?{} {}?>", data, rest), out);
    } else if kind == tree::DOCTYPE_NODE {
        let marks = tree::get(t, i, tree::MARKS);
        if marks & (tree::HAS_PUBLIC | tree::HAS_SYSTEM) != 0 {
            let public = bytes_of(t, tree::get(t, i, tree::START2), tree::get(t, i, tree::END2));
            let system = bytes_of(t, tree::get(t, i, tree::START3), tree::get(t, i, tree::END3));
            print_line(depth, &format!("<!DOCTYPE {} \"{}\" \"{}\">", data, public, system), out);
        } else {
            print_line(depth, &format!("<!DOCTYPE {}>", data), out);
        }
    } else if kind == tree::ELEMENT {
        let ns = tree::get(t, i, tree::NS);
        let prefix = if ns == tree::SVG { "svg " } else if ns == tree::MATHML { "math " } else { "" };
        print_line(depth, &format!("<{}{}>", prefix, data), out);
        let mut attrs: Vec<String> = Vec::new();
        let first = tree::get(t, i, tree::START2) as usize;
        let end = tree::get(t, i, tree::END2) as usize;
        for r in first..end {
            let w = r * 5;
            if w + 5 > t.at.len() {
                break;
            }
            let space = match t.at[w] {
                1 => "xlink ",
                2 => "xml ",
                3 => "xmlns ",
                _ => "",
            };
            let name = bytes_of(t, t.at[w + 1], t.at[w + 2]);
            let value = bytes_of(t, t.at[w + 3], t.at[w + 4]);
            attrs.push(format!("{}{}\u{0}{}", space, name, value));
        }
        attrs.sort();
        for a in attrs {
            let mut parts = a.splitn(2, '\u{0}');
            let name = parts.next().unwrap_or("");
            let value = parts.next().unwrap_or("");
            print_line(depth + 1, &format!("{}=\"{}\"", name, value), out);
        }
        if ns == tree::HTML && tree::get(t, i, tree::CONTENT) != 0 {
            print_line(depth + 1, "content", out);
            print_children(t, tree::get(t, i, tree::CONTENT), depth + 2, out);
        } else {
            print_children(t, i, depth + 1, out);
        }
    }
}
