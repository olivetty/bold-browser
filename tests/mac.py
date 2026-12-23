"""The window on a Mac: its menu and its keys, given from the inside (press.m): python3 tests/mac.py [FOLDER FOR PICTURES]"""
import json
import os
import pathlib
import socket
import subprocess
import sys
import time
import urllib.parse

from lector import BIN, PAGES, Checks, home, running, site, until

# What the page is asked shows in its title. Nothing is really copied: the clipboard is the person's.
PAGES["/edit"] = """<title>Edit</title><textarea id=t autofocus>some words</textarea><script>
    for (const what of ['copy', 'cut', 'paste']) addEventListener(what, e => { e.preventDefault(); document.title = 'Asked to ' + what; });
    addEventListener('select', () => document.title = 'Selected ' + (t.selectionEnd - t.selectionStart));
    t.focus();</script>"""
CODES = {"a": 0, "f": 3, "z": 6, "x": 7, "c": 8, "v": 9, "q": 12, "w": 13, "r": 15, "y": 16, "t": 17, "1": 18, "2": 19, "9": 25, "=": 24, "-": 27, "0": 29,
         "]": 30, "u": 32, "[": 33, "i": 34, "l": 37, "\r": 36, "\t": 48, "\x1b": 53, "\uf70f": 111}

check = Checks()
folder, env = home()
folder = folder.resolve()
base = site()
pictures = pathlib.Path(sys.argv[1] if len(sys.argv) > 1 else folder)
library = folder / "press.dylib"
subprocess.run(["clang", "-dynamiclib", "-fobjc-arc", "-Wno-deprecated-declarations", "-framework", "AppKit", "-framework", "Carbon", "-framework", "QuartzCore", str(pathlib.Path(__file__).with_name("press.m")), "-o", str(library)], check=True)


class Lector:
    def __init__(self, *args):
        door = folder / "press.sock"
        door.unlink(missing_ok=True)
        with open(folder / "log", "a") as log:
            self.p = subprocess.Popen([BIN, "--use-mock-keychain", *args], env=dict(env, DYLD_INSERT_LIBRARIES=str(library), LECTOR_PRESS=str(door)), stdout=log, stderr=log)
        self.s = socket.socket(socket.AF_UNIX)
        until(lambda: not self.s.connect_ex(str(door)))
        self.s.settimeout(10)
        self.lines = self.s.makefile("rw")
        until(lambda: self.windows() != [""])
        time.sleep(1)

    def say(self, line):
        self.lines.write(line + "\n")
        self.lines.flush()
        return self.lines.readline().strip()

    def key(self, text, held="-"):
        self.say(f"key {held} {CODES.get(text.lower(), 0)} {urllib.parse.quote(text)}")
        time.sleep(0.25)

    def type(self, text):
        for letter in text:
            self.say(f"key - {CODES.get(letter, 0)} {urllib.parse.quote(letter)}")

    def go(self, where):
        self.key("l", "c")
        self.type(base + where)
        self.key("\r")

    def windows(self):
        return self.say("windows").split("|")


def session():
    try:
        return json.loads((folder / "session.json").read_text())
    except (OSError, ValueError):
        return {"tabs": [], "front": 0}


def titles():
    return [t["title"] for t in session()["tabs"]]


def front():
    s = session()
    return s["tabs"][s["front"]]["title"] if s["front"] < len(s["tabs"]) else None


def becomes(name, what, wanted, seconds=6):
    check(name, until(lambda: what() == wanted, seconds), (what(), wanted))


m = Lector(base + "/other")
becomes("the first page", titles, ["Other"])

# Tabs.
m.key("t", "c")
m.go("/long")
becomes("Cmd+T, Cmd+L, an address, Enter", titles, ["Other", "Long"])
m.key("1", "c")
becomes("Cmd+1", front, "Other")
m.key("9", "c")
becomes("Cmd+9: the last", front, "Long")
m.key("\t", "o")
becomes("Ctrl+Tab: the next, once", front, "Other")
m.key("]", "cs")
becomes("Cmd+Shift+]", front, "Long")
m.key("[", "cs")
becomes("Cmd+Shift+[", front, "Other")
m.key("9", "c")
m.key("w", "c")
becomes("Cmd+W closes one tab", titles, ["Other"])
m.key("t", "cs")
becomes("Cmd+Shift+T brings it back", titles, ["Other", "Long"])

# The page.
m.go("/tall")
becomes("another page", front, "Tall")
m.key("[", "c")
becomes("Cmd+[: back", front, "Long")
m.key("]", "c")
becomes("Cmd+]: forward", front, "Tall")
m.go("/born")
born = until(lambda: (front() or "").startswith("Born ") and front())
m.key("r", "c")
check("Cmd+R loads it again", until(lambda: front().startswith("Born ") and front() != born, 6), (born, front()))
m.key("y", "c")
becomes("Cmd+Y: the history", front, "History")
m.key("w", "c")

# The text in a page.
m.go("/edit")
becomes("a page to write in", front, "Edit")
m.say("photo " + str(pictures / "window.png"))
m.key("a", "c")
becomes("Cmd+A selects all", front, "Selected 10")
for letter, what in [("c", "copy"), ("x", "cut"), ("v", "paste")]:
    m.key(letter, "c")
    becomes(f"Cmd+{letter.upper()}", front, "Asked to " + what)

# A letter with Ctrl moves in a text on a Mac, and is no command.
many = len(titles())
m.key("t", "o")
time.sleep(1.5)
check("Ctrl+T opens no tab", front() == "Asked to paste" and len(titles()) == many, titles())

# Measurements, once for each press.
m.key("\uf70f")
becomes("F12 opens the measurements", lambda: session().get("stats"), True)
m.key("\uf70f")
becomes("F12 closes them", lambda: session().get("stats"), False)

# DevTools is a window of its own: closing is meant for it.
tabs = titles()
m.key("i", "ca")
check("Cmd+Alt+I opens DevTools", until(lambda: len(m.windows()) == 2, 8), m.windows())
time.sleep(1)
m.key("w", "c")
check("Cmd+W closes DevTools", until(lambda: len(m.windows()) == 1, 6), m.windows())
check("and no tab", len(titles()) == len(tabs), (tabs, titles()))

tabs = [t["url"] for t in session()["tabs"]]
m.key("q", "c")
check("Cmd+Q ends it", until(lambda: m.p.poll() is not None, 10) is not None and m.p.returncode == 0, m.p.poll())
check("with nothing left behind", until(lambda: not running(folder), 5), running(folder))
m = Lector()
becomes("the tabs come back", lambda: [t["url"] for t in session()["tabs"]], tabs)
m.say("quit")
check("Quit from the Dock", until(lambda: m.p.poll() is not None, 10) is not None, m.p.poll())
check.done()
