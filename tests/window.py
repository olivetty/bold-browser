"""The window, as a person uses it, on a display of its own (Xvfb, xdotool, ImageMagick): python3 tests/window.py [FOLDER FOR PICTURES]"""
import json
import os
import re
import subprocess
import sys
import time

from lector import BIN, Agent, Checks, home, running, site, until

check = Checks()
folder, env = home()
base = site()
pictures = sys.argv[1] if len(sys.argv) > 1 else str(folder)
os.makedirs(pictures, exist_ok=True)
number = 200 + os.getpid() % 300
screen = subprocess.Popen(["Xvfb", f":{number}", "-screen", "0", "1200x860x24"], stderr=subprocess.DEVNULL)
time.sleep(0.8)
env["DISPLAY"] = f":{number}"
log = open(folder / "log", "a")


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


def titles():
    return [t["title"] for t in session()["tabs"]]


def x(*args, wait=0.3):
    out = subprocess.run(["xdotool", *map(str, args)], env=env, capture_output=True, text=True).stdout
    time.sleep(wait)
    return out


def key(*keys):
    for k in keys:
        x("key", k)


def picture(name):
    path = f"{pictures}/{name}.png"
    subprocess.run(["import", "-window", "root", path], env=env)
    return path


def differ(a, b):
    out = subprocess.run(["compare", "-metric", "AE", a, b, "null:"], capture_output=True, text=True).stderr
    return float(re.split(r"[ (]", out.strip())[0])


def go(where):
    key("ctrl+l")
    x("type", "--delay", "8", base + where)
    key("Return")


def title():
    window = x("search", "--class", "lector", wait=0).split()
    return " ".join(x("getwindowname", w, wait=0) for w in window)


p = start(base + "/tall")
check("opens an address", until(lambda: titles() == ["Tall"]), session())
w = x("search", "--name", "lector").split()
x("windowfocus", w[0]) if w else None
check("its name and class", "Tall – lector" in title(), title())
x("mousemove", 600, 500, "click", 1)
picture("page")
key("End")
time.sleep(0.5)
low = picture("low")

key("ctrl+t")
x("type", "--delay", "8", base + "/other")
key("Return")
check("a new tab takes what is typed", until(lambda: titles() == ["Tall", "Other"]), session())
picture("two")
key("ctrl+1")
time.sleep(1.5)
check("a tab comes back where it was", differ(low, picture("back")) < 25000, differ(low, picture("back")))
key("ctrl+Tab")
check("next tab", until(lambda: session()["front"] == 1), session())
go("/long")
check("goes in the same tab", until(lambda: urls() == ["/tall", "/long"]), session())
key("alt+Left")
check("back", until(lambda: urls() == ["/tall", "/other"]), session())
key("alt+Right")
check("forward", until(lambda: urls() == ["/tall", "/long"]), session())
key("ctrl+1", "ctrl+2")
time.sleep(1)
key("alt+Left")
check("back past a sleep", until(lambda: urls() == ["/tall", "/other"]), session())

born = lambda: next((t for t in titles() if t.startswith("Born ")), "")
go("/born")
until(born)
first = born()
go("/other")
until(lambda: not born())
key("alt+Left")
check("back at once finds the page as it was", until(born) and born() == first, (first, titles()))
key("alt+Right")
until(lambda: not born())
time.sleep(22)
key("alt+Left")
check("a page left is not kept for long", until(born) and born() != first, (first, titles()))

go("/")
until(lambda: "Home" in titles())
x("mousemove", 60, 250, wait=0.1)
picture("home")
key("ctrl+u")
time.sleep(1.5)
agent = picture("agent")
check("the Agent view", until(lambda: session()["tabs"][1]["reader"]) and differ(picture("home2"), f"{pictures}/home.png") > 1000)
key("ctrl+u")
time.sleep(1)
check("and the page again", until(lambda: not session()["tabs"][1]["reader"]) and differ(picture("home3"), f"{pictures}/home.png") < 25000, differ(f"{pictures}/home3.png", f"{pictures}/home.png"))

# By its number: xdotool holds Alt with the name "F12".
F12 = 96
key(F12)
time.sleep(3)
check("the measurements", until(lambda: session().get("stats") is True) and differ(picture("stats"), f"{pictures}/home.png") > 25000)
key(F12)
time.sleep(0.8)
check("and without them", until(lambda: session().get("stats") is False) and differ(picture("home4"), f"{pictures}/home.png") < 25000, differ(f"{pictures}/home4.png", f"{pictures}/home.png"))

