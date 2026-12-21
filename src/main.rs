// Copyright 2026 olivetty (https://github.com/olivetty)
// SPDX-License-Identifier: AGPL-3.0-only

//! lector: reads an HTML page on standard input and writes Markdown for an AI agent.
//!
//! Usage: `lector [-v] [URL] < page.html > page.md`. The URL makes links absolute; `-v` prints counts on
//! standard error. First version: a forgiving tokenizer with no tree. Text that a person would not see is
//! dropped: comments, scripts, styles, elements marked `hidden` or styled `display:none`, `visibility:hidden`,
//! `font-size:0` or `opacity:0` inline, and invisible characters (zero-width, direction overrides, tag
//! characters). Styles from separate CSS files are not read, so text hidden by a class still passes.
//!
//! This file is in Rattle's Rust dialect: memory safety is proved for every input, and an overflow or a bad
//! index aborts instead of running on. No contract yet says what the output means.

use std::io::{Read, Write};

mod brotli;
mod gcm;
mod kdf;
mod chacha;
mod control;
mod der;
mod ecdsa;
mod field;
mod font;
mod http;
mod gzip;
mod html;
mod html_tables;
mod huf4;
mod icon;
mod icon_data;
mod h2;
mod hpack;
mod keys;
mod keysym_table;
mod loader;
mod mcp;
mod modular;
mod p256;
mod rsa;
mod selftest;
mod sha256;
mod sha512;
mod signature;
mod text;
mod tls;
mod tokenizer;
mod tree;
mod tree_tables;
mod unix;
mod web;
mod window;
mod x11;
mod x25519;
mod x509;
mod zstd;

use html::{convert, is, push_num, starts_ci, Converted, Stats};
fn load(address: &[u8]) -> Result<(Vec<u8>, Vec<u8>), String> {
    let p = fetch(address, false)?;
    Ok((with_links(p.text, &p.urls), p.url))
}

/// A page that a browser already holds (lector-web gives its HTML after its scripts ran), as `load` gives one.
fn from_html(html: &[u8], address: &[u8]) -> Result<(Vec<u8>, Vec<u8>), String> {
    let mut c = convert(html, address);
    c.page.truncate(c.text_end);
    Ok((with_links(c.page, &c.urls), address.to_vec()))
}

/// The Markdown followed by its numbered links.
fn with_links(text: Vec<u8>, urls: &[Vec<u8>]) -> Vec<u8> {
    let mut page = text;
    if !urls.is_empty() {
        page.push(b'\n');
        let mut k = 0;
        while k < urls.len() {
            page.push(b'[');
            push_num(&mut page, k + 1);
            page.extend_from_slice(b"]: ");
            page.extend_from_slice(&urls[k]);
            page.push(b'\n');
            k += 1;
        }
    }
    page
}

/// A page as an agent gets it: the header and the text, apart from the numbered links they point to.
struct Fetched {
    text: Vec<u8>,
    urls: Vec<Vec<u8>>,
    url: Vec<u8>,
    status: u16,
    bytes: usize,
}

/// Fetches a page and turns it into Markdown unless it is already text. With `public_only`, addresses that are not
/// on the public internet are refused.
fn fetch(address: &[u8], public_only: bool) -> Result<Fetched, String> {
    let mut timing = http::Timing { protocol: "", encoding: String::new(), connect_ms: 0.0, handshake_ms: 0.0, transfer_ms: 0.0, bytes: 0, suite: 0, tls: String::new(), redirects: 0 };
    let response = http::get(address, &mut timing, public_only)?;
    let ct = response.content_type.as_slice();
    let plain = starts_ci(ct, 0, b"text/plain") || starts_ci(ct, 0, b"text/markdown");
    let (mut text, urls) = if plain {
        (response.body, Vec::new())
    } else {
        let mut c = convert(&response.body, &response.url);
        c.page.truncate(c.text_end);
        (c.page, c.urls)
    };
    if response.status != 200 {
        let mut note = format!("> The server answered with status {}.\n\n", response.status).into_bytes();
        note.extend_from_slice(&text);
        text = note;
    }
    Ok(Fetched { text, urls, url: response.url, status: response.status, bytes: timing.bytes })
}

const USAGE: &str = "usage: lector                          with a display, the window (as its launcher starts it)
       lector [-v] URL                 fetch a page and print it as Markdown
       lector [-v] --stdin [URL] < page.html   convert a saved page (URL makes links absolute)
       lector --mcp [--allow-private]          serve the tool `read` to AI agents over MCP (stdin and stdout)
       lector --mcp --window-tools             also the window_ tools: an agent drives lector's open windows
       lector --selftest                       check the cryptography and decoders against published test vectors
       lector --tokenize PAGE.html             time the HTML tokenizer on a saved page
       lector --parse PAGE.html                time HTML tree construction on a saved page
       lector --tree CASES                     build the trees of tools/wpt_tree.py's cases and print them
       lector --window [URL]                   read pages in a window that lector draws itself (X11)
       lector --window --tabs LIST [URL]       the same, with each address of LIST in a tab, loading at once
       lector --snapshot OUT.ppm [--stdin] [URL]   draw the page's first screen to a picture, with no window
       tools/dev.sh [URL]                      develop: one window that each new build takes over";

