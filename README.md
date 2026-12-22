<div align="center">

<img src="data/icon/lector-256.png" width="128" alt="lector's icon">

# lector

**A light browser on Chromium, for you and your AI agents.**

Tabs that sleep. No ads. No statistics, no account.<br>
And for agents, the web as Markdown.

[Install](#install) · [For agents](#for-agents) · [Privacy](#privacy) · [Keys](#keys) · [Limits](#limits) · [How it is built](docs/ARCHITECTURE.md)

</div>

---

## Why

- **Light.** Only the tab in front runs. A tab you leave goes to sleep at once, and comes back where it was; one that
  plays sound, or holds text you have not sent, stays awake.
- **Quiet.** Ads and trackers are blocked, YouTube's video ads too. The browser itself sends no statistics and has no account.
- **Fast.** With our own build of Chromium, as fast as Chrome.
- **Made for agents too.** An agent gets a page as Markdown, in few tokens, and most often without running a browser at
  all. When a page needs one, the agent clicks and types in it as a person would, and you see what it does.

## In numbers

Measured on one Linux computer, in December 2026, with empty profiles. The [journal](docs/JOURNAL.md) says how.

| | lector | Chrome 159 | Brave |
|---|---|---|---|
| Speedometer 3.1, higher is better (three runs) | **43.6 – 45.1** | 44.5 – 45.3 | – |
| Memory on YouTube's home page, after a minute (one run) | **352 MB** | 414 MB | 432 MB |

Of 15 well-known sites, an agent read 11 without a browser, in about a second or less each.

## Install

lector runs on Linux; it is made and tested on Ubuntu. You need Rust, CMake and Ninja.

```bash
git clone -b cef https://github.com/olivetty/lector.git
cd lector
tools/install.sh
```

It builds lector, downloads Chromium ([CEF](https://github.com/chromiumembedded/cef)), and installs both for your user, with an icon. On
Ubuntu it asks for your password once, for the permission that Chromium's sandbox needs. Run it again to update.

### Two Chromiums

| | Downloaded by the build | Built with `tools/chromium.sh` |
|---|---|---|
| Speed | about 17% under Chrome | as Chrome |
| H.264 and AAC, YouTube's live streams | no | yes |
| What it costs you | nothing | an hour or more, 60 GB of disk, 32 GB of memory |

```bash
tools/chromium.sh ~/chromium
CEF_PATH=~/chromium/cef tools/install.sh
```

H.264 and AAC are patented: build them for yourself, and ask before giving them to others.

## For agents

lector speaks [MCP](https://modelcontextprotocol.io). In Claude Code:

```bash
claude mcp add lector -- ~/.local/bin/lector --mcp
```

| Tool | What it does |
|---|---|
| `read` | Opens an address, or reads the open page. A long page comes as its contents and its beginning; then by section. |
| `find` | The passages of a page that mention some words. |
| `act` | Clicks, types, chooses, presses, scrolls, goes back; answers with what changed. |
| `tabs` | Lists and closes tabs. |
| `screenshot` | A picture of the page. |

**You stay in charge.** An agent has cookies of its own, apart from yours. It can use a tab of yours only after you press the
robot button on that tab, and until you press it again, close the tab or go to another site. The tab shows that an agent
works in it, and the address bar says what it did. It cannot open addresses on your computer or your network, unless it was
started with `--allow-private`.

To see a page as an agent does, press **Agent** in the window, or run `lector --read ADDRESS`.

## Privacy

By itself, lector contacts only:

- EasyList and uBlock Origin, once a day, for the lists of what to block;
- Google's servers for Chromium's updates, which bring the lists of revoked certificates;
- the same servers, once, for a spelling dictionary.

There is no Google account in the browser, and no usage statistics. Reports that sites ask browsers for, word of your clicks
(`<a ping>`) and the shapes of the forms you meet, which Chromium sends to Google, are turned off. `tests/quiet.py` watches
the traffic, to keep it so.

## Keys

| | |
|---|---|
| **Tabs** | `Ctrl` + `T` new, `W` close, `Tab` next, `1`–`9` go to; `Ctrl` + `Shift` + `T` brings one back |
| **Page** | `Ctrl` + `L` address, `R` reload, `F` find, `P` print, `+` `−` `0` size; `Alt` + `←` `→` back and forward |
| **Window** | `F11` full screen, `Ctrl` + `Shift` + `I` DevTools |
| **lector's own** | `Ctrl` + `U` the page as an agent reads it, `F12` memory, processor, tabs awake, load time, what was blocked |

## Limits

- No Widevine: Netflix and Spotify do not play.
- No extensions, no sync, no saved passwords, no history or bookmarks yet.
- No warning of dangerous sites: Google's service for that needs a key that lector has not.
- Chromium does not update itself: new versions come when you build again.
- Linux only, for now.

## More

- [docs/ARCHITECTURE.md](docs/ARCHITECTURE.md): the files, the rules that are easy to break, the tests.
- [docs/JOURNAL.md](docs/JOURNAL.md): what was decided and measured, and what was tried and left.

lector is under the [GNU AGPL 3.0](LICENSE). It stands on [Chromium](https://www.chromium.org) and
[CEF](https://github.com/chromiumembedded/cef). Ads are blocked with [Brave's engine](https://github.com/brave/adblock-rust), the EasyList and
uBlock Origin lists, and uBlock Origin's own scripts (`data/scriptlets.json`, GPL-3.0, by Raymond Hill and contributors).
