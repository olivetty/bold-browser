#!/usr/bin/env python3
# Copyright 2026 olivetty (https://github.com/olivetty)
# SPDX-License-Identifier: AGPL-3.0-only
"""lector-chrome: lector's Human view through Google Chrome, on the protocol that lector-web speaks (src/web.rs).

Chrome holds ONE page, that of the tab in front; every other tab is its history of addresses and its place on the
page, loaded again when it comes to the front (the owner: put the other tabs to sleep). Chrome is driven over
--remote-debugging-pipe, so no port is open. Its window sits in a window of this helper's, inside lector's.
The X focus goes to Chrome's window while lector says the page has the keys (XEmbed); lector's own shortcuts are
grabbed before Chrome sees them."""
import hashlib, json, os, select, shutil, signal, socket, subprocess, sys, time

from Xlib import X, XK, display, error, protocol

OUTER = "(document.doctype ? '<!DOCTYPE ' + document.doctype.name + '>' : '') + document.documentElement.outerHTML"
# A press in the page: lector must give the page the keys, also while its address bar has them.
PRESSED = "addEventListener('mousedown', () => window.lectorPressed && lectorPressed(''), true)"
XEMBED_REQUEST_FOCUS, XEMBED_FOCUS_IN, XEMBED_FOCUS_OUT = 3, 4, 5
CLASS = "lectorchrome"


def clean(text):
    return "".join(c if c >= " " else " " for c in str(text or ""))


def same(a, b):
    return a.rstrip("/") == b.rstrip("/")


class Tab:
    def __init__(self):
        self.entries, self.at, self.place, self.title = [], -1, (0, 0), ""

    def url(self):
        return self.entries[self.at] if self.entries else ""

    def visit(self, url):
        if not same(url, self.url()):
            del self.entries[self.at + 1:]
            self.entries.append(url)
            self.at, self.place = len(self.entries) - 1, (0, 0)