key("ctrl+f")
x("type", "words")
time.sleep(0.5)
picture("find")
key("Escape")
key("ctrl+w")
check("closes a tab", until(lambda: urls() == ["/tall"]), session())
key("ctrl+shift+t")
check("and brings it back", until(lambda: urls() == ["/tall", "/"]), session())

# Text not sent keeps its tab awake.
go("/typed")
until(lambda: "Typed" in titles())
time.sleep(0.5)
x("mousemove", 200, 160, "click", 1)
x("type", "--delay", "8", "not sent yet")
time.sleep(0.4)
typed = picture("typed")
key("ctrl+1")
time.sleep(2)
key("ctrl+2")
time.sleep(1)
check("typed text is kept", differ(typed, picture("typed2")) < 8000, differ(typed, f"{pictures}/typed2.png"))

# A second lector hands its address over.
subprocess.run([BIN, base + "/form"], env=env, timeout=10)
check("one lector", until(lambda: "/form" in urls()), session())

# An agent uses only the tab that the person shares.
a = Agent(env, "--allow-private")
check("no tab is shared by itself", a.call("tabs") == "No tabs are open.", a.call("tabs"))
check("nor can be guessed", a.call("read", tab="u3").startswith("!"))
x("mousemove", 1105, 62, "click", 1)
shared = until(lambda: a.call("tabs").startswith("u") and a.call("tabs"))
check("a shared tab", shared and "(the person's): Form" in shared, a.call("tabs"))
if shared:
    tab = shared.split()[0]
    r = a.call("read", tab=tab)
    check("the agent reads it", "# Order" in r, r)
    field = re.search(r'\[text "Your name"\]\[(F\d+)\]', r)
    s = a.call("act", do="type", target=field.group(1) if field else "F1", text="Ion", tab=tab)
    check("and types in it", '= "Ion"' in s, s)
    picture("shared")
    until(lambda: a.call("tabs").startswith("u"))
    time.sleep(4)
    calm = picture("calm")
    a.call("act", do="press", text="Tab", tab=tab)
    check("the person sees the agent at work", differ(calm, picture("busy")) > 300, differ(calm, f"{pictures}/busy.png"))
    go("/busy")
    until(lambda: "Busy" in titles())
    a.call("act", do="click", target=re.search(r"\[Picture button\]\[(B\d+)\]", a.call("read", tab=tab) + "[Picture button][B0]").group(1), tab=tab)
    check("what plays", until(lambda: re.search(r"\[audio: playing, \d:\d\d of 1:30, muted\]", a.call("read", tab=tab)), 5), a.call("read", tab=tab))
    x("mousemove", 1105, 62, "click", 1)
    check("until the person stops", until(lambda: a.call("read", tab=tab).startswith("!")), a.call("read", tab=tab))
a.end()

key(F12)
key("ctrl+q")
check("closes", until(lambda: p.poll() is not None), p.poll())
check("and well", p.poll() == 0, p.poll())
before = urls()
p = start()
check("the tabs come back", until(lambda: "lector" in title()) and urls() == before and len(before) == 3, (before, urls()))
time.sleep(1.5)
check("so do the measurements", session().get("stats") is True)
picture("restored")
key("ctrl+q")
check("closes again", until(lambda: p.poll() is not None), p.poll())

# The icon pressed twice: one window, with both pages, and no error.
two = [subprocess.Popen([BIN, "--password-store=basic", base + page], env=env, stdout=log, stderr=log) for page in ("/long", "/other")]
check("two at once", until(lambda: {"/long", "/other"} <= set(urls())), urls())
check("one stays", until(lambda: sum(t.poll() is None for t in two) == 1) and sum(t.returncode or 0 for t in two) == 0, [t.poll() for t in two])
key("ctrl+q")
check("and nothing is left", until(lambda: not running(folder)), running(folder))
screen.terminate()
# Left out: what Chromium says when the second start hands over, without a GPU when a page closes as it starts to draw, and
# to its own developers about a list of theirs.
usual = ["Opening in existing browser session", "kTransientFailure", "Hash Manager Error", "to kAtomsToCache"]
said = [l for l in (folder / "log").read_text().splitlines() if l.strip() and not any(u in l for u in usual)]
check("quiet log", not said, "\n".join(said[:12]))
check.done()
