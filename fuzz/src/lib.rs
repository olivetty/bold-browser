// Copyright 2026 olivetty (https://github.com/olivetty)
// SPDX-License-Identifier: AGPL-3.0-only

//! lector's parsers as one library for cargo-fuzz (fuzz/fuzz/): the same source files as the proved build, compiled
//! by rustc with libFuzzer's coverage. Only DEFLATE differs: Rattle's verified zlib is written in .rt, which rustc
//! cannot build, so fuzz/shim/inflate stands in for it (miniz_oxide) and gzip.rs's own code around it is fuzzed. src/huf4.rt,
//! src/tokenizer.rt and src/tree.rt are plain Rattle, which rustc reads once fuzz/build.rs drops their contract lines.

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
/// src/tokenizer.rt and its tables, plain Rattle too.
mod html_tables {
    include!(concat!(env!("OUT_DIR"), "/html_tables.rs"));
}
mod tokenizer {
    include!(concat!(env!("OUT_DIR"), "/tokenizer.rs"));
}
/// src/tree.rt and its tables, plain Rattle too.
mod tree_tables {
    include!(concat!(env!("OUT_DIR"), "/tree_tables.rs"));
}
mod tree {
    include!(concat!(env!("OUT_DIR"), "/tree.rs"));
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
        "tokenizer" => tokenize(data),
        "tree" => build_tree(data),
        _ => {}
    }
}

/// The tokenizer from an initial state that the first byte picks, with or without foreign content; `next` must reach
/// the end of the input, as the proved build proves that it does.
fn tokenize(data: &[u8]) {
    let (first, rest) = match data.split_first() {
        Some(x) => x,
        None => return,
    };
    let states = [tokenizer::DATA, tokenizer::RCDATA, tokenizer::RAWTEXT, tokenizer::SCRIPT_DATA, tokenizer::PLAINTEXT, tokenizer::CDATA_SECTION];
    let input = tokenizer::newlines(rest);
    let mut t = tokenizer::new();
    t.state = states[(*first % 6) as usize];
    t.foreign = first & 8 != 0;
    t.last_start = b"title".to_vec();
    for _ in 0..input.len() + 2 {
        if tokenizer::next(&mut t, &input) == tokenizer::EOF_TOKEN {
            return;
        }
    }
    panic!("the tokenizer did not reach the end of its input");
}

/// Tree construction of a document or of a fragment, its context and scripting picked by the first byte; then the
/// tree must hold together: each node reached once from the document or a template's contents, its parent, sibling
/// and last-child links agreeing, and every range of bytes or attributes inside its vector.
fn build_tree(data: &[u8]) {
    let (first, rest) = match data.split_first() {
        Some(x) => x,
        None => return,
    };
    let contexts: [(&[u8], u32); 12] = [
        (b"", tree::HTML),
        (b"body", tree::HTML),
        (b"div", tree::HTML),
        (b"table", tree::HTML),
        (b"tr", tree::HTML),
        (b"td", tree::HTML),
        (b"select", tree::HTML),
        (b"template", tree::HTML),
        (b"textarea", tree::HTML),
        (b"script", tree::HTML),
        (b"svg", tree::SVG),
        (b"math", tree::MATHML),
    ];
    let (name, ns) = contexts[(*first % 12) as usize];
    let input = tokenizer::newlines(rest);
    let t = tree::build(&input, first & 16 != 0, name, ns);
    let count = t.n.len() / 16;
    let mut seen = vec![false; count];
    let mut roots = vec![1u32];
    for i in 2..count {
        if tree::get(&t, i as u32, tree::KIND) == tree::CONTENTS {
            roots.push(i as u32);
        }
    }
    let mut todo = roots;
    while let Some(p) = todo.pop() {
        let mut prev = 0;
        let mut c = tree::get(&t, p, tree::FIRST);
        while c != 0 {
            assert!((c as usize) < count && c > 1, "a link outside the tree");
            assert!(!seen[c as usize], "a node reached twice");
            seen[c as usize] = true;
            assert_eq!(tree::get(&t, c, tree::PARENT), p, "a child whose parent is another node");
            assert_eq!(tree::get(&t, c, tree::PREV), prev, "a previous sibling that is wrong");
            let (s, e) = (tree::get(&t, c, tree::START) as usize, tree::get(&t, c, tree::END) as usize);
            assert!(s <= e && e <= t.b.len(), "a name or text outside the bytes");
            if tree::get(&t, c, tree::KIND) == tree::ELEMENT {
                let (a, z) = (tree::get(&t, c, tree::START2) as usize, tree::get(&t, c, tree::END2) as usize);
                assert!(a <= z && z * 5 <= t.at.len(), "attributes outside their vector");
            }
            todo.push(c);
            prev = c;
            c = tree::get(&t, c, tree::NEXT);
        }
        assert_eq!(tree::get(&t, p, tree::LAST), prev, "a last child that is wrong");
    }
}
