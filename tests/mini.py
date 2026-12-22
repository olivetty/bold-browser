"""What plays goes on when the person leaves it, with a card in the corner and an icon in the top bar, in a GNOME of its
own that has nothing of ours. Needs ffmpeg: python3 tests/mini.py [FOLDER FOR PICTURES] [MORE SETTINGS, AS DCONF WRITES THEM]"""
import atexit
import base64
import json
import pathlib
import shutil
import subprocess
import sys
import time

from gnome import Gnome
from lector import BIN, PAGES, ROOT, Checks, home, scratch, site, until

PATH, PLAYER = "/org/mpris/MediaPlayer2", "org.mpris.MediaPlayer2.Player"
CTRL, Q, TAB = 29, 16, 15
SHADOW, GAP = 22, 16

check = Checks()
folder, env = home()
clip = pathlib.Path(scratch("lector-mini-")) / "clip.webm"
subprocess.run(["ffmpeg", "-loglevel", "error", "-f", "lavfi", "-i", "testsrc2=size=640x360:rate=25", "-f", "lavfi", "-i", "sine", "-t", "20",
                "-c:v", "libvpx", "-b:v", "300k", "-c:a", "libopus", str(clip)], check=True)
PLAY = """<title>NAME</title><body style="margin:0"><button style="width:100vw;height:200px" onclick="m.paused ? m.play() : m.pause()">Play</button><TAG id=m loop></TAG><script>
m.src = URL.createObjectURL(new Blob([Uint8Array.from(atob('DATA'), c => c.charCodeAt(0))], { type: 'video/webm' }));
let stops = 0; m.onpause = () => stops++; setInterval(() => { document.title = `NAME ${m.paused ? 'silent' : 'plays'} ${stops}`; }, 200);
m.onvolumechange = () => { history.replaceState(0, '', `#${m.muted ? 'muted' : 'loud'}-${Math.round(m.volume * 100)}`); };</script>"""
for name, tag in ("Film", "video"), ("Song", "audio"):
    PAGES["/" + name.lower()] = PLAY.replace("TAG", tag).replace("NAME", name).replace("DATA", base64.b64encode(clip.read_bytes()).decode())
# A player with YouTube's own functions for its quality, which says in its title what it was told, and what it finds remembered.
PAGES["/tube"] = PLAY.replace("TAG", "video").replace("NAME", "Tube").replace("DATA", base64.b64encode(clip.read_bytes()).decode()).replace("<video id=m loop></video>", "<div id=movie_player><video id=m loop></video></div>").replace("let stops = 0;", """
let wish = 'auto', told = []; localStorage.setItem('yt-player-quality', 'mine');
Object.assign(movie_player, { getPreferredQuality: () => wish, getPlaybackQuality: () => 'hd720', getVolume: () => 100, setVolume() {}, mute() {}, unMute() {},
    setPlaybackQualityRange(from, to) { wish = to; told.push(`${from}-${to}`); localStorage.setItem('yt-player-quality', to); } });
let stops = 0;""").replace("document.title = `Tube ${m.paused ? 'silent' : 'plays'} ${stops}`", "document.title = `Tube ${told} finds ${localStorage.getItem('yt-player-quality')}, has ${Object.entries(localStorage).find(e => e[0] === 'yt-player-quality')?.[1]}`")
PAGES["/opens"] = """<title>Opens</title><button style="width:100vw;height:200px" onclick="open('/other', 'w', 'width=300,height=300')">Open</button>"""
base = site()
PAGES["/frame"] = f"""<title>Frame</title><body style="margin:0"><iframe allow="autoplay" style="border:0;width:100vw;height:400px" src="{base.replace("127.0.0.1", "localhost")}/film"></iframe>"""
session = folder / "session.json"


def keep(*pages, front=0, **more):
    """The tabs that lector will open with."""
    tabs = [{"url": base + p, "title": p} for p in pages]
    session.write_text(json.dumps({"window": [900, 600, False], "tabs": tabs, "front": front, "stats": False, "shields_off": [], **more}))


