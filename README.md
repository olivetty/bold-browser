<div align="center">

<img src="data/icon/bold-256.png" width="128" alt="Bold's icon">

# The Bold Browser

**A light browser on Chromium, for you and your AI agents.**

Tabs that sleep. No ads. No statistics, no account.<br>
And for agents, the web as Markdown.

[Install](#install) · [For agents](#for-agents) · [Privacy](#privacy) · [Keys](#keys) · [Limits](#limits) · [How it is built](docs/ARCHITECTURE.md)

</div>

---

## Why

- **Light.** Only the tab in front runs. A tab you leave goes to sleep at once, and comes back where it was; one that
  plays sound, or holds text you have not sent, stays awake.
- **Plays on.** Close or minimize the window while something plays, go to another tab or another program: it plays on, in a
  small card in the corner, with the video in it, and an icon with a menu in the top bar.
- **Finds it again.** Type a few letters: the tab that is open, the page you were on last week, a command. What you choose, it
  learns. All of it stays on your computer.
- **Quiet.** Ads and trackers are blocked, YouTube's video ads too. The browser itself sends no statistics and has no account.
- **Fast.** With our own build of Chromium, as fast as Chrome.
- **Made for agents too.** An agent gets a page as Markdown, in few tokens, and most often without running a browser at
  all. When a page needs one, the agent clicks and types in it as a person would, and you see what it does.

## In numbers

Measured on one Linux computer, in December 2026, with empty profiles. The [journal](docs/JOURNAL.md) says how.

| | Bold | Chrome 159 | Brave |
|---|---|---|---|
| Speedometer 3.1, higher is better (three runs) | **43.6 – 45.1** | 44.5 – 45.3 | – |
| Memory on YouTube's home page, after a minute (one run) | **352 MB** | 414 MB | 432 MB |

Of 15 well-known sites, an agent read 11 without a browser, in about a second or less each.

## Install

Bold runs on Linux: Ubuntu 22.04 and newer, and what is made from it, on 64-bit Intel and AMD computers.

1. Download `bold.deb` from [the latest release](https://github.com/olivetty/bold-browser/releases/latest).
2. Open it, or run `sudo apt install ./bold.deb`.

That is once. After that Bold updates itself: it downloads a new version while you work, only the files that have changed,
and a green **Update** button starts it, with your tabs as they were. If you do not press it, the next start does. A new version
that fails to start is given up at once, and the one before it opens in its place.

To remove it: `sudo apt remove bold-browser`, and the folder `~/.local/lib/bold`, where updates come. Your profile is in
`~/.local/share/bold`.

Its name was lector until December 2026. An installed lector does not become Bold by itself: install this package, which takes its
place, and the first start brings your tabs, history and sign-ins along.

### Build it yourself

You need Rust, CMake and Ninja.

```bash
git clone https://github.com/olivetty/bold-browser.git
cd bold-browser
tools/install.sh
```

It builds Bold, downloads Chromium ([CEF](https://github.com/chromiumembedded/cef)), and installs both for your user, with an icon. On
Ubuntu it asks for your password once, for the permission that Chromium's sandbox needs. On a Mac it puts Bold in Applications, for this Mac only.
Run it again after a change: a Bold that is open shows **Update**.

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

The package has the second one. H.264 and AAC are patented: before you give a build of your own to others, look at what
their licences ask.

## One field for everything

`Ctrl` + `T` or `Ctrl` + `L`, and type. `Enter` does what the first row says.

| | |
|---|---|
| Nothing typed | your last tabs, then the sites you use most. `Ctrl` + `T`, `Enter` goes back to the tab before |
| Part of a name or an address | open tabs, to switch to instead of opening twice, and pages from your history. With or without accents |
| The same letters, the same choice, twice | from then on `Enter` alone goes there |
| `youtube`, `Tab`, words | searches in that site; so do Wikipedia, GitHub, Reddit, Maps, eMAG, OLX and others |
| A command: `history`, `print`, `zoom`… | does it |

Arrows move, `Alt` + `Enter` opens in a new tab, `Ctrl` + `Enter` behind, `Shift` + `Delete` forgets the row.

`Ctrl` + `H` opens the history: by days, with search. Forget a page, a site, what you found, the last hour or everything, or
turn it off. It is kept for a year.

## What plays, in the corner

Leave a page that plays aloud, for another tab, another program, or by minimizing or closing the window, and a card comes in
the corner of the screen: the video, small and playing, or the picture of the song; the title, the time, and the buttons. It is there on
any site, and always in the same place.

| | |
|---|---|
| Small square | only a small square with the picture, when you just listen. A click on it brings the card back |
| Screen | the video larger, in the card, and small again |
| Back, play, forward | the song before and after, or ten seconds where a site has none |
| Speaker | silence, and sound again; with the mouse over it, the bar is the volume. The wheel anywhere over the card does the same |
| Arrows, or the picture | back to the page that plays |
| Cross, under the mouse | stop |

The icon in the top bar has a menu: what plays, pause, the next one, close. On GNOME it needs the extension for such icons,
which Ubuntu has.

With the window closed, Bold ends when you close the card, or after five minutes of silence. `Ctrl` + `Q` and `bold --close` end it whatever
plays, and so does closing the window once you turn off *Keep playing when I leave*, with a right click on the toolbar.

Tried on GNOME 50, with nothing to install or to turn on. The card needs X11 or XWayland, which nearly every desktop has. On a Mac it needs nothing; the icon in the
menu bar for what plays is the system's own there.

## For agents

Bold speaks [MCP](https://modelcontextprotocol.io). In Claude Code:

```bash
claude mcp add bold -- bold --mcp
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

To see a page as an agent does, press **Agent** in the window, or run `bold --read ADDRESS`.

## Privacy

By itself, Bold contacts only:

- EasyList and uBlock Origin, once a day, for the lists of what to block;
- Google's servers for Chromium's updates, which bring the lists of revoked certificates;
- the same servers, once, for a spelling dictionary;
- GitHub, a few times a day, for a new version of Bold. It is taken only if it is signed with our key.

There is no Google account in the browser, and no usage statistics. Reports that sites ask browsers for, word of your clicks
(`<a ping>`) and the shapes of the forms you meet, which Chromium sends to Google, are turned off. `tests/quiet.py` watches
the traffic, to keep it so.

The history is a file in your profile that only you can read, and goes nowhere. What you type leaves only when you press `Enter`, unless you
turn on *Search suggestions* (type that in the address field): then Google gets the words as you type them, without your cookies, and
never what looks like an address, an e-mail or a number.

## Keys

| | |
|---|---|
| **Tabs** | `Ctrl` + `T` new, `W` close, `Tab` next, `1`–`9` go to; `Ctrl` + `Shift` + `T` brings one back |
| **Page** | `Ctrl` + `L` address, `R` reload, `F` find, `P` print, `+` `−` `0` size; `Alt` + `←` `→` back and forward |
| **History** | `Ctrl` + `H` |
| **Window** | `F11` full screen, `Ctrl` + `Shift` + `I` DevTools |
| **Bold's own** | `Ctrl` + `U` the page as an agent reads it, `F12` memory, processor, tabs awake, load time, what was blocked |

On a Mac the keys are with `Cmd`, and its menu lists them: `Cmd` + `[` `]` back and forward, `Cmd` + `Y` the history.

## Limits

- No Widevine: Netflix and Spotify do not play.
- No extensions, no sync, no saved passwords or bookmarks yet.
- No warning of dangerous sites: Google's service for that needs a key that Bold has not.
- Linux only, for now. A Mac version is begun: it opens pages, with a menu and the keys of a Mac and the card, and links from other programs; it has no updates and no H.264 yet.

## More

- [docs/ARCHITECTURE.md](docs/ARCHITECTURE.md): the files, the rules that are easy to break, the tests.
- [docs/JOURNAL.md](docs/JOURNAL.md): what was decided and measured, and what was tried and left.

Bold is under the [GNU AGPL 3.0](LICENSE). It stands on [Chromium](https://www.chromium.org) and
[CEF](https://github.com/chromiumembedded/cef). Ads are blocked with [Brave's engine](https://github.com/brave/adblock-rust), the EasyList and
uBlock Origin lists, and uBlock Origin's own scripts (`data/scriptlets.json`, GPL-3.0, by Raymond Hill and contributors).
