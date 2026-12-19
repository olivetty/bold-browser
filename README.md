# lector

A web reader for AI agents, written in [Rattle](https://github.com/anthropics/rattle). It gives an agent the text of a
page as Markdown, fast, with fewer tokens, and without the text that the page hides from people.

**Status: step 2.** lector fetches a page itself, over HTTPS with its own TLS 1.3 (and TLS 1.2 for servers that speak
nothing newer) written in Rattle (no OpenSSL, no C), and converts it. One static binary of about 830 KB. **It does not check the server's certificate yet:** see
Security below.

Output: the title, the text, headings, lists, code blocks, tables, and links numbered `[text][n]` with their addresses
listed at the end, so an agent can say "open 3".

## Build and run
You need Linux on x86-64 with AVX2, [Bazelisk](https://github.com/bazelbuild/bazelisk), GNU coreutils first on `PATH`,
and a clone of Rattle with its compiler at `rattle/build/rattle` (Rattle's README explains the bootstrap). Then tell
Bazel where the clone is, in `user.bazelrc` (not in git):

```
common --override_module=rattle=/path/to/rattle/rattle
```

```bash
bazel build //:lector
bazel-bin/lector https://en.wikipedia.org/wiki/Romania          # fetch and convert
bazel-bin/lector --stdin https://example.com/ < page.html       # convert a saved page
bazel-bin/lector --selftest                                     # the cryptography against published test vectors
bazel-bin/lector --window https://en.wikipedia.org/wiki/Romania # read it in a window that lector draws (X11)
bazel-bin/lector --snapshot page.ppm https://example.com/       # the first screen as a picture, with no window
tools/dev.sh https://example.com/                               # develop: each new build takes the same window over
bazel-bin/lector --mcp                                          # a tool for agents, over MCP (see below)
```

`-v` prints timings and counts on standard error. `//:lector_fast` is the same source, unproved, at O3, only to
compare speed.

Tested with Rattle commit `3237c1496` and the compiler whose SHA-256 is
`f33002fbf311d44a0c1d4df229dbcbed5bdb06e401a992fb12f615fdc35747e0`, the build that four independent bootstraps agreed
on in [anthropics/rattle#13](https://github.com/anthropics/rattle/issues/13).

## What it drops: text a person would not see
Comments, `<script>`, `<style>`, `<template>`, `<svg>`, `<nav>`, `<footer>`, buttons, closed dialogs, elements with the
`hidden` attribute or an inline `display:none`, `visibility:hidden`, `font-size:0` or `opacity:0`, links to the page
in other languages (`hreflang`), and invisible characters (zero-width, direction overrides, Unicode tag characters).
If the page has exactly one `<main>` (or else one `<article>`), only that part is kept.

`testdata/trap.html` hides six instructions for agents in those ways (a comment, four hidden elements, and one
sentence written in invisible Unicode tag characters). lector drops all six. `html2text -utf8` drops the comment and
passes the other five on, the invisible sentence included.

## What is proved, and what is not
- **Proved:** memory safety for any input, the network code and the cryptography included (the build writes
  `lector.theorem`, 10.6 MB, and `lector.verdict`). The source is in Rattle's Rust dialect, so an overflow or a bad
  index aborts the program instead of running on. One such abort, on a record that arrived in two pieces, was the
  first bug that real sites found; it stopped the program instead of reading the wrong memory.
- **Not proved yet:** that it never aborts, that it always ends, or anything about what the output means.
- **Not caught:** text hidden by a CSS class or by an external style sheet (`class="visually-hidden"`), and pages that
  build their text with JavaScript.
- Input is taken as UTF-8.

## Security: what the TLS does and does not do
Written from RFC 8446 (TLS 1.3), RFC 5246, 8422, 7627, 5288, 7905 and 5746 (TLS 1.2 with ECDHE, the extended master
secret and AEAD only), RFC 7748 (X25519), RFC 5903 and NIST SP 800-56A (P-256), RFC 8439 (ChaCha20-Poly1305), FIPS 197
and SP 800-38D (AES-GCM), FIPS 180-4 (SHA-256), RFC 2104 and 5869 (HMAC, HKDF). `lector --selftest` checks every
primitive against the test vectors published with those standards (26 of 26 pass). docs/TLS12.md has the sources and
the measurements of the TLS 1.2 and P-256 step.

- **It encrypts, and it checks the handshake:** a record that was changed is refused, and the server's Finished
  message must match the whole handshake.
- **It does not check the certificate yet.** Nothing proves that the server is the site it claims to be, so someone on
  the network path could stand in for it and serve another page. Checking the certificate chain (X.509, RSA and
  ECDSA signatures, the system's root certificates) is the next step. Until then, do not use lector where a forged
  page would do harm.
- **With TLS 1.2 the server also signs its key exchange**, and that signature is not checked either: the same gap as
  the certificate, closed by the same step. A TLS 1.2 answer from a server that marks it as a downgrade from TLS 1.3
  (RFC 8446, 4.1.3) is refused.
- **AES is not constant time** (its S-box lookups depend on the key and data). lector offers ChaCha20-Poly1305 first,
  which is, and 12 of the 13 servers tried chose it.
- **Not supported yet:** a HelloRetryRequest for any group but P-256, TLS 1.2 without ECDHE or with CBC suites,
  client certificates, brotli and zstd bodies (lector asks for gzip and deflate only), HTTP/2.
- **lector presents itself as Chrome 159** (its name and its request headers, captured from Chrome), since some
  sites answer nothing else; `LECTOR_IDENTITY=lector` sends its own name. Its TLS and HTTP are still its own, which
  some bot filters see (docs/CHROME.md).
- **Nothing here has been audited.** The cryptography is new code, checked by test vectors and by real servers only.

## Fetching real sites
2026-12-19, from a home connection in Romania, one run each. Every site completed the TLS 1.3 handshake.

| Site | Cipher the server chose | Total | Of which converting |
|---|---|---|---|
| example.com | ChaCha20-Poly1305 | 28 ms | 0.0 ms |
| digi24.ro (152 KB) | ChaCha20-Poly1305 | 40 ms | 0.5 ms |
| anthropic.com (182 KB) | ChaCha20-Poly1305 | 61 ms | 0.2 ms |
| gov.ro (98 KB) | ChaCha20-Poly1305 | 63 ms | 0.4 ms |
| Rust book chapter (57 KB) | AES-128-GCM | 75 ms | 0.3 ms |
| MDN WebGPU (220 KB) | ChaCha20-Poly1305 | 155 ms | 0.5 ms |
| BBC News (386 KB) | ChaCha20-Poly1305 | 263 ms | 0.4 ms |
| google.com (93 KB) | ChaCha20-Poly1305 | 312 ms | 0.1 ms |
| github.com/anthropics/rattle (268 KB) | ChaCha20-Poly1305 | 316 ms | 0.4 ms |
| Wikipedia "Romania" (1.8 MB) | ChaCha20-Poly1305 | 437 ms | 4.7 ms |
| threejs.org/docs (143 KB) | ChaCha20-Poly1305 | 471 ms | 1.2 ms |
| news.ycombinator.com (33 KB) | ChaCha20-Poly1305 | 802 ms | 0.2 ms |
| stackoverflow.com question | ChaCha20-Poly1305 | 32 ms | answered 403 with a "Just a moment..." check that needs JavaScript |

The network takes nearly all of the time. Against `curl` (OpenSSL) on the same pages, three runs each, lector took
about as long as curl's download alone. `curl --compressed | html2text` was faster on Wikipedia (0.35 s against
0.45 s) because it downloads the page gzipped; lector did not ask for compression then (it does now, docs/CHROME.md).

## Converting saved pages
Conversion alone, no network. 2026-12-19, Intel Core Ultra 7 270K Plus, average of 20 runs, process start included. Pages saved from the sites that
day (not in git: they belong to their sites).

| Page | lector, proved | lector, O3 unproved | html2text (C++) |
|---|---|---|---|
| Wikipedia "Romania", 1.8 MB | 10.9 ms | 7.8 ms | 35.7 ms |
| MDN WebGPU, 217 KB | 2.0 ms | 1.5 ms | 5.0 ms |
| Hacker News, 32 KB | 0.9 ms | 0.7 ms | 11.0 ms |
| example.com, 0.6 KB (1000 runs) | 0.29 ms | | 0.85 ms |

Peak memory on Wikipedia: 6.2 MB (html2text: 17 MB). The proved and the O3 build give byte-identical output on all
nine test pages. html2text writes plain text, not Markdown, so it is a reference for speed, not for the same job.

How we will measure quality, tokens, safety and speed against other tools for agents: [BENCHMARK.md](BENCHMARK.md).

## A window of its own (experiment)
`lector --window URL` shows a page as an agent gets it, in a window with no toolkit and no browser engine. lector
speaks the X11 protocol itself over the X server's Unix socket (`src/x11.rs`, no Xlib, XCB, GTK or Qt), reads the
system's TrueType fonts itself (`src/font.rs`), lays out the Markdown (`src/text.rs`) and draws every letter. Scroll
with the wheel or the keys, click a link to follow it, BackSpace to go back, F12 for a bar of measurements (frame
time, the frames per second the work would allow, memory). None of this existed in Rattle, so
each piece follows a published source, read first: [docs/WINDOW.md](docs/WINDOW.md) says which source settled what
(the OpenType specification, Apple's TrueType manual, ttf-parser, the font-rs rasterizer, FreeType's notes on
blending, the X11 protocol).

Measured on 2026-12-19, on GNOME with Wayland (XWayland, 2× scale, window 1152x2448), proved build:

| What | Measured |
|---|---|
| Reading the five fonts | 0.9 to 1.1 ms |
| Laying out a page | 0.6 ms (HN) to 21 ms (Wikipedia's Romania, 220,000 px tall, 2,083 links) |
| First frame on the server, page already in memory | 49 ms on Wikipedia |
| A full frame, drawn and sent | 15.9 ms |
| A step of the wheel (144 px): the window copied onto itself, a strip drawn and sent | 0.74 ms on Wikipedia, 100 steps |
| Following a link on MDN: fetch, convert, lay out, draw | 370 ms fetch, 0.6 ms layout, 3.9 ms drawing |
| Back | 7.2 ms, at the same place on the page |
| Peak memory | 46 MB on Wikipedia, 31 MB on MDN |
| Binary | 677 KB, static |

The scroll and link timings come from `LECTOR_BENCH=N`, which scrolls the window by itself and, with
`LECTOR_BENCH_CLICK=1`, follows the first link in view through the same hit test a click uses; no input is faked.
The Markdown of the eight saved pages is byte-identical to before. What it cannot do yet: kerning (Noto keeps it in
`GPOS`), Chinese, Japanese and Korean (no TrueType font for them on this system), images, selecting and copying text.

Native Wayland is not possible yet: Rattle's standard library cannot pass a file descriptor over a socket and has
no `mmap`. The three calls into Linux that open the socket leave proof goals (that the socket's type is allowed
and that the address has the length given), which the default tactic in `proofs/Lib.antt` answers.

## A tool for agents (MCP)
`lector --mcp` serves one tool, `read`, over the Model Context Protocol on standard input and output: a page's
Markdown, in parts of 40,000 characters for long pages, each part with the addresses of its own links. Addresses
that are not on the public internet are refused unless `--allow-private` is given. To give it to Claude Code:

```bash
claude mcp add --scope user lector -- /path/to/lector/bazel-bin/lector --mcp
```

Measured with Claude Code 2.1.318: it reads Wikipedia's Romania page in one call (38,996 characters of 173,807, with
the note naming the next part). [docs/MCP.md](docs/MCP.md) has the sources, the choices and the tests
(`tools/mcp_test.py`). The certificate is not checked yet (see Security above).

## Next steps
1. Check the server's certificate: X.509, RSA and ECDSA signatures, the system's root certificates.
2. ~~Ask for gzip and decompress it with Rattle's verified zlib.~~ Done (docs/CHROME.md).
3. Compare with other tools for agents (Jina Reader, the fetch server, headless Chrome), as BENCHMARK.md says.
4. Contracts: never aborts, always ends, and no character that the input hides reaches the output.

## License
The code is under the [GNU Affero General Public License, version 3](LICENSE) only (`AGPL-3.0-only`). You may use,
change and share it. If you change it and share it, or let others use it over a network, you have to publish your
changes under the same license.

- **A commercial license**, without the AGPL's conditions, is available for those who can't meet them: open an issue.
- **The name** "lector" is not covered by the license. A changed version that is shared or offered as a service should
  use another name.
- **Contributions** are welcome. So that the project can keep offering a commercial license, outside code is accepted
  under a contributor agreement, which will be published here before the first one is merged.
- The built program includes Rattle's standard library, which is under the Apache License 2.0.