share = folder / ".local/share"
(share / "applications").mkdir(parents=True)
(share / "applications/lector.desktop").write_text((ROOT / "data/lector.desktop").read_text().replace("@BIN@", BIN))
(share / "icons/hicolor/128x128/apps").mkdir(parents=True)
shutil.copy(ROOT / "data/icon/lector-128.png", share / "icons/hicolor/128x128/apps/lector.png")
extensions, settings = "'ubuntu-appindicators@ubuntu.com'", ""
if len(sys.argv) > 2:
    # The desktop of somebody: their extensions too.
    settings = pathlib.Path(sys.argv[2]).read_text()
    extensions += ", 'ubuntu-dock@ubuntu.com', 'tilingshell@ferrarodomenico.com', 'tiling-assistant@ubuntu.com'"
    shutil.copytree(pathlib.Path.home() / ".local/share/gnome-shell/extensions/tilingshell@ferrarodomenico.com", share / "gnome-shell/extensions/tilingshell@ferrarodomenico.com")
desk = Gnome(folder, env, sys.argv[1] if len(sys.argv) > 1 else str(folder), f"[org/gnome/shell]\nenabled-extensions=[{extensions}]\n{settings}")
desk.eval("Main.overview.hide()")
AREA = desk.eval("(a => [a.x + a.width, a.y + a.height])(Main.layoutManager.getWorkAreaForMonitor(0))")
log = open(folder / "log", "a")


def start(*args):
    p = subprocess.Popen([BIN, "--password-store=basic", *args], env=desk.env, stdout=log, stderr=log)
    atexit.register(p.terminate)
    until(window)
    time.sleep(1.2)
    return p


def shown(name):
    return next((w[1:] for w in desk.windows("w.get_wm_class() ?? ''", "r.x", "r.y", "r.width", "r.height", "w.has_focus()", "w.get_title()") if w[0] == name), None)


def window():
    return shown("lector")


def card():
    """Where the card is, without its shadow, if it is seen: x, y, width, height."""
    now = shown("lector-card")
    return now and [now[0] + SHADOW, now[1] + SHADOW, now[2] - 2 * SHADOW, now[3] - 2 * SHADOW]


def in_corner(now):
    return now and (now[0] + now[2], now[1] + now[3]) == (AREA[0] - GAP, AREA[1] - GAP) and now[2] == 350


