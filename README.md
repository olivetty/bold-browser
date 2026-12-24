<a href="https://boldbrowser.net"><img src="docs/img/hero.webp" alt="The Bold Browser: a light browser for you and your agents. Below, its window: a few letters typed in the address field offer to switch to an open tab."></a>

# The Bold Browser

Built on Chromium. The tabs you leave go to sleep, ads are blocked, and an AI agent gets pages as plain Markdown. Free and open source.

<a href="https://github.com/olivetty/bold-browser/releases/download/mac-aarch64/The.Bold.Browser.zip"><img src="docs/img/download.webp" height="52" alt="Download for Mac"></a>

For Macs with Apple silicon: [the first start needs a few steps](#install). Linux comes next.

**[boldbrowser.net](https://boldbrowser.net)** · [For agents](#what-you-see-and-what-your-agent-reads) · [Privacy](#no-account-no-statistics) · [Limits](#what-it-does-not-do-yet) · [Install](#install) · [Keys](#keys)

## Only the tab in front runs

Leave a tab and it goes to sleep at once. Come back and it is where you left it. A tab that plays sound, or holds text you have not
sent, stays awake.

| | Bold | Chrome | Brave |
|---|---|---|---|
| Memory with 10 sites open, a minute later | **748 MB** | 1270 MB | 1330 MB |
| Memory with 30 sites open, a minute later | **644 MB** | 2593 MB | 2412 MB |
| Speedometer 3.1, higher is better | 53.9 | 54.3 | 52.1 |

The others keep all the sites awake and Bold lets them sleep: that is most of the difference. [How it was measured](#how-it-was-measured).

## What you see, and what your agent reads

<img src="docs/img/agents.webp" alt="The same page twice. On the left as a person sees it, with its menu and footer; on the right as an agent reads it, only the text, as Markdown.">

An agent has no use for menus, footers and scripts. Bold gives it the words and the links, most often without running a browser at
all: of 15 well-known sites, 11 were read so, in about a second or less each. When reading is not enough, the agent clicks and types as a person would,
and you watch it work in the tab.

Bold speaks [MCP](https://modelcontextprotocol.io). In Claude Code, on a Mac:

```bash
claude mcp add bold -- "/Applications/The Bold Browser.app/Contents/MacOS/bold" --mcp
```

On Linux the program is `bold`: `claude mcp add bold -- bold --mcp`.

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

## Close the window. It plays on.

<img src="site/img/card.webp" width="420" align="right" alt="The card in the corner: the picture of a song, its name, the time, and buttons to go back, pause, go forward and change the volume.">

Leave a page that plays, for another tab, another program or none, and a small card takes its place in the corner of the screen. A song
shows its picture; a video keeps moving. It is there on any site, and always in the same place.

<br clear="both">

<details>
<summary><b>The card's buttons, and when Bold ends</b></summary>

| | |
|---|---|
| Small square | only a small square with the picture, when you just listen. A click on it brings the card back |
| Screen | the video larger, in the card, and small again |
| Back, play, forward | the song before and after, or ten seconds where a site has none |
| Speaker | silence, and sound again; with the mouse over it, the bar is the volume. The wheel anywhere over the card does the same |
| Arrows, or the picture | back to the page that plays |
| Cross, under the mouse | stop |

On Linux an icon in the top bar has a menu: what plays, pause, the next one, close. On GNOME it needs the extension for such icons,
which Ubuntu has. On a Mac the icon in the menu bar for what plays is the system's own.

With the window closed, Bold ends when you close the card, or after five minutes of silence. `Ctrl` + `Q` and `bold --close` end it whatever
plays, and so does closing the window once you turn off *Keep playing when I leave*, with a right click on the toolbar.

Tried on GNOME 50, with nothing to install or to turn on. The card needs X11 or XWayland there, which nearly every desktop has. On a Mac it needs nothing.

</details>

## One field for everything

`Ctrl` + `T` or `Ctrl` + `L`, and type; on a Mac, `Cmd`. `Enter` does what the first row says.

| | |
|---|---|
| Nothing typed | your last tabs, then the sites you use most. `Ctrl` + `T`, `Enter` goes back to the tab before |
| Part of a name or an address | open tabs, to switch to instead of opening twice, and pages from your history. With or without accents |
| The same letters, the same choice, twice | from then on `Enter` alone goes there |
| `youtube`, `Tab`, words | searches in that site; so do Wikipedia, GitHub, Reddit, Maps, eMAG, OLX and others |
| A command: `history`, `print`, `zoom`… | does it |

Arrows move, `Alt` + `Enter` opens in a new tab, `Ctrl` + `Enter` behind, `Shift` + `Delete` forgets the row.

`Ctrl` + `H` opens the history, `Cmd` + `Y` on a Mac: by days, with search. Forget a page, a site, what you found, the last hour or everything, or
turn it off. It is kept for a year.

## No account, no statistics

By itself, Bold contacts only:

- EasyList and uBlock Origin, once a day, for the lists of what to block;
- Google's servers for Chromium's updates, which bring the lists of revoked certificates;
- the same servers, once, for a spelling dictionary;
- GitHub, a few times a day, for a new version of Bold. It is taken only if it is signed with our key.

There is no Google account in the browser. Reports that sites ask browsers for, word of your clicks
(`<a ping>`) and the shapes of the forms you meet, which Chromium sends to Google, are turned off. `tests/quiet.py` watches
the traffic, to keep it so.

The history is a file in your profile that only you can read, and goes nowhere. What you type leaves only when you press `Enter`, unless you
turn on *Search suggestions* (type that in the address field): then Google gets the words as you type them, without your cookies, and
never what looks like an address, an e-mail or a number.

## What it does not do yet

- **No saved passwords,** bookmarks or sync.
- **No extensions.** Ads are blocked without one, YouTube's video ads too.
- **No Netflix or Spotify,** which need Widevine, a licensed part that Bold has not.
- **No warning of dangerous sites:** Google's service for that needs a key that Bold has not.
- **No H.264 video on a Mac,** which some sites and live streams need.

## Install

### Mac

For Macs with Apple silicon, 171 MB. Tried on macOS 26. Apple does not know us yet, so macOS stops the first start:

1. [Download it](https://github.com/olivetty/bold-browser/releases/download/mac-aarch64/The.Bold.Browser.zip), open the zip and move The Bold Browser to Applications.
2. Open it once. macOS says that it could not check it.
3. Go to System Settings, Privacy & Security, and choose Open Anyway.
4. macOS asks for your Mac's password, for the key that keeps your cookies. It asks again after an update.

### Linux

Bold began on Linux, under the name lector, for Ubuntu 22.04 and newer on 64-bit Intel and AMD computers. The package with the new name is not ready yet: until then,
build it yourself, as below.

The package will take lector's place, and its first start brings your tabs, history and sign-ins along. To remove it: `sudo apt remove bold-browser`, and the folder
`~/.local/lib/bold`, where updates come. Your profile is in `~/.local/share/bold`.

### Updates

Bold updates itself: it downloads a new version while you work, only the files that have changed,
and a lime **Update** button starts it, with your tabs as they were. If you do not press it, the next start does. A new version
that fails to start is given up at once, and the one before it opens in its place.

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

## Keys

| | |
|---|---|
| **Tabs** | `Ctrl` + `T` new, `W` close, `Tab` next, `1`–`9` go to; `Ctrl` + `Shift` + `T` brings one back |
| **Page** | `Ctrl` + `L` address, `R` reload, `F` find, `P` print, `+` `−` `0` size; `Alt` + `←` `→` back and forward |
| **History** | `Ctrl` + `H` |
| **Window** | `F11` full screen, `Ctrl` + `Shift` + `I` DevTools |
| **Bold's own** | `Ctrl` + `U` the page as an agent reads it, `F12` memory, processor, tabs awake, load time, what was blocked |

On a Mac the keys are with `Cmd`, and its menu lists them: `Cmd` + `[` `]` back and forward, `Cmd` + `Y` the history.

## How it was measured

On one Linux desktop (Intel Core Ultra 7, NVIDIA graphics), in December 2026: Bold 0.3.1, then called lector, with our own build of Chromium 158; Chrome 159; Brave 159.
Each ran alone, with an empty profile, on a 1920 by 1080 screen of its own. Speedometer is the mean of three runs of 20 iterations, memory the mean of two runs, on real
sites. None of it was measured on a Mac.

## License

Bold is under the [GNU AGPL 3.0](LICENSE). It stands on [Chromium](https://www.chromium.org) and
[CEF](https://github.com/chromiumembedded/cef). Ads are blocked with [Brave's engine](https://github.com/brave/adblock-rust), the EasyList and
uBlock Origin lists, and uBlock Origin's own scripts (`data/scriptlets.json`, GPL-3.0, by Raymond Hill and contributors).