fn main() -> std::io::Result<()> {
    let mut verbose = false;
    let mut from_stdin = false;
    let mut selftest = false;
    let mut open_window = false;
    let mut snapshot: Option<String> = None;
    let mut want_snapshot = false;
    let mut vectors: Option<String> = None;
    let mut fuzz: Vec<String> = Vec::new();
    let mut limbo: Option<String> = None;
    let mut want_limbo = false;
    let mut tokens: Option<String> = None;
    let mut want_tokens = false;
    let mut tokenize: Option<String> = None;
    let mut trees: Option<String> = None;
    let mut parse: Option<String> = None;
    let mut want_parse = false;
    let mut want_trees = false;
    let mut want_tokenize = false;
    let mut want_fuzz = false;
    let mut want_vectors = false;
    let mut hold: Option<String> = None;
    let mut want_hold = false;
    let mut into: Option<String> = None;
    let mut want_into = false;
    let mut tabs_list: Option<String> = None;
    let mut want_tabs = false;
    let mut mcp = false;
    let mut allow_private = false;
    let mut window_tools = false;
    let mut address = Vec::new();
    let mut args = std::env::args();
    // With no argument and a display, lector is the window, as its launcher starts it (data/lector.desktop).
    let bare = args.len() <= 1;
    args.next();
    for arg in args {
        let a = arg.as_bytes();
        if is(a, b"-v") {
            verbose = true;
        } else if is(a, b"--stdin") {
            from_stdin = true;
        } else if is(a, b"--selftest") {
            selftest = true;
        } else if is(a, b"--limbo") {
            want_limbo = true;
        } else if is(a, b"--tokens") {
            want_tokens = true;
        } else if is(a, b"--tokenize") {
            want_tokenize = true;
        } else if is(a, b"--tree") {
            want_trees = true;
        } else if is(a, b"--parse") {
            want_parse = true;
        } else if is(a, b"--fuzz") {
            want_fuzz = true;
        } else if is(a, b"--signature-vectors") {
            want_vectors = true;
        } else if is(a, b"--window") {
            open_window = true;
        } else if is(a, b"--snapshot") {
            want_snapshot = true;
        } else if is(a, b"--mcp") {
            mcp = true;
        } else if is(a, b"--allow-private") {
            allow_private = true;
        } else if is(a, b"--window-tools") {
            window_tools = true;
        } else if is(a, b"--hold") {
            want_hold = true;
        } else if is(a, b"--into") {
            want_into = true;
            open_window = true;
        } else if is(a, b"--tabs") {
            want_tabs = true;
            open_window = true;
        } else if want_limbo && limbo.is_none() {
            limbo = Some(arg);
        } else if want_tokens && tokens.is_none() {
            tokens = Some(arg);
        } else if want_tokenize && tokenize.is_none() {
            tokenize = Some(arg);
        } else if want_trees && trees.is_none() {
            trees = Some(arg);
        } else if want_parse && parse.is_none() {
            parse = Some(arg);
        } else if want_fuzz && fuzz.len() < 2 {
            fuzz.push(arg);
        } else if want_vectors && vectors.is_none() {
            vectors = Some(arg);
        } else if want_snapshot && snapshot.is_none() {
            snapshot = Some(arg);
        } else if want_hold && hold.is_none() {
            hold = Some(arg);
        } else if want_into && into.is_none() {
            into = Some(arg);
        } else if want_tabs && tabs_list.is_none() {
            tabs_list = Some(arg);
        } else if is(a, b"-h") || is(a, b"--help") {
            println!("{}", USAGE);
            return Ok(());
        } else {
            address = arg.into_bytes();
        }
    }
    if let Some(path) = tokens {
        if selftest::tokens(&path) {
            return Ok(());
        }
        std::process::exit(1);
    }
    if let Some(path) = trees {
        if selftest::trees(&path) {
            return Ok(());
        }
        std::process::exit(1);
    }
    if let Some(path) = parse {
        selftest::parse(&path);
        return Ok(());
    }
    if let Some(path) = tokenize {
        selftest::tokenize(&path);
        return Ok(());
    }
    if let Some(path) = limbo {
        if selftest::limbo(&path) {
            return Ok(());
        }
        std::process::exit(1);
    }
    if fuzz.len() == 2 {
        if selftest::fuzz(&fuzz[0], &fuzz[1]) {
            return Ok(());
        }
        std::process::exit(1);
    }
    if let Some(path) = vectors {
        if selftest::vectors(&path) {
            return Ok(());
        }
        std::process::exit(1);
    }
    if selftest {
        if selftest::run() {
            return Ok(());
        }
        std::process::exit(1);
    }
    if mcp {
        return mcp::serve(!allow_private, window_tools);
    }
    if let Some(dir) = hold {
        if let Err(e) = window::hold(&dir) {
            eprintln!("lector: {}", e);
            std::process::exit(1);
        }
        return Ok(());
    }
    let tabs = match &tabs_list {
        Some(path) => match window::read_list(path) {
            Ok(list) => list,
            Err(e) => {
                eprintln!("lector: {}", e);
                std::process::exit(1);
            }
        },
        None => Vec::new(),
    };
    if bare && std::env::var("DISPLAY").is_ok() {
        open_window = true;
    }
    if open_window && !from_stdin {
        if let Err(e) = window::run(address, None, into, tabs) {
            eprintln!("lector: {}", e);
            std::process::exit(1);
        }
        return Ok(());
    }
    if !from_stdin && address.is_empty() {
        eprintln!("{}", USAGE);
        std::process::exit(2);
    }

    let started = std::time::Instant::now();
    let mut input = Vec::new();
    let mut base = address.clone();
    let mut timing = http::Timing { protocol: "", encoding: String::new(), connect_ms: 0.0, handshake_ms: 0.0, transfer_ms: 0.0, bytes: 0, suite: 0, tls: String::new(), redirects: 0 };
    let mut plain_text = false;
    if from_stdin {
        std::io::stdin().read_to_end(&mut input)?;
    } else {
        let response = match http::get(&address, &mut timing, false) {
            Ok(r) => r,
            Err(e) => {
                eprintln!("lector: {}", e);
                std::process::exit(1);
            }
        };
        if response.status != 200 {
            eprintln!("lector: the server answered with status {}", response.status);
        }
        let ct = response.content_type.as_slice();
        plain_text = starts_ci(ct, 0, b"text/plain") || starts_ci(ct, 0, b"text/markdown");
        base = response.url;
        input = response.body;
    }

    let convert_start = std::time::Instant::now();
    let converted = if plain_text {
        Converted { page: input.clone(), nodes: 0, links: 0, stats: Stats::default(), text_end: input.len(), urls: Vec::new() }
    } else {
        convert(&input, &base)
    };
    let convert_ms = convert_start.elapsed().as_secs_f64() * 1000.0;

    if open_window {
        if let Err(e) = window::run(base, Some(converted.page), into, tabs) {
            eprintln!("lector: {}", e);
            std::process::exit(1);
        }
        return Ok(());
    }

    if let Some(path) = snapshot {
        let fonts_start = std::time::Instant::now();
        let fonts = match text::load_fonts() {
            Ok(f) => f,
            Err(e) => {
                eprintln!("lector: {}", e);
                std::process::exit(1);
            }
        };
        let fonts_ms = fonts_start.elapsed().as_secs_f64() * 1000.0;
        let scale = match std::env::var("LECTOR_SCALE") {
            Ok(v) => v.parse::<f32>().unwrap_or(2.0),
            Err(_) => 2.0,
        };
        let layout_start = std::time::Instant::now();
        let mut page = text::Page::new(fonts, converted.page, 1152, scale);
        let layout_ms = layout_start.elapsed().as_secs_f64() * 1000.0;
        let paint_start = std::time::Instant::now();
        let picture = text::snapshot(&mut page, 1152, 2400);
        let paint_ms = paint_start.elapsed().as_secs_f64() * 1000.0;
        let again_start = std::time::Instant::now();
        let _ = text::snapshot(&mut page, 1152, 2400);
        let again_ms = again_start.elapsed().as_secs_f64() * 1000.0;
        std::fs::write(&path, &picture)?;
        eprintln!(
            "lector: fonts {:.1} ms, layout {:.1} ms ({} px tall, {} links), first paint {:.1} ms ({} different letters drawn), cached paint {:.1} ms",
            fonts_ms, layout_ms, page.height, page.urls.len(), paint_ms, page.cached_glyphs(), again_ms
        );
        return Ok(());
    }

    let mut stdout = std::io::stdout();
    stdout.write_all(&converted.page)?;
    stdout.flush()?;

    if verbose {
        if !from_stdin {
            let suite = if timing.suite != 0 { timing.tls.clone() } else { String::from("plain HTTP") };
            eprintln!(
                "lector: {}, {} | connect {:.1} ms, handshake {:.1} ms, download {:.1} ms ({} bytes{}), {} redirects",
                timing.protocol,
                suite,
                timing.connect_ms,
                timing.handshake_ms,
                timing.transfer_ms,
                timing.bytes,
                if timing.encoding.is_empty() { String::new() } else { format!(", {}", timing.encoding) },
                timing.redirects
            );
        }
        eprintln!(
            "lector: converted {} bytes to {} in {:.1} ms; {} nodes, {} links; dropped {} comments, {} hidden elements, {} invisible characters, {} script/style/nav and similar",
            input.len(),
            converted.page.len(),
            convert_ms,
            converted.nodes,
            converted.links,
            converted.stats.comments,
            converted.stats.hidden,
            converted.stats.invisible,
            converted.stats.skipped
        );
        eprintln!("lector: total {:.1} ms", started.elapsed().as_secs_f64() * 1000.0);
    }
    Ok(())
}
