# lector

A light browser on Chromium, for one person and their agents.

- **For people:** a normal browser window. Only the tab in front runs; a tab you leave goes to sleep at once and comes
  back where it was. Ads and trackers are blocked, YouTube's video ads too.
- **For agents:** the same browser over MCP. A page comes as Markdown, in few tokens, and usually without running a
  browser for it at all. When a page needs one, the agent clicks and types in it as a person would.

## Install

    tools/install.sh

It builds lector, installs it for this user with its icon, and asks for the root password once: Ubuntu lets only
programs that have an AppArmor profile build Chromium's sandbox. It needs Rust, CMake and Ninja; the build downloads
Chromium itself (CEF). Run it again to update.

That Chromium plays no H.264 and AAC, and is about 17% slower than Chrome. `tools/chromium.sh FOLDER` builds one that has
both and is as fast; it takes an hour or more and 60 GB. Then `CEF_PATH=FOLDER/cef tools/install.sh`.

## For an agent

    claude mcp add lector -- ~/.local/bin/lector --mcp

| Tool | What it does |
|---|---|
| `read` | Opens an address, or reads the open page. A long page comes as its contents and its beginning; then by section. |
| `find` | The passages of a page that mention some words. |
| `act` | Clicks, types, chooses, presses, scrolls, goes back; answers with what changed. |
| `tabs` | Lists and closes tabs. |
| `screenshot` | A picture of the page. |

While an agent works in a tab of yours, the tab shows it, and the address bar says what it did.

An agent has cookies of its own. It can use a tab of yours only after you press the robot button on that tab, and until
you press it again, close the tab or go to another site. It cannot open addresses on this computer or its network unless it was
started with `--allow-private`.

`lector --read ADDRESS` prints a page as an agent reads it. In the window, the **Agent** button shows the same.

## Keys

Chrome's: Ctrl + T, W, Tab, 1–9, L, R, F, P, +, −, 0; Ctrl + Shift + T brings back a closed tab; Alt + ←, →; F5, F11;
Ctrl + Shift + I for DevTools. Of its own: Ctrl + U shows the page as an agent reads it, and F12 shows measurements:
memory, processor, tabs awake, how long the page took, what was blocked.

## What it does not do

- No Widevine: Netflix and Spotify do not play.
- On the Chromium that the build downloads, no H.264 and AAC either: videos offered only so do not play, YouTube's live
  streams among them. On one built with `tools/chromium.sh` they do.
- No extensions, no sync, no saved passwords.

Ads are blocked with Brave's engine, the EasyList and uBlock Origin lists, and uBlock Origin's own scripts
(`data/scriptlets.json`, GPL-3.0, by Raymond Hill and contributors).

More: [docs/ARCHITECTURE.md](docs/ARCHITECTURE.md), [docs/JOURNAL.md](docs/JOURNAL.md).
