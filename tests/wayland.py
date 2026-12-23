"""The window on Wayland, in a GNOME Shell of its own with no screen: python3 tests/wayland.py [FOLDER FOR PICTURES]"""
import json
import re
import subprocess
import sys
import time

from gnome import Gnome
from lector import BIN, Checks, home, site, until

check = Checks()
folder, env = home()
base = site()
session = folder / "session.json"
session.write_text(json.dumps({"window": [900, 600, False], "tabs": [], "front": 0}))
desk = Gnome(folder, env, sys.argv[1] if len(sys.argv) > 1 else str(folder))
gnome, click, drag, picture, color = desk.eval, desk.click, desk.drag, desk.picture, desk.light
check("GNOME starts", desk.started)


def frame():
    """Where the window is: x, y, width, height, maximized, minimized."""
    found = desk.windows("r.x", "r.y", "r.width", "r.height", "w.is_maximized?.() ?? w.get_maximized() === 3", "w.minimized", "w.get_wm_class()")
    return next((w[:6] for w in found if w[6] == "lector"), None)


env = dict(desk.env, WAYLAND_DEBUG="client")
log = open(folder / "wire", "w")
p = subprocess.Popen([BIN, "--password-store=basic", base + "/tall"], env=env, stdout=log, stderr=log)
check("opens a page", until(lambda: [t["title"] for t in json.loads(session.read_text())["tabs"]] == ["Tall"], 20))
time.sleep(1.5)
gnome("Main.overview.hide()")
time.sleep(0.7)
first = frame()
check("the size it had", first and first[2:4] == [900, 600], first)
if first:
    x, y, w, h = first[:4]
    # GNOME may still be drawing the window in.
    light = until(lambda: picture("wayland") or (color("wayland", x + w // 2, y + 20) < 30 and "dark"), 4)
    check("dark as the desktop is", light, color("wayland", x + w // 2, y + 20))
    drag(x + w // 2, y + 15, 60, 40)
    check("the strip of tabs moves it", frame()[:4] == [x + 60, y + 40, w, h], (first, frame()))
    x, y, w, h = frame()[:4]
    drag(x + w - 2, y + h - 2, 70, 50)
    now = frame()
    check("a corner resizes it", abs(now[2] - w - 70) < 12 and abs(now[3] - h - 50) < 12, ((x, y, w, h), now))
    x, y, w, h = now[:4]
    drag(x + 1, y + h // 2, -40, 0)
    check("and an edge", abs(frame()[2] - w - 40) < 12, (now, frame()))
    small = x, y, w, h = frame()[:4]
    click(x + w // 2, y + 15, 2)
    check("a double click maximizes it", frame()[4], frame())
    picture("wayland-max")
    x, y, w, h = frame()[:4]
    click(x + w - 57, y + 19)
    check("a button restores it", frame()[:5] == [*small, False], (small, frame()))
    x, y, w, h = frame()[:4]
    click(x + w - 91, y + 19)
    check("and one minimizes it", frame()[5], frame())
    gnome("global.get_window_actors().forEach(a => a.meta_window.unminimize())")
    time.sleep(1)
    check("the size is kept", json.loads(session.read_text())["window"] == [*small[2:], False], session.read_text()[:60])
    # The person changes the theme elsewhere and comes back.
    subprocess.run(["gsettings", "set", "org.gnome.desktop.interface", "color-scheme", "default"], env=desk.env)
    gnome("global.get_window_actors().forEach(a => a.meta_window.minimize())")
    time.sleep(0.8)
    gnome("global.get_window_actors().forEach(a => { a.meta_window.unminimize(); a.meta_window.activate(0); })")
    time.sleep(1.5)
    picture("wayland-light")
    check("and light when it is", color("wayland-light", x + w // 2, y + 20) > 70, color("wayland-light", x + w // 2, y + 20))
    subprocess.run(["gsettings", "set", "org.gnome.desktop.interface", "color-scheme", "prefer-dark"], env=desk.env)
    gnome("global.get_window_actors().forEach(a => a.meta_window.minimize())")
    time.sleep(0.8)
    gnome("global.get_window_actors().forEach(a => { a.meta_window.unminimize(); a.meta_window.activate(0); })")
    time.sleep(1.5)
    click(x + 247, y + 22)
    picture("wayland-new")
    check("an empty tab is dark too", color("wayland-new", x + w // 2, y + h // 2) < 30, color("wayland-new", x + w // 2, y + h // 2))
    # Many tabs leave the window's buttons where they are.
    for _ in range(30):
        subprocess.run([BIN, base + "/other"], env=env, stdout=log, stderr=log)
    time.sleep(1.5)
    picture("wayland-many")
    click(x + w - 23, y + 19)
check("the last one closes it", until(lambda: p.poll() is not None, 6) and p.returncode == 0, p.poll())
if p.poll() is None:
    p.terminate()
    p.wait(5)
wire = (folder / "wire").read_text(errors="replace")
check("its name, which ties it to its icon", 'set_app_id("lector")' in wire, set(re.findall(r'set_app_id\("[^"]*"\)', wire)))
# Without a GPU, a resize asks for pictures of the old size that are gone already. On NVIDIA, Chromium says that Vulkan
# does not go with Wayland and goes on without it: Chrome writes the same.
known = ("shared_image_manager", "is not compatible with Vulkan")
errors = [l for l in wire.splitlines() if (":ERROR:" in l or ":FATAL:" in l) and not any(k in l for k in known)]
check("no errors", not errors, "\n".join(errors[:5]))
check.done()
