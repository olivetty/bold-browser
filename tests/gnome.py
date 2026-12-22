"""A GNOME Shell of the test's own, with no screen. The mouse and the keys are GNOME's own remote desktop, on that
shell's private bus: the person's desktop is never touched."""
import atexit
import json
import os
import pathlib
import signal
import subprocess
import time

from gi.repository import Gio, GLib

from lector import scratch, until

REMOTE = "org.gnome.Mutter.RemoteDesktop"


class Gnome:
    def __init__(self, folder, env, pictures, settings=""):
        """`settings` are more lines for the settings of that desktop, which is dark as the owner's is."""
        self.pictures = pictures
        self.runtime = runtime = scratch("lw.")  # a socket's path must be short
        self.env = dict(env, XDG_RUNTIME_DIR=runtime, GSETTINGS_BACKEND="keyfile", HOME=str(folder), XDG_CONFIG_HOME=str(folder / "config"),
                        XDG_DATA_HOME=str(folder / ".local/share"), XDG_CURRENT_DESKTOP="ubuntu:GNOME")
        place = folder / "config/glib-2.0/settings"
        place.mkdir(parents=True)
        (place / "keyfile").write_text("[org/gnome/desktop/interface]\ncolor-scheme='prefer-dark'\nenable-hot-corners=false\n" + settings)
        script = f"gnome-shell --headless --unsafe-mode --virtual-monitor 1400x900 --wayland-display lw-0 2>{folder}/shell.log & echo $DBUS_SESSION_BUS_ADDRESS; wait"
        self.shell = subprocess.Popen(["dbus-run-session", "--", "bash", "-c", script], env=self.env, stdout=subprocess.PIPE, stderr=subprocess.DEVNULL, text=True, start_new_session=True)
        atexit.register(self.end)
        address = self.shell.stdout.readline().strip()
        self.started = until(lambda: os.path.exists(runtime + "/lw-0"), 20)
        time.sleep(2)
        flags = Gio.DBusConnectionFlags.AUTHENTICATION_CLIENT | Gio.DBusConnectionFlags.MESSAGE_BUS_CONNECTION
        self.bus = Gio.DBusConnection.new_for_address_sync(address, flags, None, None)
        self.env |= dict(WAYLAND_DISPLAY="lw-0", DBUS_SESSION_BUS_ADDRESS=address)
        # For programs that need X11 there: the shell starts XWayland when the first of them comes.
        display, key = self.eval("['DISPLAY', 'XAUTHORITY'].map(n => imports.gi.GLib.getenv(n))")
        self.env |= dict(DISPLAY=display, XAUTHORITY=key or next(map(str, pathlib.Path(runtime).glob(".mutter-Xwaylandauth.*")), ""))
        self.session = self.ask(REMOTE, "/org/gnome/Mutter/RemoteDesktop", REMOTE, "CreateSession")[0]
        self.remote("Start")

    def end(self):
        """What its bus has started, such as portals, would outlive it: each holds some of the system's inotify instances."""
        for path in pathlib.Path("/proc").glob("[0-9]*/environ"):
            try:
                if f"XDG_RUNTIME_DIR={self.runtime}\0".encode() in path.read_bytes():
                    os.kill(int(path.parent.name), signal.SIGTERM)
            except OSError:
                pass

    def ask(self, name, path, interface, method, signature="()", *args):
        return self.bus.call_sync(name, path, interface, method, GLib.Variant(signature, args), None, 0, 5000, None).unpack()

    def eval(self, code):
        """The value of a script in the shell itself, which writes it as JSON once more."""
        said = json.loads(self.ask("org.gnome.Shell", "/org/gnome/Shell", "org.gnome.Shell", "Eval", "(s)", f"JSON.stringify({code})")[1] or "null")
        return json.loads(said) if isinstance(said, str) else said

    def windows(self, *what):
        """These things of every window, each a script about `w` or its rectangle `r`."""
        return self.eval(f"global.get_window_actors().map(a => a.meta_window).map(w => {{ const r = w.get_frame_rect(); return [{', '.join(what)}]; }})") or []

    def remote(self, method, signature="()", *args):
        self.ask(REMOTE, self.session, REMOTE + ".Session", method, signature, *args)
        time.sleep(0.03)

    def move(self, x, y):
        self.remote("NotifyPointerMotionRelative", "(dd)", -5000.0, -5000.0)
        self.remote("NotifyPointerMotionRelative", "(dd)", float(x), float(y))

    def button(self, down, which=272):
        self.remote("NotifyPointerButton", "(ib)", which, down)

    def click(self, x, y, times=1, rest=0.2, which=272):
        self.move(x, y)
        time.sleep(rest)
        for _ in range(times):
            self.button(True, which)
            self.button(False, which)
        time.sleep(0.8)

    def drag(self, x, y, dx, dy):
        self.move(x, y)
        time.sleep(0.2)
        self.button(True)
        for _ in range(10):
            self.remote("NotifyPointerMotionRelative", "(dd)", dx / 10, dy / 10)
        self.button(False)
        time.sleep(0.8)

    def keys(self, *codes):
        """Presses keys together, by their numbers in Linux."""
        for code in codes:
            self.remote("NotifyKeyboardKeycode", "(ub)", code, True)
        for code in reversed(codes):
            self.remote("NotifyKeyboardKeycode", "(ub)", code, False)
        time.sleep(0.3)

    def picture(self, name):
        path = os.path.join(self.pictures, name + ".png")
        self.ask("org.gnome.Shell.Screenshot", "/org/gnome/Shell/Screenshot", "org.gnome.Shell.Screenshot", "Screenshot", "(bbs)", True, False, path)

    def light(self, name, x, y):
        """How light a point of a picture is, from 0 to 100."""
        said = subprocess.run(["convert", f"{self.pictures}/{name}.png", "-crop", f"1x1+{x}+{y}", "-alpha", "off", "-colorspace", "Gray", "-format", "%[fx:100*mean]", "info:"], capture_output=True, text=True)
        return float(said.stdout)
