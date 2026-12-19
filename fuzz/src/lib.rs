// Copyright 2026 olivetty (https://github.com/olivetty)
// SPDX-License-Identifier: AGPL-3.0-only

//! lector's parsers as one library for cargo-fuzz (fuzz/fuzz/): the same source files as the proved build, compiled
//! by rustc with libFuzzer's coverage. Only DEFLATE differs: Rattle's verified zlib is written in .rt, which rustc
//! cannot build, so fuzz/shim/inflate stands in for it (miniz_oxide) and gzip.rs's own code around it is fuzzed. src/huf4.rt is
//! plain Rattle too, but rustc reads it once fuzz/build.rs drops its contract lines.

#[path = "../../src/brotli.rs"]
mod brotli;
#[path = "../../src/chacha.rs"]
mod chacha;
#[path = "../../src/der.rs"]
mod der;
#[path = "../../src/ecdsa.rs"]
mod ecdsa;
#[path = "../../src/gcm.rs"]
mod gcm;
#[path = "../../src/gzip.rs"]
mod gzip;
#[path = "../../src/h2.rs"]
mod h2;
#[path = "../../src/hpack.rs"]
mod hpack;
#[path = "../../src/html.rs"]
mod html;
#[path = "../../src/http.rs"]
mod http;
/// src/huf4.rt, which is plain Rattle, without its contract lines (fuzz/build.rs).
mod huf4 {
    include!(concat!(env!("OUT_DIR"), "/huf4.rs"));
}
#[path = "../../src/kdf.rs"]
mod kdf;
#[path = "../../src/modular.rs"]
mod modular;
#[path = "../../src/p256.rs"]
mod p256;
#[path = "../../src/rsa.rs"]
mod rsa;
#[path = "../../src/sha256.rs"]
mod sha256;
#[path = "../../src/sha512.rs"]
mod sha512;
#[path = "../../src/signature.rs"]
mod signature;
#[path = "../../src/tls.rs"]
mod tls;
#[path = "../../src/x25519.rs"]
mod x25519;
#[path = "../../src/x509.rs"]
mod x509;
#[path = "../../src/zstd.rs"]
mod zstd;

/// One parser on any bytes; the kinds of `lector --fuzz` (selftest::exercise), and "html" for the page converter.
pub fn fuzz_one(kind: &str, data: &[u8]) {
    match kind {
        "html" => {
            let _ = html::convert(data, b"https://example.com/dir/page");
        }
        "gzip" => {
            let _ = gzip::gunzip(data);
        }
        "deflate" => {
            let _ = gzip::undeflate(data);
        }
        "x509" => x509::exercise(data),
        "tls" => tls::exercise(data),
        "http" => http::exercise(data),
        "h2" => h2::exercise(data),
        "brotli" => {
            let _ = brotli::decompress(data, 1 << 24);
        }
        "zstd" => {
            let _ = zstd::decompress(data, 1 << 24);
        }
        _ => {}
    }
}
