# lector

A web reader for AI agents, written in [Rattle](https://github.com/anthropics/rattle). It gives an agent the text of a
page as Markdown, fast, with fewer tokens, and without the text that the page hides from people.

**Status: step 1.** lector converts an HTML page that it reads on standard input. It does not fetch pages yet: that
comes next, in Rattle too (see Next steps).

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
bazel-bin/lector -v https://example.com/ < page.html > page.md
```

`-v` prints counts on standard error. The URL makes links absolute. `//:lector_fast` is the same source, unproved, at
O3, only to compare speed.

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
- **Proved:** memory safety for any input (the build writes `lector.theorem` and `lector.verdict`). The source is in
  Rattle's Rust dialect, so an overflow or a bad index aborts the program instead of running on.
- **Not proved yet:** that it never aborts, that it always ends, or anything about what the output means.
- **Not caught:** text hidden by a CSS class or by an external style sheet (`class="visually-hidden"`), and pages that
  build their text with JavaScript.
- Input is taken as UTF-8.

## First measurements
2026-12-19, Intel Core Ultra 7 270K Plus, average of 20 runs, process start included. Pages saved from the sites that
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

## Next steps
1. Fetching in Rattle: plain `http://` over the library's TCP and DNS, gzip through the verified zlib.
2. TLS 1.3, so that real sites open.
3. A mode for agents (MCP), so Claude Code can use it as a tool.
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