def play():
    x, y, w, *_ = window()
    desk.click(x + w // 2, y + 84 + 100)
    return until(lambda: state() == "Playing", 5)


def cross():
    x, y, w, *_ = window()
    desk.click(x + w - 23, y + 19)


def press(name):
    """Clicks a part of the card."""
    x, y, w, h = card()
    keys = {"small": -142, "size": -102, "previous": -54, "play": 0, "next": 54, "volume": 102, "home": 142}
    at = (x + w / 2 + keys[name], y + h - 27) if name in keys else {"art": (x + 40, y + 40), "close": (x + w - 30, y + 28), "bar": (x + w // 2, y + 77)}[name]
    desk.click(*at, rest=0.3)


def moving(large=False):
    """Whether the picture in the card changes, and is one."""
    x, y, *_ = card()
    seen = []
    for i in range(2):
        desk.picture(f"moves{i}")
        cut = subprocess.run(["convert", f"{desk.pictures}/moves{i}.png", "-crop", f"{'318x170' if large else '80x46'}+{x + 18}+{y + 18}", "+repage", "rgb:-"], capture_output=True).stdout
        seen.append(cut)
        time.sleep(0.5)
    return seen[0] != seen[1] and len(set(seen[0])) > 50


def still_art():
    """lector's icon, where the page gives no picture: its orange, which Chromium's logo has not. It does not move."""
    x, y, *_ = card()
    seen = []
    for i in range(2):
        desk.picture("art")
        seen.append(subprocess.run(["convert", f"{desk.pictures}/art.png", "-crop", f"50x46+{x + 18}+{y + 18}", "+repage", "-depth", "8", "rgb:-"], capture_output=True).stdout)
        time.sleep(0.4)
    art = seen[0]
    return seen[0] == seen[1] and sum(r > 220 and 60 < g < 170 and b < 90 for r, g, b in zip(art[::3], art[1::3], art[2::3])) > 40


def still():
    x, y, w, h = card()
    desk.move(x - 200, y)
    time.sleep(0.4)
    desk.picture("one")
    time.sleep(0.4)
    desk.picture("two")
    cut = [subprocess.run(["convert", f"{desk.pictures}/{n}.png", "-crop", f"{w}x{h}+{x}+{y}", "+repage", "rgb:-"], capture_output=True).stdout for n in ("one", "two")]
    return cut[0] == cut[1]


ITEM = "Object.entries(Main.panel.statusArea).filter(([k, v]) => k.startsWith('appindicator') && v.visible).map(([k, v]) => v)[0]"


def icon():
    """The words of the menu of lector's icon in the top bar, if it is there."""
    return desk.eval(f"(i => i ? i.menu._getMenuItems().map(m => m.label?.text ?? '') : null)({ITEM})")


def choose(word):
    """Opens the menu of the icon, and clicks a line of it."""
    x, y = desk.eval(f"(i => [i.get_transformed_position()[0] + i.width / 2, i.get_transformed_position()[1] + i.height / 2])({ITEM})")
    desk.click(x, y)
    line = f"(m => m?.mapped ? [m.get_transformed_position()[0] + 40, m.get_transformed_position()[1] + m.height / 2] : null)({ITEM}.menu._getMenuItems().find(m => m.label?.text === '{word}'))"
    if not until(lambda: desk.eval(line), 3):
        return check(f"the menu has {word}", False, (icon(), desk.eval(f"{ITEM}.menu.isOpen")))
    time.sleep(0.4)
    desk.picture("mini-menu")
    # Straight there: over another part of the top bar, its menu would open instead.
    to = desk.eval(line)
    desk.remote("NotifyPointerMotionRelative", "(dd)", to[0] - x, to[1] - y)
    time.sleep(0.3)
    desk.button(True)
    desk.button(False)
    time.sleep(0.8)


def player(name):
    names = desk.ask("org.freedesktop.DBus", "/org/freedesktop/DBus", "org.freedesktop.DBus", "ListNames")[0]
    own = [n for n in names if n.startswith("org.mpris.MediaPlayer2.chromium")]
    return desk.ask(own[0], PATH, "org.freedesktop.DBus.Properties", "Get", "(ss)", PLAYER, name)[0] if own else None


def state():
    return player("PlaybackStatus")


def titles():
    """As the session has them, which is what the pages said last."""
    time.sleep(1.2)
    return [t["title"] for t in json.loads(session.read_text())["tabs"]]


def loud():
    """What the page last heard of its volume, which it writes in its address."""
    time.sleep(1.2)
    return json.loads(session.read_text())["tabs"][0]["url"].partition("#")[2]


def ended(p):
    return until(lambda: p.poll() is not None, 8)


def others():
    """Another program's window, over lector's."""
    q = subprocess.Popen(["gjs", "-c", "imports.gi.versions.Gtk = '4.0'; const {Gtk, GLib} = imports.gi; Gtk.init(); new Gtk.Window({title: 'Other program', default_width: 500, default_height: 300}).present(); new GLib.MainLoop(null, false).run()"], env=desk.env, stdout=log, stderr=log)
    atexit.register(q.terminate)
    until(lambda: any(w[0] == "Other program" for w in desk.windows("w.get_title()")))
    return q


def minimize():
    desk.eval("global.get_window_actors().forEach(a => a.meta_window.is_override_redirect() || a.meta_window.minimize())")


# The whole window closed.
keep("/film", "/other")
p = start()
check("no icon while nothing plays", icon() is None, icon())
check("a video plays", play(), state())
time.sleep(0.6)
check("no card while the person looks at it", not card(), card())
check("the top bar has an icon, with a menu", until(icon, 3) and icon()[0].startswith("Film") and "Pause" in icon() and "Close lector" in icon(), icon())
cross()
check("closed while it plays: the window goes, the card comes", until(lambda: not window() and card()), (desk.windows("w.get_title()"), card()))
time.sleep(1)
check("in the corner", in_corner(card()), (card(), AREA))
check("with the video in it, moving", moving(), card())
check("and no other window", len(desk.windows("w.get_title()")) == 1, desk.windows("w.get_title()"))
check("without a pause", until(lambda: titles()[0] == "Film plays 0", 3), titles())
desk.picture("mini")
choose("Pause")
check("the menu pauses it", until(lambda: state() == "Paused", 3), (state(), icon()))
check("and the card stays, and is still", card() and still(), card())
choose("Play")
check("the menu plays it on", until(lambda: state() == "Playing", 3), (state(), icon()))
press("play")
check("the card pauses it", until(lambda: state() == "Paused", 3), state())
press("play")
check("and plays it on", until(lambda: state() == "Playing", 3), state())
was = player("Position")
press("next")
check("and goes ten seconds on", until(lambda: abs(player("Position") - was) > 7e6, 2), (was, player("Position")))
press("bar")
check("and to where its bar is pressed", until(lambda: abs(player("Position") - 10e6) < 2.5e6, 2), player("Position"))
small = card()
press("size")
time.sleep(0.8)
large = card()
check("the video grows in the card, which stays in the corner", in_corner(large) and large[3] > small[3] + 100 and moving(True), (small, large))
desk.picture("mini-video")
press("size")
time.sleep(0.5)
check("and goes back beside the title", card() == small and moving(), (small, card()))
press("small")
time.sleep(1)
desk.move(300, 300)
time.sleep(0.3)
desk.picture("mini-small")
now = card()
check("made small: only a square in the corner, with the video", now[2:] == [88, 88] and now[:2] == [AREA[0] - GAP - 88, AREA[1] - GAP - 88] and moving() and state() == "Playing", (state(), now))
check("which is remembered", until(lambda: json.loads(session.read_text())["small"], 3))
desk.click(now[0] + 44, now[1] + 44, rest=0.3)
time.sleep(0.6)
check("a click on it brings the card back", card() == small and moving(), card())
x, y, w, h = card()
desk.move(x + w // 2, y + 30)
for _ in range(4):
    desk.remote("NotifyPointerAxisDiscrete", "(ui)", 0, 1)
time.sleep(0.3)
desk.picture("mini-volume")
check("the wheel over the card makes it softer", until(lambda: loud() == "loud-80", 3), loud())
desk.remote("NotifyPointerAxisDiscrete", "(ui)", 0, -1)
check("and louder", until(lambda: loud() == "loud-85", 3), loud())
press("volume")
check("the speaker silences it, and it plays on", until(lambda: loud() == "muted-85", 3) and state() == "Playing" and card(), (loud(), state(), card()))
time.sleep(6)
check("for as long as it is wanted", state() == "Playing" and card(), (state(), card()))
press("volume")
check("and gives its sound back", until(lambda: loud() == "loud-85", 3), loud())
desk.click(x + 16 + 318 * 0.4, y + 77, rest=0.2)
check("then the bar is for the volume", until(lambda: loud() in ("loud-39", "loud-40", "loud-41"), 3), loud())
time.sleep(2)
desk.click(x + 16 + 318 * 0.2, y + 77, rest=0.2)
check("and soon for the time again", until(lambda: abs(player("Position") - 4e6) < 2.5e6, 2) and loud() in ("loud-39", "loud-40", "loud-41"), (player("Position"), loud()))
press("home")
check("the arrows bring the window back, with the keys", until(lambda: window() and window()[4] and not card()) and state() == "Playing", (state(), window(), card()))
cross()
until(lambda: not window() and card())
subprocess.run([BIN], env=desk.env, stdout=log, stderr=log)
check("opened again: the window, and no card", until(lambda: window() and not card()) and state() == "Playing", (state(), desk.windows("w.get_title()")))
time.sleep(0.5)
cross()
until(lambda: not window() and card())
time.sleep(0.5)
press("close")
check("the card's cross ends lector", ended(p), p.poll())
check("and the desktop is empty", until(lambda: icon() is None and not card(), 5), (icon(), card()))
check("the tabs are kept", len(titles()) == 2, titles())

# Another tab, another program, a minimized window.
keep("/film", "/other")
p = start()
play()
desk.keys(CTRL, TAB)
check("another tab in front: the card", until(card) and window(), desk.windows("w.get_title()"))
check("the keys stay with the window", window()[4], desk.windows("w.get_title()", "w.has_focus()"))
desk.keys(CTRL, TAB)
check("back in the tab: no card", until(lambda: not card()) and state() == "Playing", state())
desk.keys(CTRL, TAB)
until(card)
minimize()
time.sleep(0.8)
press("art")
check("its picture goes back to the page, from a minimized window too", until(lambda: not card()) and until(lambda: desk.windows("w.get_title().startsWith('Film')", "w.has_focus()", "w.minimized") == [[True, True, False]]), desk.windows("w.get_title()", "w.has_focus()", "w.minimized"))
time.sleep(0.5)
q = others()
check("another program in front: the card", until(card), desk.windows("w.get_title()", "w.has_focus()"))
time.sleep(0.5)
desk.picture("mini-over")
check("over it, and without its keys", desk.windows("w.get_title()", "w.has_focus()")[-1][0] == "lector-card" and ["Other program", True] in desk.windows("w.get_title()", "w.has_focus()"), desk.windows("w.get_title()", "w.has_focus()"))
press("home")
check("the arrows bring lector over the other program", until(lambda: window()[4] and not card()) and state() == "Playing", (state(), desk.windows("w.get_title()", "w.has_focus()")))
desk.eval("global.get_window_actors().find(a => a.meta_window.get_title() === 'Other program').meta_window.activate(0)")
until(card)
q.terminate()
check("lector in front again: no card", until(lambda: not card()), desk.windows("w.get_title()", "w.has_focus()"))
minimize()
check("minimized: the card", until(card), desk.windows("w.get_title()", "w.minimized"))
choose("Film plays 0")
check("the title in the menu brings the page back", until(lambda: window() and window()[4] and not card()), desk.windows("w.get_title()", "w.has_focus()"))
desk.keys(CTRL, TAB)
until(card)
time.sleep(0.5)
press("close")
check("its cross stops it, and lector stays", until(lambda: state() != "Playing" and not card() and window(), 5), (state(), card()))
desk.keys(CTRL, TAB)
time.sleep(1.5)
play()
desk.keys(CTRL, Q)
check("Ctrl+Q ends it, whatever plays", ended(p), p.poll())

# A video in a frame from another site.
keep("/frame")
p = start()
play()
cross()
check("a video in another site's frame goes on", until(lambda: not window() and card()) and state() == "Playing", (state(), desk.windows("w.get_title()")))
time.sleep(1)
check("and is seen", moving(), card())
choose("Close lector")
check("the menu ends lector", ended(p), p.poll())

# As large a video as the card needs, where the site lets it be chosen.
keep("/tube", "/other")
p = start()
play()
desk.keys(CTRL, TAB)
until(card)
time.sleep(5)
check("a video stays as it is at first", titles()[0] == "Tube finds mine, has mine", titles())
time.sleep(4)
check("then a smaller one is asked for, and only the page finds that remembered", titles()[0] == "Tube tiny-large finds large, has mine", titles())
desk.keys(CTRL, TAB)
until(lambda: not card())
check("and back in the page all is as it was", until(lambda: titles()[0] == "Tube tiny-large,auto-auto finds mine, has mine", 5), titles())
p.terminate()
ended(p)

# Sound without a picture.
keep("/song")
p = start()
play()
cross()
check("sound alone goes on, with the card", until(lambda: not window() and card()) and state() == "Playing", (state(), desk.windows("w.get_title()")))
time.sleep(0.6)
desk.picture("mini-song")
check("with lector's icon where the page gives no picture", still_art())
subprocess.run([BIN, "--close"], env=desk.env, stdout=log, stderr=log)
check("and ends with lector --close", ended(p), p.poll())

# Nothing that plays, and the person's choice.
keep("/film", "/other")
p = start()
cross()
check("closed while nothing plays: ended", ended(p), p.poll())
keep("/film", "/other", mini=False)
p = start()
play()
cross()
check("turned off: closing the window ends it", ended(p), p.poll())

# A page's own windows.
keep("/opens")
p = start()
x, y, w, *_ = window()
desk.click(x + w // 2, y + 84 + 100)
check("a window of the page has lector's name and its own title", until(lambda: len(desk.windows("w.get_title()")) == 2) and all(n == "lector" for n, _ in desk.windows("w.get_wm_class()", "w.get_title()")), desk.windows("w.get_wm_class()", "w.get_title()"))
p.terminate()
check.done()
