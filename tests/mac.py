"""The window on a Mac: its menu and its keys, given from the inside (press.m): python3 tests/mac.py [FOLDER FOR PICTURES]"""
import atexit
import pathlib
import plistlib
import subprocess
import sys
import time

from lector import BIN, PAGES, Agent, Checks, home, running, site, until
from pressed import Pressed, end

# What the page is asked shows in its title. Nothing is really copied: the clipboard is the person's.
PAGES["/edit"] = """<title>Edit</title><textarea id=t autofocus>some words</textarea><script>
    for (const what of ['copy', 'cut', 'paste']) addEventListener(what, e => { e.preventDefault(); document.title = 'Asked to ' + what; });
    addEventListener('select', () => document.title = 'Selected ' + (t.selectionEnd - t.selectionStart));
    t.focus();</script>"""

check = Checks()
folder, env = home()
atexit.register(end, folder)
base = site()
pictures = pathlib.Path(sys.argv[1] if len(sys.argv) > 1 else folder)


def Lector(*args):
    return Pressed(folder, env, base, *args)


def session():
    return m.session()


def titles():
    return m.titles()


def front():
    return m.front()


def becomes(name, what, wanted, seconds=6):
    check(name, until(lambda: what() == wanted, seconds), (what(), wanted))


# The system ends a program that asks for one of these without a text; when lector is started from here it asks another in lector's place.
info = plistlib.loads((pathlib.Path(BIN).parent.parent / "Info.plist").read_bytes())
for what in ["BluetoothAlways", "Camera", "Microphone"]:
    check(f"why lector may want {what}", info.get(f"NS{what}UsageDescription"))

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

# From another program.
check("lector opens links and pages", {s for t in info.get("CFBundleURLTypes", []) for s in t["CFBundleURLSchemes"]} == {"http", "https"} and info.get("CFBundleDocumentTypes"))
m.say("open " + base + "/tall")
becomes("a link in another program: a tab in front", lambda: (titles(), front()), (["Other", "Long", "Tall"], "Tall"))
m.say("open javascript:alert(1)")
time.sleep(1)
check("and nothing but a link", titles() == ["Other", "Long", "Tall"], titles())
m.key("w", "c")
becomes("closed again", titles, ["Other", "Long"])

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


# An agent's lector is not among the applications of the desktop. This one is started by the agent, and the system is asked.
def kind():
    return [subprocess.run(["lsappinfo", "info", "-only", "ApplicationType", str(p)], capture_output=True, text=True).stdout.strip() for p in running(folder)]


until(lambda: not running(folder), 5)
agent = Agent(env, "--allow-private")
check("an agent's lector reads", "A second page" in agent.call("read", url=base + "/other"))
check("and has no icon in the Dock", kind() == ['"ApplicationType"="UIElement"'], kind())
agent.end()
until(lambda: not running(folder), 10)

# It is one while it has a window.
m = Lector("--background")
agent = Agent(env, "--allow-private")
agent.call("read", url=base + "/other")
check("no window, no icon, and not in front", (m.windows(), m.say("dock")) == ([""], "none 0"), (m.windows(), m.say("dock")))
m.say("reopen")
check("its icon opens the window", until(lambda: m.windows() != [""], 8), m.windows())
said = until(lambda: m.say("dock").startswith("icon ") and m.say("dock"), 3)
check("with an icon, and in front", said and said != "icon 0", m.say("dock"))
time.sleep(1)
m.key("q", "c")
check("Cmd+Q closes the window", until(lambda: m.windows() == [""], 8), m.windows())
check("and takes the icon away", until(lambda: m.say("dock").startswith("none"), 3), m.say("dock"))
check("the agent goes on", m.p.poll() is None and "Chapter 1" in agent.call("read", url=base + "/long"), m.p.poll())
agent.end()
check("and lector ends with it", until(lambda: m.p.poll() is not None, 10) is not None, m.p.poll())
check.done()
