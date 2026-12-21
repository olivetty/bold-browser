# lector

A web reader for AI agents, written in [Rattle](https://github.com/anthropics/rattle). It gives an agent the text of a
page as Markdown, fast, with fewer tokens, and without the text that the page hides from people.

**Status: step 2.** lector fetches a page itself, over HTTPS with its own TLS 1.3 (and TLS 1.2 for servers that speak
nothing newer) written in Rattle (no OpenSSL, no C), and converts it. One static binary of about 900 KB. It checks the server's certificate chain against the
system's roots: see Security below.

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
tools/install.sh                                                # put lector, its icon and its launcher in your menu
tools/lector-launch.sh bazel-bin/lector --window                # the window with the hidden WebKit reader, as the icon does
bazel-bin/lector --mcp                                          # a tool for agents, over MCP (see below)
```

`-v` prints timings and counts on standard error. `//:lector` is built at O3, which keeps its theorem
(docs/SOUNDNESS.md); `//:lector_fast` is the same source unproved, only to compare speed.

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
  `lector.theorem`, 38 MB, and `lector.verdict`). The source is in Rattle's Rust dialect, so an overflow or a bad
  index aborts the program instead of running on. One such abort, on a record that arrived in two pieces, was the
  first bug that real sites found; it stopped the program instead of reading the wrong memory.