class Chrome:
    """The Chrome process and its DevTools pipe (file descriptors 3 and 4 in Chrome)."""

    def __init__(self, profile):
        to_read, to_write = os.pipe()
        from_read, from_write = os.pipe()

        def pipes():
            a, b = os.dup(to_read), os.dup(from_write)
            os.dup2(a, 3)
            os.dup2(b, 4)

        os.makedirs(profile, exist_ok=True)
        self.process = subprocess.Popen(
            [shutil.which("google-chrome") or "chromium", "--remote-debugging-pipe", "--ozone-platform=x11",
             "--user-data-dir=" + profile, "--class=" + CLASS, "--no-first-run", "--no-default-browser-check",
             "--renderer-process-limit=2", "--disable-extensions", "--disable-background-networking",
             "--disable-component-update", "--disable-sync", "--disable-features=BackForwardCache,Translate",
             "--password-store=basic", "--app=data:text/html,<title>lector</title>"],
            preexec_fn=pipes, close_fds=False, start_new_session=True,
            stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
        os.close(to_read)
        os.close(from_write)
        self.out, self.fd, self.buffer, self.number, self.events = to_write, from_read, b"", 0, []
        self.session = self.target = None

    def read(self):
        data = os.read(self.fd, 1 << 20)
        if not data:
            raise SystemExit("lector-chrome: Chrome ended")
        self.buffer += data
        *whole, self.buffer = self.buffer.split(b"\0")
        return [json.loads(m) for m in whole]

    def call(self, method, params=None, browser=False, seconds=30):
        self.number += 1
        number = self.number
        message = {"id": number, "method": method, "params": params or {}}
        if not browser and self.session:
            message["sessionId"] = self.session
        os.write(self.out, json.dumps(message).encode() + b"\0")
        end = time.time() + seconds
        answer = None
        while answer is None and time.time() < end:
            if select.select([self.fd], [], [], 0.5)[0]:
                for m in self.read():
                    if m.get("id") == number:
                        answer = m
                    elif "method" in m:
                        self.events.append(m)
        return (answer or {}).get("result", {})

    def value(self, expression):
        return self.call("Runtime.evaluate", {"expression": expression, "returnByValue": True}).get("result", {}).get("value")

    def attach(self):
        end = time.time() + 30
        while time.time() < end:
            for t in self.call("Target.getTargets", browser=True).get("targetInfos", []):
                if t["type"] == "page":
                    self.target = t["targetId"]
                    self.session = self.call("Target.attachToTarget", {"targetId": self.target, "flatten": True},
                                             browser=True)["sessionId"]
                    self.call("Target.setDiscoverTargets", {"discover": True}, browser=True)
                    self.call("Page.enable")
                    self.call("Runtime.enable")
                    self.call("Runtime.addBinding", {"name": "lectorPressed"})
                    self.call("Page.addScriptToEvaluateOnNewDocument", {"source": PRESSED})
                    self.call("Emulation.setFocusEmulationEnabled", {"enabled": True})
                    return
            time.sleep(0.2)
        raise SystemExit("lector-chrome: no page in Chrome")

    def end(self):
        if self.process.poll() is None:
            os.killpg(self.process.pid, signal.SIGTERM)
            try:
                self.process.wait(8)
            except subprocess.TimeoutExpired:
                os.killpg(self.process.pid, signal.SIGKILL)


class Helper:
    def __init__(self, conn, profile):
        self.conn, self.profile = conn, profile
        self.input, self.tabs, self.front = b"", {}, None
        self.chrome = self.plug = self.page = None
        self.loading = self.ours = False
        self.sent, self.again = None, []
        self.newtab = self.stray = None
        self.page_has_keys, self.settle = False, 0
        self.d = display.Display()
        self.d.set_error_handler(lambda *a: None)  # windows go while requests about them are on the way
        self.send(["hello", "1"])

    def send(self, fields, body=b""):
        self.conn.sendall("\t".join(clean(f) for f in fields).encode() + b"\n" + body)

    # ---- the windows

    def windows(self, w):
        try:
            for c in w.query_tree().children:
                yield c
                yield from self.windows(c)
        except error.XError:
            return

    def embed(self, socket_window):
        root = self.d.screen().root
        self.socket = self.d.create_resource_object("window", socket_window)
        self.plug = self.socket.create_window(0, 0, 1, 1, 0, X.CopyFromParent,
                                              event_mask=X.StructureNotifyMask | X.KeyPressMask | X.KeyReleaseMask)
        self.plug.map()
        self.d.sync()
        self.chrome = Chrome(self.profile)
        self.chrome.attach()
        end = time.time() + 30
        while self.page is None and time.time() < end:
            for w in self.windows(root):
                try:
                    c = w.get_wm_class()
                    if c and c[1] == CLASS and w.get_attributes().map_state == X.IsViewable:
                        pid = w.get_full_property(self.d.intern_atom("_NET_WM_PID"), X.AnyPropertyType)
                        if pid and pid.value[0] == self.chrome.process.pid:
                            self.page = w
                except error.XError:
                    pass
            time.sleep(0.1)
        if self.page is None:
            raise SystemExit("lector-chrome: Chrome's window did not come")
        # Take the window back from the window manager (ICCCM 4.1.4) before moving it.
        self.page.unmap()
        root.send_event(protocol.event.UnmapNotify(window=self.page, event=root, from_configure=False),
                        event_mask=X.SubstructureRedirectMask | X.SubstructureNotifyMask)
        self.d.sync()
        time.sleep(0.3)
        self.page.reparent(self.plug, 0, 0)
        self.page.map()
        self.fit()
        self.grab_shortcuts()

    def fit(self):
        g = self.plug.get_geometry()
        self.page.configure(x=0, y=0, width=max(1, g.width), height=max(1, g.height))
        self.d.sync()

    def focus_window(self):
        """lector's own focus window: the InputOnly child beside the socket."""
        for c in self.socket.query_tree().parent.query_tree().children:
            if c.get_attributes().win_class == X.InputOnly:
                return c

    def keys(self):
        """Puts the X focus where lector says the keys are (XEmbed's FOCUS_IN and FOCUS_OUT): in Chrome's window, so
        that typing is Chrome's own (layout, dead keys, input method), or in lector's focus window. Only while the
        focus is in lector's window: another program's is left alone."""
        try:
            focus = self.d.get_input_focus().focus
            if isinstance(focus, int):
                return
            w, inside = focus, False
            while True:
                if w.id == self.plug.id:
                    inside = True
                    break
                tree = w.query_tree()
                if not tree.parent or tree.parent.id == tree.root.id:
                    break
                w = tree.parent
            proxy = self.focus_window()
            if proxy is None or not (inside or focus.id == proxy.id):
                return
            to = self.page if self.page_has_keys else proxy
            if (self.page_has_keys and not inside) or (not self.page_has_keys and inside):
                to.set_input_focus(X.RevertToParent, X.CurrentTime)
                self.d.flush()
        except error.XError:
            return

    def grab_shortcuts(self):
        """lector's own shortcuts (window_key in src/window/web.rs), taken before Chrome, which has the focus."""
        ctrl = ["Tab", "ISO_Left_Tab", "Prior", "Next", "F4", "t", "w", "l", "q", "u", "r", "i"] + list("123456789")
        wanted = [(k, m) for k in ctrl for m in (X.ControlMask, X.ControlMask | X.ShiftMask)]
        wanted += [(k, X.Mod1Mask) for k in ("Left", "Right", "d")] + [(k, 0) for k in ("F5", "F6", "F12")]
        for name, mods in wanted:
            code = self.d.keysym_to_keycode(XK.string_to_keysym(name))
            # Caps Lock and Num Lock are modifiers too.
            for lock in (0, X.LockMask, X.Mod2Mask, X.LockMask | X.Mod2Mask):
                if code:
                    self.plug.grab_key(code, mods | lock, False, X.GrabModeAsync, X.GrabModeAsync)

    def x_events(self):
        while self.d.pending_events():
            e = self.d.next_event()
            if e.type == X.ConfigureNotify and e.window == self.plug and self.page:
                self.fit()
            elif e.type == X.ClientMessage and e.window == self.plug and e.data[1][1] in (XEMBED_FOCUS_IN,
                                                                                         XEMBED_FOCUS_OUT):
                self.page_has_keys = e.data[1][1] == XEMBED_FOCUS_IN
            elif e.type in (X.KeyPress, X.KeyRelease) and e.window == self.plug:
                # A shortcut of lector's: end the grab, give lector the focus and the key.
                proxy = self.focus_window()
                if proxy is None:
                    continue
                self.d.ungrab_keyboard(X.CurrentTime)
                press = e.type == X.KeyPress
                kind = protocol.event.KeyPress if press else protocol.event.KeyRelease
                if press:
                    proxy.set_input_focus(X.RevertToParent, X.CurrentTime)
                proxy.send_event(kind(time=e.time, root=e.root, window=proxy, child=X.NONE, root_x=e.root_x,
                                      root_y=e.root_y, event_x=1, event_y=1, state=e.state, same_screen=1,
                                      detail=e.detail), event_mask=X.KeyPressMask if press else X.KeyReleaseMask)
                self.d.sync()
                # Give lector a moment to say where the keys go now.
                self.settle = time.time() + 0.15

    # ---- the tabs

    def state(self):
        t = self.tabs.get(self.front)
        if t:
            self.send(["state", self.front, int(self.loading), int(t.at > 0), int(t.at + 1 < len(t.entries)),
                       t.url(), t.title])

    def load(self, url):
        self.ours, self.sent = True, None
        answer = self.chrome.call("Page.navigate", {"url": url})
        if answer.get("errorText"):
            self.send(["failed", self.front, url, answer["errorText"]])

    def leave(self):
        """Keeps the place on the page in front, before another tab takes Chrome's page."""
        self.drain()
        t = self.tabs.get(self.front)
        if t:
            place = self.chrome.value("[Math.round(scrollX), Math.round(scrollY)]")
            if place:
                t.place = tuple(place)

    def show(self, tab, url):
        new = tab not in self.tabs
        t = self.tabs.setdefault(tab, Tab())
        if tab != self.front:
            self.leave()
            self.front = tab
            if url and (new or not same(url, t.url())):
                t.visit(url)
            if t.url():
                self.load(t.url())
        self.state()

    def command(self, f):
        what, tab = f[0], f[1] if len(f) > 1 else ""
        if what == "embed" and len(f) >= 2:
            self.embed(int(f[1]))
        elif self.chrome is None:
            return
        elif what == "show" and len(f) >= 3:
            self.show(tab, f[2])
        elif what == "go" and len(f) >= 3:
            if tab != self.front:
                self.leave()
                self.front = tab
            self.tabs.setdefault(tab, Tab()).visit(f[2])
            self.load(f[2])
            self.state()
        elif what == "close":
            self.tabs.pop(tab, None)
            if tab == self.front:
                self.front = None
                self.load("about:blank")
        elif tab == self.front and tab in self.tabs:
            t = self.tabs[tab]
            if what in ("back", "forward"):
                to = t.at + (1 if what == "forward" else -1)
                if 0 <= to < len(t.entries):
                    t.at, t.place = to, (0, 0)
                    self.load(t.url())
            elif what == "reload":
                self.ours, self.sent = True, None
                self.chrome.call("Page.reload")
            elif what == "stop":
                self.chrome.call("Page.stopLoading")
            elif what == "html":
                self.grab(True)
            self.state()

    # ---- what Chrome says

    def grab(self, always=False):
        t = self.tabs.get(self.front)
        if not t or not t.url().startswith("http"):
            return
        html = (self.chrome.value(OUTER) or "").encode("utf-8", "replace")
        digest = hashlib.sha256(t.url().encode() + html).digest()
        if html and (always or digest != self.sent):
            self.sent = digest
            self.send(["html", self.front, t.url(), len(html)], html)

    def close_stray(self):
        if self.newtab and self.stray:
            url, stray, self.newtab, self.stray = self.newtab, self.stray, None, None
            self.chrome.call("Target.closeTarget", {"targetId": stray}, browser=True)
            self.send(["newtab", url, 0])

    def drain(self):
        while self.chrome and self.chrome.events:
            self.event(self.chrome.events.pop(0))

    def event(self, m):
        what, p = m["method"], m.get("params", {})
        t = self.tabs.get(self.front)
        if what == "Runtime.bindingCalled" and p.get("name") == "lectorPressed":
            self.socket.send_event(protocol.event.ClientMessage(
                window=self.socket, client_type=self.d.intern_atom("_XEMBED"),
                data=(32, [X.CurrentTime, XEMBED_REQUEST_FOCUS, 0, 0, 0])), event_mask=0)
            self.d.flush()
        elif what == "Page.windowOpen" and p.get("windowFeatures") and "toolbar" not in p["windowFeatures"]:
            self.stray = None  # a sized popup (a sign-in) stays a window of its own; Chrome names a tab's bars
        elif what == "Page.windowOpen":
            # A link to a new tab, not a sized popup (a sign-in): it becomes a tab of lector's.
            self.newtab = p.get("url")
            self.close_stray()
        elif what == "Target.targetCreated":
            info = p["targetInfo"]
            if info["type"] == "page" and info["targetId"] != self.chrome.target:
                self.stray = info["targetId"]
                self.close_stray()
        elif what == "Target.targetInfoChanged":
            info = p["targetInfo"]
            if t and info["targetId"] == self.chrome.target and not info["url"].startswith(("data:", "about:")):
                t.title = info["title"]
                self.state()
        elif what in ("Page.frameNavigated", "Page.navigatedWithinDocument") and t:
            frame = p.get("frame") or {"id": p.get("frameId"), "url": p.get("url", "")}
            url = frame.get("url", "") + frame.get("urlFragment", "")
            if frame["id"] != self.chrome.target or not url.startswith(("http", "file")):
                return
            if self.ours and t.entries:
                t.entries[t.at] = url  # where our own load ended, after redirects
            else:
                t.visit(url)
            self.state()
        elif what in ("Page.frameStartedLoading", "Page.frameStoppedLoading") and p.get("frameId") == self.chrome.target:
            self.loading = what.endswith("StartedLoading")
            if not self.loading and t:
                if self.ours and t.place != (0, 0):
                    self.chrome.value("scrollTo(%d, %d)" % t.place)
                self.ours = False
                self.grab()
                # Scripts may still be filling the page: look again a little later.
                self.again = [time.time() + 1.5, time.time() + 5]
            self.state()

    # ---- the loop

    def from_lector(self):
        data = self.conn.recv(65536)
        if not data:
            return False
        self.input += data
        while b"\n" in self.input:
            line, rest = self.input.split(b"\n", 1)
            f = line.decode("utf-8", "replace").split("\t")
            if f[0] == "ask":
                # An agent driving lector's window (lector_web/drive.py): not through Chrome yet.
                length = int(f[-1]) if f[-1].isdigit() else 0
                if len(rest) < length:
                    break
                self.input = rest[length:]
                why = b"lector-chrome cannot do this yet: start lector with LECTOR_HUMAN=webkit"
                self.send(["answer", f[1], "error", len(why)], why)
                continue
            self.input = rest
            self.command(f)
        return True

    def run(self):
        try:
            while True:
                self.x_events()
                if self.page and time.time() >= self.settle:
                    self.keys()
                self.drain()
                wait = [self.conn, self.d] + ([self.chrome.fd] if self.chrome else [])
                ready = select.select(wait, [], [], 0.05 if self.page else 0.25)[0]
                if self.conn in ready and not self.from_lector():
                    break
                if self.chrome and self.chrome.fd in ready:
                    self.chrome.events += [m for m in self.chrome.read() if "method" in m]
                if self.again and time.time() >= self.again[0]:
                    self.again.pop(0)
                    self.grab()
        except (BrokenPipeError, ConnectionResetError):
            pass
        finally:
            if self.chrome:
                self.chrome.end()


def main():
    path = os.environ.get("LECTOR_WEB") or os.path.join(os.environ.get("XDG_RUNTIME_DIR") or "/tmp", "lector-chrome.sock")
    data = os.environ.get("XDG_DATA_HOME") or os.path.expanduser("~/.local/share")
    profile = os.environ.get("LECTOR_CHROME_PROFILE") or os.path.join(data, "lector", "chrome")
    # Each window starts a helper of its own, which unlinks the name once its window came.
    if os.path.exists(path):
        os.unlink(path)
    server = socket.socket(socket.AF_UNIX)
    old = os.umask(0o077)
    server.bind(path)
    os.umask(old)
    server.listen(1)
    if "--background" in sys.argv:
        if os.fork() != 0:
            os._exit(0)
        os.setsid()
    server.settimeout(60)
    try:
        conn, _ = server.accept()
    except socket.timeout:
        return
    finally:
        # One window for each helper: the socket's name is free for the next.
        os.unlink(path)
    conn.settimeout(None)
    Helper(conn, profile).run()


if __name__ == "__main__":
    main()
