"""The window on Wayland, in a GNOME Shell of its own with no screen: python3 tests/wayland.py [FOLDER FOR PICTURES]

The mouse is GNOME's own remote desktop, on that shell's private bus: the person's desktop is never touched.
"""
import json
import os
import re
import subprocess
import sys
import time

from gi.repository import Gio, GLib

from lector import BIN, Checks, home, scratch, site, until

check = Checks()
folder, env = home()
base = site()
pictures = sys.argv[1] if len(sys.argv) > 1 else str(folder)
runtime = scratch("lw.")  # a socket's path must be short
shell_env = dict(env, XDG_RUNTIME_DIR=runtime, GSETTINGS_BACKEND="keyfile", HOME=str(folder), XDG_CONFIG_HOME=str(folder / "config"), XDG_CURRENT_DESKTOP="ubuntu:GNOME")
# The dark theme, as the owner has it.
settings = folder / "config/glib-2.0/settings"
settings.mkdir(parents=True)
(settings / "keyfile").write_text("[org/gnome/desktop/interface]\ncolor-scheme='prefer-dark'\n")
session = folder / "session.json"
session.write_text(json.dumps({"window": [900, 600, False], "tabs": [], "front": 0}))
script = "gnome-shell --headless --unsafe-mode --no-x11 --virtual-monitor 1400x900 --wayland-display lw-0 2>/dev/null & echo $DBUS_SESSION_BUS_ADDRESS; wait"
shell = subprocess.Popen(["dbus-run-session", "--", "bash", "-c", script], env=shell_env, stdout=subprocess.PIPE, stderr=subprocess.DEVNULL, text=True, start_new_session=True)
address = shell.stdout.readline().strip()
check("GNOME starts", until(lambda: os.path.exists(runtime + "/lw-0"), 20))
time.sleep(2)
flags = Gio.DBusConnectionFlags.AUTHENTICATION_CLIENT | Gio.DBusConnectionFlags.MESSAGE_BUS_CONNECTION
bus = Gio.DBusConnection.new_for_address_sync(address, flags, None, None)


def ask(name, path, interface, method, signature="()", *args):
    return bus.call_sync(name, path, interface, method, GLib.Variant(signature, args), None, 0, 5000, None).unpack()


def gnome(code):
    return json.loads(ask("org.gnome.Shell", "/org/gnome/Shell", "org.gnome.Shell", "Eval", "(s)", f"JSON.stringify({code})")[1] or "null")


def frame():
    """Where the window is: x, y, width, height, maximized, minimized."""
    windows = "global.get_window_actors().map(a => a.meta_window).filter(w => w.get_wm_class() === 'lector')"
    found = gnome(f"{windows}.map(w => {{ const r = w.get_frame_rect(); return [r.x, r.y, r.width, r.height, w.is_maximized?.() ?? w.get_maximized() === 3, w.minimized]; }})")
    found = json.loads(found) if isinstance(found, str) else found
    return found[0] if found else None


REMOTE = "org.gnome.Mutter.RemoteDesktop"
mouse_path = ask(REMOTE, "/org/gnome/Mutter/RemoteDesktop", REMOTE, "CreateSession")[0]


def mouse(method, signature="()", *args):
    ask(REMOTE, mouse_path, REMOTE + ".Session", method, signature, *args)
    time.sleep(0.03)


def move(x, y):
    mouse("NotifyPointerMotionRelative", "(dd)", -5000.0, -5000.0)
    mouse("NotifyPointerMotionRelative", "(dd)", float(x), float(y))


def button(down):
    mouse("NotifyPointerButton", "(ib)", 272, down)


def click(x, y, times=1):
    move(x, y)
    time.sleep(0.2)
    for _ in range(times):
        button(True)
        button(False)
    time.sleep(0.8)


def drag(x, y, dx, dy):
    move(x, y)
    time.sleep(0.2)
    button(True)
    for _ in range(10):
        mouse("NotifyPointerMotionRelative", "(dd)", dx / 10, dy / 10)
    button(False)
    time.sleep(0.8)


def color(name, x, y):
    """How light a point of a picture is, from 0 to 100."""
    said = subprocess.run(["convert", f"{pictures}/{name}.png", "-crop", f"1x1+{x}+{y}", "-alpha", "off", "-colorspace", "Gray", "-format", "%[fx:100*mean]", "info:"], capture_output=True, text=True)
    return float(said.stdout)


def picture(name):
    path = os.path.join(pictures, name + ".png")
    ask("org.gnome.Shell.Screenshot", "/org/gnome/Shell/Screenshot", "org.gnome.Shell.Screenshot", "Screenshot", "(bbs)", True, False, path)


mouse("Start")
env = dict(shell_env, WAYLAND_DISPLAY="lw-0", WAYLAND_DEBUG="client", DBUS_SESSION_BUS_ADDRESS=address)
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
    subprocess.run(["gsettings", "set", "org.gnome.desktop.interface", "color-scheme", "default"], env=dict(shell_env, DBUS_SESSION_BUS_ADDRESS=address))
    gnome("global.get_window_actors().forEach(a => a.meta_window.minimize())")
    time.sleep(0.8)
    gnome("global.get_window_actors().forEach(a => { a.meta_window.unminimize(); a.meta_window.activate(0); })")
    time.sleep(1.5)
    picture("wayland-light")
    check("and light when it is", color("wayland-light", x + w // 2, y + 20) > 70, color("wayland-light", x + w // 2, y + 20))
    subprocess.run(["gsettings", "set", "org.gnome.desktop.interface", "color-scheme", "prefer-dark"], env=dict(shell_env, DBUS_SESSION_BUS_ADDRESS=address))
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
# Without a GPU, a resize asks for pictures of the old size that are gone already.
errors = [l for l in wire.splitlines() if (":ERROR:" in l or ":FATAL:" in l) and "shared_image_manager" not in l]
check("no errors", not errors, "\n".join(errors[:5]))
shell.terminate()
subprocess.run(["pkill", "-TERM", "-g", str(shell.pid)])
check.done()