- **Not proved yet:** that it never aborts, that it always ends, or anything about what the output means. The first
  exceptions are in plain Rattle, proved to never abort and to end, so they have no run-time check: zstd's
  four-stream Huffman loop (`src/huf4.rt`), the HTML tokenizer (`src/tokenizer.rt`, all 84 states of the
  standard, which passes html5lib's 7,046 tokenizer runs) and the HTML tree (`src/tree.rt`, all 21 insertion modes,
  which gives the expected tree in 1,967 of WPT's 1,973 cases; the 6 others run a script). Every page lector reads
  goes through them: `html.rs` writes the Markdown from that tree.
  docs/SOUNDNESS.md says what the proof rests on, and how the rest is tested instead (test vectors, x509-limbo,
  fuzzing with libFuzzer and by processes, a constant-time check under Valgrind).
- **Not caught:** text hidden by a CSS class or by an external style sheet (`class="visually-hidden"`), and pages that
  build their text with JavaScript.
- Input is taken as UTF-8.

## Security: what the TLS does and does not do
Written from RFC 8446 (TLS 1.3), RFC 5246, 8422, 7627, 5288, 7905 and 5746 (TLS 1.2 with ECDHE or RSA key exchange,
the extended master secret and AEAD only), RFC 10024 (X25519MLKEM768), FIPS 203 (ML-KEM) and FIPS 204 (ML-DSA), RFC
7748 (X25519), RFC 5903 and NIST SP 800-56A (P-256), RFC 8439 (ChaCha20-Poly1305), FIPS 197 and SP 800-38D (AES-GCM),
FIPS 180-4 (SHA-256, SHA-384, SHA-512), RFC 2104 and 5869 (HMAC, HKDF), RFC 5280 and 9525 (certificates and names),
RFC 8017 (RSA) and SEC 1 (ECDSA). `lector --selftest` checks every primitive against the test vectors published with
those standards (51 of 51 pass), and the signature and AEAD checks agree with all 2,459 Wycheproof vectors that have
a definite answer (`tools/wycheproof.py`). The certificate checks agree with 9,733 of the 9,769 x509-limbo cases they
can run (`tools/limbo.py`; the 36 left are listed in docs/CERTS.md). docs/TLS12.md has the sources and the
measurements of the TLS 1.2 and P-256 step; docs/PQC-RATTLE.md what lector took from pqc-rattle (AES, ML-KEM,
ML-DSA, SHA-3).

- **It encrypts, and it checks the handshake:** a record that was changed is refused, and the server's Finished
  message must match the whole handshake.
- **It checks who the server is.** The certificate chain must lead to a root of the system's bundle, every certificate
  must be valid now, every issuer a CA allowed to sign it, the host must be a name of the certificate's
  subjectAltName, every issuer's name constraints must allow the names under it, and the server must sign the
  handshake with the certificate's key (CertificateVerify in TLS 1.3, ServerKeyExchange in TLS 1.2). RSA 2048 to 8192
  bits, ECDSA P-256 and P-384, ML-DSA-44, -65 and -87. docs/CERTS.md has every rule and its source. **Not checked:** revocation, Certificate
  Transparency, and missing intermediates are not fetched.
- A TLS 1.2 answer from a server that marks it as a downgrade from TLS 1.3 (RFC 8446, 4.1.3) is refused.
- **The key exchange resists a future quantum computer:** X25519MLKEM768 (ML-KEM-768 beside X25519) is offered first,
  as Chrome does; Google, Cloudflare, Facebook and Wikipedia chose it.
- **Secrets are handled in constant time, as far as Valgrind sees** (ctgrind, `tools/ct/`): AES-GCM (bitsliced, from
  pqc-rattle, with a GHASH after BearSSL's), ChaCha20-Poly1305, X25519, P-256, HMAC and HKDF, ML-KEM. This is a check
  of rustc's build of the same source, not a proof (docs/SOUNDNESS.md).
- **Not supported:** a HelloRetryRequest for any group but P-256, the four CBC suites (offered as Chrome offers them,
  refused if chosen), client certificates.
- **lector presents itself as Chrome 159**, its TLS and HTTP/2 included: the same JA4 and HTTP/2 fingerprint as
  Chrome 159, GREASE, a random extension order, ECH GREASE, ALPS, certificate compression with brotli, Chrome's
  headers, and gzip, deflate, br and zstd bodies unpacked (docs/CHROME.md). `LECTOR_IDENTITY=lector` sends its own
  name and preferences instead.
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
Measured again the same night, now that lector asks for gzip, deflate, brotli and zstd and speaks HTTP/2: median of
7 runs taken in turn, lector 338 ms against 343 ms for `curl --compressed | html2text` on Wikipedia, and within 20 ms
of it on Hacker News, anthropic.com, MDN and BBC News (WINS.md).

## Converting saved pages
Conversion alone, no network: the page is parsed into the tree a browser would build, then written as Markdown.
2026-12-19, after step 5 of docs/HTML.md, Intel Core Ultra 7 270K Plus, one core, average of 20 runs, process start
included. Pages saved from the sites that day (not in git: they belong to their sites).

| Page | lector, proved | lector, O3 unproved | html2text (C++) |
|---|---|---|---|
| Wikipedia "Romania", 1.8 MB | 9.0 ms | 9.0 ms | 31.8 ms |
| MDN WebGPU, 217 KB | 1.6 ms | 1.6 ms | 4.2 ms |
| Hacker News, 32 KB | 0.46 ms | 0.53 ms | 9.3 ms |
| example.com, 0.6 KB (1000 runs) | 0.16 ms | 0.15 ms | 0.60 ms |

Peak memory on Wikipedia: 10.6 MB (html2text: 16.8 MB). Before step 5, with its own tokenizer and no tree, lector
took 6.1 ms and 7.0 MB on Wikipedia in the same run: the tree costs about 3 ms and 3.6 MB there, for the same text.
The proved and the O3 build give byte-identical output on all nine test pages. html2text writes plain text, not
Markdown, so it is a reference for speed, not for the same job.

How we will measure quality, tokens, safety and speed against other tools for agents: [BENCHMARK.md](BENCHMARK.md).

## A window of its own (experiment)
`lector --window URL` shows a page as an agent gets it, in a window with no toolkit and no browser engine. lector
speaks the X11 protocol itself over the X server's Unix socket (`src/x11.rs`, no Xlib, XCB, GTK or Qt), reads the
system's TrueType fonts itself (`src/font.rs`), lays out the Markdown (`src/text.rs`) and draws every letter. A bar
at the top has back, forward, reload and the address: click it or press Ctrl + L to type another, Enter to open it,
Ctrl + V to paste, Ctrl + C to copy (keys are read through the server's keyboard map, `src/keys.rs`). Scroll with
the wheel or the keys, click a link to follow it, Alt + Left and Alt + Right (or BackSpace and the mouse's side
buttons) to go back and forward, F5 to reload, Ctrl + Q to close. Tabs work with Chrome's keys (Ctrl + T, Ctrl + W, Ctrl + Tab, Ctrl + 1 to 9, Ctrl +
Shift + T); a middle click or Ctrl + click opens a link in a tab behind, and pages load in the background
(`src/loader.rs`, up to 32 at once). `lector --window --tabs LIST` opens every address of LIST in a tab. The right
button opens a menu for the link, the page, the tab or the address bar, with "Copy page as Markdown".

It is one program with two sides. For a person: `lector` with no argument opens the window, and `tools/install.sh`
puts it in the desktop's menu with its icon (`data/icon/`, `src/icon.rs`), so it starts like any program; it
keeps its tabs and the place in the page between runs (`~/.local/state/lector`). For an agent: `lector URL` and
`lector --mcp`. The window shows both: a switch at its top right (or Ctrl + U) shows the page as a person reads it or
the Markdown exactly as an agent gets it, with its size in tokens. F12 opens a debug panel, as Chrome's DevTools:
frame times and memory, then Network (each page that came, how long, how much), Console (failures, error statuses,
the build loop's news), Tabs and Agent. Development is the same program: `tools/dev.sh` only rebuilds it and starts
each build in the same window, because Rattle's library cannot start a program itself. None of this existed in Rattle, so
each piece follows a published source, read first: [docs/WINDOW.md](docs/WINDOW.md) says which source settled what
(the OpenType specification, Apple's TrueType manual, ttf-parser, the font-rs rasterizer, FreeType's notes on
blending, the X11 protocol).

The Human view is a reader, as an e-book reader shows a page: its text from top to bottom, with its links, drawn by
lector itself. lector fetches the page and shows it at once; when `tools/lector-web.py` runs (Python, GTK 3 and
WebKitGTK, which GNOME already has; lector's icon starts it), WebKit then loads the same page in a view that is never
on screen, runs its scripts, and Mozilla's Readability (Firefox's reader view) takes the article out of it; lector
turns that into its Markdown and shows it in place of its own fetch. Pages built by JavaScript are read that way.
WebKit runs in the helper's own process: lector's window, network and Markdown stay proved, and without the helper
the window shows lector's own fetch. `LECTOR_WEB_SHOW=1` puts WebKit's own view in the window instead, as before.
[docs/WEBKIT.md](docs/WEBKIT.md) has the sources, the design and the measurements.

Measured on 2026-12-19, on GNOME with Wayland (XWayland, 2× scale, window 1152x2448), proved build:

| What | Measured |
|---|---|
| Reading the five fonts | 0.9 to 1.1 ms |
| Laying out a page | 0.6 ms (HN) to 21 ms (Wikipedia's Romania, 220,000 px tall, 2,083 links) |
| First frame on the server, page already in memory | 49 ms on Wikipedia |
| A full frame, drawn and sent | 15.9 ms |
| A step of the wheel (144 px): the window copied onto itself, a strip drawn and sent | 0.74 ms on Wikipedia, 100 steps |
| Following a link on MDN: fetch, convert, lay out, draw | 370 ms fetch, 0.6 ms layout, 3.9 ms drawing |
| Back | 7.2 ms, at the same place on the page (16.2 ms on Wikipedia, 2026-12-20, `lector_fast`) |
| Forward | 12.3 ms on Wikipedia (2026-12-20, `lector_fast`) |
| An address typed and opened: example.com | 156 ms, fetch and convert (2026-12-20) |
| 100 tabs at once (bench/corpus/urls.txt) | all 100 came in 1.7 s, none failed; 111 MB at the peak (2026-12-20, `lector_fast`) |
| 200 tabs at once (urls.txt and more.txt) | 199 came in 3 s (90% in 1.7 s), one site sent nothing; 150 MB at the peak; 15 of them a refusal (403 and the like) |
| A tab brought to the front: laid out, drawn | 2.8 ms at the median, 22.8 ms at most (Wikipedia's Romania), 200 tabs |
| Peak memory | 46 MB on Wikipedia, 31 MB on MDN |
| Binary | 677 KB, static |

The scroll and link timings come from `LECTOR_BENCH=N`, which scrolls the window by itself and, with
`LECTOR_BENCH_CLICK=1`, follows the first link in view through the same hit test a click uses, goes back and forward;
`LECTOR_BENCH_TYPE=TEXT` types TEXT into the address bar through the same calls as the keys and opens it;
`LECTOR_BENCH_TABS=LIST` opens every address of LIST in a tab at once and brings each to the front;
`LECTOR_BENCH_MENU=1` opens the menu on a link and takes "Open link in new tab"; `LECTOR_BENCH_PASTE=1` copies and
pastes through the server with a selection of lector's own; `LECTOR_BENCH_AGENT=1` shows the agent's view and back;
`LECTOR_BENCH_PANEL=1` opens the debug panel at each section; `LECTOR_BENCH_WEB=LIST`, with lector-web running, opens
each address of LIST in WebKit's Human view and compares the Agent view's Markdown with lector's own fetch. No input is faked, and a bench keeps no session unless
`LECTOR_STATE` names a folder.
The Markdown of the eight saved pages is byte-identical to before. What it cannot do yet: kerning (Noto keeps it in
`GPOS`), Chinese, Japanese and Korean (no TrueType font for them on this system), images, selecting and copying text
on the page, dragging tabs, and letters typed with AltGr (XKB's third level).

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
(`tools/mcp_test.py`). The certificate is checked (see Security above).

## Next steps
1. ~~Check the server's certificate: X.509, RSA and ECDSA signatures, the system's root certificates.~~ Done
   (docs/CERTS.md).
2. ~~Ask for gzip and decompress it with Rattle's verified zlib.~~ Done (docs/CHROME.md).
3. ~~Look like Chrome down to TLS and HTTP/2, with brotli and zstd.~~ Done (docs/CHROME.md).
4. A JavaScript parser and interpreter, for the pages that build their text with scripts (docs/VISION.md). Under way
   (docs/JS.md): the parser and the regular-expression engine are in `src/js`, ported from Lumen and checked against Node
   and test262; nothing runs a script yet.
5. Compare with other tools for agents (Jina Reader, the fetch server, headless Chrome), as BENCHMARK.md says.
6. Contracts: never aborts, always ends, and no character that the input hides reaches the output.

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
