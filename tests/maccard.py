"""The card for what plays, on a Mac, unseen and without a sound (pressed.py). Needs ffmpeg: python3 tests/maccard.py [FOLDER FOR PICTURES]"""
import atexit
import base64
import pathlib
import subprocess
import sys
import time

from lector import PAGES, Checks, home, running, site, until
from pressed import Pressed, end

check = Checks()
folder, env = home()
atexit.register(end, folder)
pictures = pathlib.Path(sys.argv[1] if len(sys.argv) > 1 else folder)
clip = folder / "clip.webm"
subprocess.run(["ffmpeg", "-nostdin", "-loglevel", "error", "-f", "lavfi", "-i", "testsrc2=size=320x180:rate=15", "-f", "lavfi", "-i", "anullsrc", "-t", "60",
                "-c:v", "libvpx", "-deadline", "realtime", "-cpu-used", "8", "-b:v", "200k", "-c:a", "libopus", str(clip)], check=True)
PAGES["/film"] = """<title>Film</title><video id=m loop autoplay></video><script>
m.src = URL.createObjectURL(new Blob([Uint8Array.from(atob('DATA'), c => c.charCodeAt(0))], { type: 'video/webm' }));
let said = ''; navigator.mediaSession.metadata = new MediaMetadata({ title: 'A film with a title that is too long for its place', artist: 'Somebody' });
navigator.mediaSession.setActionHandler('nexttrack', () => said = 'next');
setInterval(() => { document.title = `Film ${m.paused ? 'silent' : 'plays'} ${m.muted ? 'muted' : 'loud'} ${Math.floor(m.currentTime / 10)} ${said}`; }, 100);</script>""".replace("DATA", base64.b64encode(clip.read_bytes()).decode())

m = Pressed(folder, env, site(), "--autoplay-policy=no-user-gesture-required")
m.go("/film")
check("it plays", until(lambda: "plays" in m.windows()[0], 8), m.windows())
card = m.card()


def seen():
    return card.windows() != [""]


def press(name, rest=0.4):
    """Clicks a part of the card."""
    w, h, *_ = map(float, card.say("place").split())
    keys = {"small": -142, "size": -102, "previous": -54, "play": 0, "next": 54, "volume": 102, "home": 142}
    x, y = (w / 2 + keys[name], h - 27) if name in keys else {"art": (40, 40), "close": (w - 30, 28), "bar": (w / 2, 77)}[name]
    card.say(f"click {x} {y}")
    time.sleep(rest)


def says(what, seconds=4):
    """The page tells in its title how it is; a hidden window has it still."""
    return until(lambda: what in m.say("title"), seconds)


time.sleep(1)
check("no card while the person is there", not seen())
m.say("leave")
check("it comes when they go to another program", until(seen, 4))
time.sleep(2)
check("in the corner", card.say("place") == "350 154 16 16", card.say("place"))
card.say(f"photo {pictures / 'card.png'}")
press("play")
check("pause", says("silent"), m.say("title"))
press("play")
check("play", says("plays"), m.say("title"))
press("next")
check("the page's own next", says("next"), m.say("title"))
press("volume")
check("silence", says("muted"), m.say("title"))
press("volume")
check("sound", says("loud"), m.say("title"))
# On the way from the speaker, and for a moment more, the bar is the volume's.
card.say("move 200 5")
time.sleep(1.8)
press("bar")
check("the bar takes it to the middle", says(" 3 "), m.say("title"))
press("size", 1.5)
card.say(f"photo {pictures / 'card-large.png'}")
check("a larger video", float(card.say("place").split()[1]) > 250, card.say("place"))
press("size")
press("small", 1)
check("a small square", card.say("place") == "88 88 16 16", card.say("place"))
card.say(f"photo {pictures / 'card-small.png'}")
card.say("click 44 44")
check("and back", until(lambda: card.say("place") == "350 154 16 16", 4), card.say("place"))

press("home")
check("home: to the page, without the card", until(lambda: not seen(), 4) and m.windows() != [""], (card.windows(), m.windows()))

m.say("close")
check("closed while it plays, the window hides", until(lambda: m.windows() == [""], 6), m.windows())
check("and the card is there", until(seen, 4))
check("with the icon in the Dock", m.say("dock").startswith("icon"), m.say("dock"))
m.say("reopen")
check("which brings the window back", until(lambda: "plays" in m.windows()[0], 5), m.windows())
check("without the card", until(lambda: not seen(), 4))

m.say("close")
until(seen, 6)
press("close")
check("the card's cross ends it all", until(lambda: m.p.poll() is not None, 10) is not None, m.p.poll())
check("with nothing left behind", until(lambda: not running(folder), 5), running(folder))
check.done()
