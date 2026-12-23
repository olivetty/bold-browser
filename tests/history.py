"""The history and the list under the address, as a person uses them, on a display of its own: python3 tests/history.py [FOLDER FOR PICTURES]"""
import json
import os
import subprocess
import sys
import time

from lector import BIN, Checks, home, site, until

check = Checks()
folder, env = home()
base = site()
host = base.removeprefix("http://")
pictures = sys.argv[1] if len(sys.argv) > 1 else str(folder)
os.makedirs(pictures, exist_ok=True)
number = 200 + os.getpid() % 300
screen = subprocess.Popen(["Xvfb", f":{number}", "-screen", "0", "1200x860x24"], stderr=subprocess.DEVNULL)
env["DISPLAY"] = f":{number}"
log = open(folder / "log", "a")
DAY = 86400
now = int(time.time())
file = folder / "history"


def seed(*visits):
    """A history from before: address, title, days ago, asked for by its address."""
    lines = [json.dumps({"t": int(now - ago * DAY), "u": url, "n": name, **({"a": True} if typed else {})}) for url, name, ago, typed in sorted(visits, key=lambda v: -v[2])]
    file.write_text("\n".join(lines) + "\n")


seed(*[("https://github.com/", "GitHub", d, True) for d in range(1, 20)], *[("https://docs.example/rust/std", "std – Rust documentation", d, False) for d in range(1, 9)],
     ("https://ro.wikipedia.org/wiki/Bucure%C8%99ti", "București – Wikipedia", 30, False), ("https://trust.example/", "Trust centre", 2, False),
     (base + "/other", "Other", 3, False), (base + "/long", "Long", 40, False), ("https://old.example/", "Too old", 400, True),
     ("https://www.google.com/search?q=rust+borrow+checker", "rust borrow checker - Google Search", 1, False))


def start(*args):
    p = subprocess.Popen([BIN, "--password-store=basic", *args], env=env, stdout=log, stderr=log)
    until(lambda: (folder / "lector.sock").exists())
    return p


def session():
    try:
        return json.loads((folder / "session.json").read_text())
    except (OSError, ValueError):
        return {"tabs": [], "front": 0}


def urls():
    return [t["url"].removeprefix(base) for t in session()["tabs"]]


def front():
    kept = session()
    return "".join(t["url"].removeprefix(base) for t in kept["tabs"][kept["front"]:][:1])


def lines():
    return [json.loads(l) for l in file.read_text().splitlines()]


def visited():
    return [l["u"].removeprefix(base) for l in lines() if "t" in l]


def x(*args, wait=0.2):
    subprocess.run(["xdotool", *map(str, args)], env=env, capture_output=True)
    time.sleep(wait)


def key(*keys):
    for k in keys:
        x("key", k)


def typing(text):
    x("type", "--delay", "10", text, wait=0.3)


def picture(name):
    subprocess.run(["import", "-window", "root", f"{pictures}/{name}.png"], env=env)


time.sleep(0.8)
p = start(base + "/tall")
check("the tab opens", until(lambda: urls() == ["/tall"]), session())
check("a page visited is written", until(lambda: "/tall" in visited(), 5), visited())
check("one older than a year is gone from the file", "https://old.example/" not in visited(), visited())
check("only its owner can read it", file.stat().st_mode & 0o77 == 0, oct(file.stat().st_mode))

key("ctrl+t")
picture("new")
typing("rust")
picture("typed")
key("Escape")
key("ctrl+l")
typing("bucuresti")
picture("folded")
key("Escape")

key("ctrl+l")
typing(base + "/other")
key("Return")
check("an address that is typed opens", until(lambda: front() == "/other"), session())
key("ctrl+t", "Return")
check("a new tab and Enter: the tab before", until(lambda: front() == "/other"), session())
key("ctrl+Tab")
check("and the new one is gone", until(lambda: front() == "/tall"), session())
key("ctrl+l")
typing("other")
picture("switch")
key("Down", "Return")
check("an open tab is gone to, not opened again", until(lambda: front() == "/other") and urls().count("/other") == 1, session())

key("ctrl+l")
typing("long")
key("Down", "Return")
check("a page from the history opens", until(lambda: front() == "/long"), session())
picks = lambda: [l for l in lines() if "p" in l]
check("what was chosen is remembered", until(lambda: "long" in [l["p"] for l in picks()]), picks())
key("alt+Left")
until(lambda: front() == "/other")
key("ctrl+l")
typing("long")
key("Down", "Return")
until(lambda: front() == "/long")
key("alt+Left")
until(lambda: front() == "/other")
key("ctrl+l")
typing("long")
picture("learned")
key("Return")
check("chosen twice: Enter alone opens it", until(lambda: front() == "/long"), session())

key("ctrl+l")
typing("github")
picture("completed")
key("Escape")
key("ctrl+l")
typing("youtu")
key("Tab")
typing("rust")
picture("site")
key("Escape", "Escape")

key("ctrl+l")
typing("histo")
picture("command")
key("Down", "Return")
check("a command: the history", until(lambda: front() == "lector:history"), session())
time.sleep(0.5)
picture("history")
typing("rust")
picture("history-found")
# The first of what was found: its button comes with the mouse. The search done before, not the pages.
x("mousemove", 600, 319, wait=0.3)
x("mousemove", 966, 319, wait=0.3)
picture("history-hover")
x("click", 1, wait=0.6)
picture("history-forgot")
check("one page found is forgotten", until(lambda: not any("borrow" in v for v in visited())) and any("docs.example" in v for v in visited()), visited())
key("Escape")
key("ctrl+l")
typing(base + "/form")
key("Return")
check("from the history to a page", until(lambda: front() == "/form") and until(lambda: "/form" in visited()), visited())
key("alt+Left")
check("and back to it", until(lambda: front() == "lector:history"), session())


go = lambda where: (key("ctrl+l"), typing(base + where), key("Return"))
go("/nowhere")
until(lambda: front() == "/nowhere")
time.sleep(2)
check("a page that is not there is not kept", "/nowhere" not in visited(), visited())
key("ctrl+l")
typing(base + "/")
key("Return")
check("an address that is whole is not made longer", until(lambda: front() == "/"), session())
key("ctrl+l")
typing("keep hist")
key("Down", "Return")
until(lambda: session().get("history") is False)
go("/ads")
until(lambda: front() == "/ads")
time.sleep(2)
check("nothing is kept when the person wants it so", "/ads" not in visited(), visited())
key("ctrl+l")
typing("keep hist")
key("Down", "Return")
check("and it is again", until(lambda: session().get("history") is True), session())
key("ctrl+l")
typing("docs.ex")
key("Down", "Down", "shift+Delete")
check("a page is forgotten from the list", until(lambda: not any("docs.example" in v for v in visited())) and any("github" in v for v in visited()), visited())
key("Escape", "ctrl+h")
time.sleep(1)
picture("history-later")
p.terminate()
p.wait(10)
p = start()
check("the history is there after a new start", until(lambda: front() == "lector:history") and "/form" in visited(), session())
time.sleep(1)
picture("again")
own = folder / "profile/Default/History"
check("Chromium keeps no history of its own", not own.exists() or host.encode() not in own.read_bytes())
# By the keyboard: from the search to the last button, twice.
x("key", "Tab"), x("key", "Tab"), x("key", "Tab"), x("key", "Tab")
key("Return", "Return")
check("and all of it is forgotten", until(lambda: not visited()) and not own.exists(), (visited()[:3], own.exists()))
picture("forgotten")
p.terminate()
p.wait(10)
screen.terminate()
check.done()
