#!/usr/bin/env python3
# Copyright 2026 olivetty (https://github.com/olivetty)
# SPDX-License-Identifier: AGPL-3.0-only
"""lector-web: pages as a browser draws them, for lector's Human view.

lector draws its own window and cannot start programs (Rattle's standard library has no fork or exec), so this
helper runs beside it. It listens on a Unix socket, $LECTOR_WEB or else $XDG_RUNTIME_DIR/lector-web.sock (or the
socket that systemd passes it). lector shows every page itself, and asks here only to read one (`read`): the page
is loaded in a view never on screen, and its article or its HTML after its scripts ran goes back to lector, which
turns it into its Markdown (lector_web/reader.py). With LECTOR_WEB_SHOW=1 lector shows WebKit's own view instead:
for each window that connects the helper puts a GtkPlug inside a window that lector made for it (XEmbed), with one
WebKitGTK view for each tab shown, at most MAX_VIEWS of them.

None of this is proved. WebKitGTK is the engine of GNOME Web, and the same WebKit as Safari's; lector's own window,
network and Markdown stay in proved Rattle, in their own process.

The protocol: lines of fields split by tabs, ended by a newline, as UTF-8. Text in a field has no tab or newline.
  lector to the helper: read TAB URL | embed WINDOW SCALE | show TAB URL | go TAB URL | back TAB | forward TAB | reload TAB |
                        stop TAB | close TAB | html TAB
  the helper to lector: hello VERSION | state TAB LOADING BACK FORWARD URI TITLE | failed TAB URI WHY |
                        newtab URL TAB (a page opened a window, whose view is TAB already) |
                        closetab TAB OPENER (a page closed its own window) |
                        html TAB URI LENGTH, then LENGTH bytes of HTML
"""
import hashlib
import os
import re
import sys

# The parts of this helper, in lector_web/: beside this file in the repository, and in ~/.local/lib/lector when
# installed (tools/install.sh).
_here = os.path.dirname(os.path.realpath(__file__))
for _place in (_here, os.path.join(os.path.dirname(_here), "lib", "lector")):
    if os.path.isfile(os.path.join(_place, "lector_web", "start.py")):
        sys.path.insert(0, _place)
        break
from lector_web import start  # noqa: E402

start.mark(os.path.abspath(__file__))

# XEmbed exists only on X11, and lector's window is an X11 window: also under Wayland, through Xwayland.
os.environ["GDK_BACKEND"] = "x11"

# GTK and WebKit, loaded by load_toolkit() once the socket listens, and the shields, which need them.
Gdk = GLib = Gtk = WebKit2 = None
shields = drive = None

VERSION = "1"
MAX_VIEWS = 8
# The page as the person sees it, with its doctype, which the DOM keeps apart from the root element.
OUTER = "(document.doctype ? '<!DOCTYPE ' + document.doctype.name + '>' : '') + document.documentElement.outerHTML"
# The numbers of tabs that a page opened (window.open): far above lector's own, which count from 1.
POPUP_TABS = 1 << 32
# The colour behind the page: where WebKit has not painted yet (a fast scroll) or between its tiles, the view shows
# its own background, white unless set. Set to the page's own colour, as Chrome fills the places it has not painted.
BACKGROUND = ("(function(){function c(e){return e?getComputedStyle(e).backgroundColor:''}"
              "return c(document.documentElement)+'|'+c(document.body)})()")
# Where a page is scrolled to, when its tab is left.
PLACE = "scrollX + ',' + scrollY"
# How long a helper waits for its first lector window, in seconds.
ALONE = 60
# After a page finished loading its scripts may still be filling it: look again after these many milliseconds.
LATER = (1500, 5000)


def clean(text):
    """A field: no tab, newline or other control character."""
    return "".join(c if c >= " " else " " for c in (text or ""))


def web_context(ephemeral):
    if ephemeral:
        manager = WebKit2.WebsiteDataManager.new_ephemeral()
    else:
        data = os.path.join(os.environ.get("XDG_DATA_HOME") or os.path.expanduser("~/.local/share"), "lector", "web")
        cache = shields.cache_folder()
        os.makedirs(data, exist_ok=True)
        manager = WebKit2.WebsiteDataManager(base_data_directory=data, base_cache_directory=cache)
        cookies = manager.get_cookie_manager()
        cookies.set_persistent_storage(os.path.join(data, "cookies.sqlite"), WebKit2.CookiePersistentStorage.SQLITE)
    return WebKit2.WebContext.new_with_website_data_manager(manager)


class Window:
    """One lector window: its socket, its plug, and the views of its tabs."""

    def __init__(self, helper, conn):
        self.helper = helper
        self.conn = conn
        self.input = b""
        self.plug = None
        self.stack = None
        self.scale = 1.0
        self.views = {}
        self.order = []
        self.shown = None
        # The tabs left: WebKit's session state (history, and the place on each page) and the address, kept to
        # load the tab again when it comes back; its web process, memory and graphics memory are freed.
        self.asleep = {}
        self.sent = {}
        # The tab whose page opened each popup's tab, and how many popups came.
        self.openers = {}
        self.popups = 0
        # Each tab's network requests, once an agent asked for them (drive.py).
        self.network = {}
        self.watch = GLib.io_add_watch(conn.fileno(), GLib.IO_IN | GLib.IO_HUP | GLib.IO_ERR, self.readable)
        self.send(["hello", VERSION])

    def send(self, fields, body=None):
        line = "\t".join(clean(str(f)) for f in fields).encode("utf-8") + b"\n"
        try:
            self.conn.sendall(line + (body or b""))
        except OSError:
            self.close()

    def readable(self, fd, condition):
        try:
            data = self.conn.recv(65536)
        except OSError:
            data = b""
        if not data:
            self.close()
            return False
        self.input += data
        while b"\n" in self.input:
            line, rest = self.input.split(b"\n", 1)
            f = line.decode("utf-8", "replace").split("\t")
            if f[0] == "ask":
                # A question from an agent that drives lector's window (lector_web/drive.py): a body follows.
                length = int(f[-1]) if f[-1].isdigit() else 0
                if len(rest) < length:
                    break
                self.input = rest[length:]
                if len(f) >= 5:
                    drive.ask(self, f[1], f[2], f[3], f[4:-1], rest[:length])
                continue
            self.input = rest
            self.command(f)
        return True

    def close(self):
        if self.conn is None:
            return
        try:
            self.conn.close()
        except OSError:
            pass
        self.conn = None
        if self.plug is not None:
            # When lector's window is gone the plug's window went with it, and the X server answers GTK's last
            # requests with BadWindow: GDK must not take that for a reason to end the helper, and with it every
            # other window's pages.
            Gdk.error_trap_push()
            self.plug.destroy()
            Gdk.flush()
            Gdk.error_trap_pop_ignored()
        # The pages being read hidden (reader.py) are in offscreen windows of their own.
        for v in self.views.values():
            holder = v.get_parent()
            if isinstance(holder, Gtk.OffscreenWindow):
                holder.destroy()
        self.views.clear()
        self.asleep.clear()
        self.helper.closed(self)

    def command(self, f):
        what = f[0]
        tab = f[1] if len(f) > 1 else ""
        if what == "embed" and len(f) >= 2:
            self.embed(int(f[1]), float(f[2]) if len(f) > 2 else 1.0)
        elif what == "show" and len(f) >= 3:
            self.show(tab, f[2])
        elif what == "read" and len(f) >= 3:
            reader.read(self, tab, f[2])
        elif what == "go" and len(f) >= 3:
            self.show(tab, "")
            self.views[tab].load_uri(f[2])
        elif what in ("back", "forward", "reload", "stop", "html") and tab in self.views:
            v = self.views[tab]
            if what == "back":
                v.go_back()
            elif what == "forward":
                v.go_forward()
            elif what == "reload":
                v.reload()
            elif what == "stop":
                v.stop_loading()
            else:
                self.grab(tab, True)
        elif what == "close":
            self.asleep.pop(tab, None)
            if tab in self.views:
                self.drop(tab)

    def embed(self, window, scale):
        self.scale = scale
        self.plug = Gtk.Plug.new(window)
        self.stack = Gtk.Stack()
        self.plug.add(self.stack)
        self.plug.show_all()

    def show(self, tab, url):
        if tab not in self.views:
            self.make(tab)
            self.wake(tab, url)
        if tab in self.order:
            self.order.remove(tab)
        self.order.append(tab)
        while len(self.order) > MAX_VIEWS:
            self.drop(self.order[0])
        self.stack.set_visible_child_name(tab)
        self.shown = tab
        self.state(tab)
        self.settle()

    def wake(self, tab, url):
        """Loads a tab: where it was left, with its history, if it was left at the address lector shows."""
        v = self.views[tab]
        kept = self.asleep.pop(tab, None)
        if kept is not None and (not url or kept[1] == url):
            v.restore_session_state(kept[0])
            item = v.get_back_forward_list().get_current_item()
            if item is not None:
                if kept[2] and kept[2] != (0, 0):
                    def loaded(view, event):
                        if event == WebKit2.LoadEvent.FINISHED:
                            view.disconnect_by_func(loaded)
                            self.replace_at(view, kept[2], 3)
                    v.connect("load-changed", loaded)
                v.go_to_back_forward_list_item(item)
                return
        if url:
            v.load_uri(url)

    def settle(self):
        """Frees every tab not shown, as soon as it is left (the owner: "imediat ce pleaca pe alt tab"), keeping its
        session state to load it again. Kept: the tab shown, the tabs it opened and the one that opened it (a
        sign-in popup talks to its opener), and a tab that plays sound. LECTOR_WEB_KEEP_TABS=1 keeps them all."""
        if os.environ.get("LECTOR_WEB_KEEP_TABS") == "1" or self.shown is None:
            return
        keep = {self.shown}
        tab = self.shown
        while tab in self.openers:
            tab = self.openers[tab]
            keep.add(tab)
        keep.update(t for t, opener in self.openers.items() if opener in keep)
        for tab in list(self.views):
            if tab not in keep and not self.views[tab].is_playing_audio():
                self.sleep(tab)

    def sleep(self, tab):
        # WebKit notes the place on the page in its history a moment after a scroll: ask the page itself.
        self.views[tab].evaluate_javascript(PLACE, -1, None, None, None, self.slept, tab)

    def slept(self, v, result, tab):
        try:
            at = tuple(int(float(n)) for n in v.evaluate_javascript_finish(result).to_string().split(","))
        except (GLib.Error, ValueError):
            at = None
        if self.views.get(tab) is not v or tab == self.shown:
            return
        kept = (v.get_session_state(), v.get_uri() or "", at)
        self.drop(tab)
        self.asleep[tab] = kept

    def replace_at(self, v, at, tries, last=0):
        """Puts a tab that came back where it was left, if WebKit's history did not. A page still filling itself may
        be too short at first: try again later, unless the person scrolled meanwhile."""
        def placed(view, result, data):
            try:
                now = view.evaluate_javascript_finish(result).to_string()
            except GLib.Error:
                return
            if now not in ("done", "moved") and tries > 1:
                GLib.timeout_add(1500, lambda: (self.replace_at(view, at, tries - 1, int(float(now))), False)[1])
        v.evaluate_javascript("(function(){if(Math.abs(scrollY-%d)<3)return 'done';if(Math.abs(scrollY-%d)>2)return 'moved';"
                              "scrollTo(%d,%d);return String(scrollY)})()" % (at[1], last, at[0], at[1]),
                              -1, None, None, None, placed, None)

    def make(self, tab, v=None):
        if v is None:
            # One content manager for every view, which holds the shields; a page's popups share it already.
            v = WebKit2.WebView(web_context=self.helper.context, user_content_manager=self.helper.content)
        # GTK may draw at another scale than lector: zoom so that the page has lector's size.
        factor = self.plug.get_scale_factor() if self.plug is not None else 1
        if self.scale > factor:
            v.set_zoom_level(self.scale / factor)
        # WebKit's smooth-scroll animation leaves the page at half pixels, which shows the background between its
        # tiles as lines across the page (docs/WEBKIT.md, "White lines while scrolling"). LECTOR_WEB_SMOOTH=1 keeps it.
        if os.environ.get("LECTOR_WEB_SMOOTH") != "1":
            v.get_settings().set_enable_smooth_scrolling(False)
        v.connect("load-changed", self.load_changed, tab)
        v.connect("load-failed", self.load_failed, tab)
        v.connect("notify::title", lambda *a: self.state(tab))
        v.connect("notify::uri", lambda *a: self.state(tab))
        v.connect("notify::is-loading", lambda *a: self.state(tab))
        v.connect("create", self.create, tab)
        v.connect("close", self.closed_by_page, tab)
        drive.record(self, tab, v)
        # Tests that open many pages keep them silent.
        if os.environ.get("LECTOR_WEB_MUTE") == "1":
            v.set_is_muted(True)
        # A tab left while it played sound sleeps when the sound ends.
        v.connect("notify::is-playing-audio", lambda *a: self.settle())
        v.show()
        self.stack.add_named(v, tab)
        self.views[tab] = v

    def drop(self, tab):
        v = self.views.pop(tab, None)
        if tab in self.order:
            self.order.remove(tab)
        self.sent.pop(tab, None)
        self.openers.pop(tab, None)
        self.network.pop(tab, None)
        if v is not None:
            holder = v.get_parent()
            v.destroy()
            # A hidden page's offscreen window (reader.py) goes with it.
            if isinstance(holder, Gtk.OffscreenWindow):
                holder.destroy()

    def state(self, tab):
        v = self.views.get(tab)
        if v is None or self.conn is None:
            return
        self.send(["state", tab, int(v.is_loading()), int(v.can_go_back()), int(v.can_go_forward()),
                   v.get_uri() or "", v.get_title() or ""])

    def load_changed(self, v, event, tab):
        self.state(tab)
        if event == WebKit2.LoadEvent.FINISHED:
            self.grab(tab, False)
            self.underlay(v)
            for ms in LATER:
                GLib.timeout_add(ms, self.later, tab, v)

    def later(self, tab, v):
        if self.views.get(tab) is v and not v.is_loading():
            self.grab(tab, False)
            self.underlay(v)
        return False

    def underlay(self, v):
        v.evaluate_javascript(BACKGROUND, -1, None, None, None, self.underlaid, None)

    def underlaid(self, v, result, data):
        try:
            colours = v.evaluate_javascript_finish(result).to_string().split("|")
        except GLib.Error:
            return
        for colour in colours:
            m = re.fullmatch(r"rgba?\((\d+), (\d+), (\d+)(?:, ([\d.]+))?\)", colour.strip())
            if m and (m.group(4) is None or float(m.group(4)) > 0):
                rgba = Gdk.RGBA()
                rgba.red, rgba.green, rgba.blue = (int(m.group(k)) / 255 for k in (1, 2, 3))
                rgba.alpha = 1.0
                break
        else:
            rgba = Gdk.RGBA()
            rgba.red = rgba.green = rgba.blue = rgba.alpha = 1.0
        if not v.get_background_color().equal(rgba):
            v.set_background_color(rgba)

    def load_failed(self, v, event, uri, error, tab):
        self.send(["failed", tab, uri, error.message if error else ""])
        return False

    def grab(self, tab, always):
        v = self.views.get(tab)
        if v is None:
            return
        v.evaluate_javascript(OUTER, -1, None, None, None, self.grabbed, (tab, always))

    def grabbed(self, v, result, data):
        tab, always = data
        try:
            value = v.evaluate_javascript_finish(result)
        except GLib.Error:
            return
        if self.views.get(tab) is not v or self.conn is None:
            return
        html = value.to_string().encode("utf-8", "replace")
        uri = v.get_uri() or ""
        digest = hashlib.sha256(uri.encode() + b"\0" + html).digest()
        if not always and self.sent.get(tab) == digest:
            return
        self.sent[tab] = digest
        self.send(["html", tab, uri, len(html)], html)

    def create(self, v, action, opener):
        """window.open, and links to a new window. The new view is related to the page that opened it: it shares
        that page's process and is its window.opener, which a sign-in in a popup (Google's, for one) answers when it
        is done. It becomes a tab of lector's when WebKit says that it is ready to show."""
        self.popups += 1
        tab = str(POPUP_TABS + self.popups)
        # Why a page got a window: the owner saw tabs come that nobody asked for (2026-12-20).
        print("lector-web: tab %s asks for a new window, tab %s: %s (%s, mouse button %d, modifiers %#x, %s)" % (
            opener, tab, action.get_request().get_uri(), action.get_navigation_type().value_nick,
            action.get_mouse_button(), action.get_modifiers(),
            "a person's gesture" if action.is_user_gesture() else "no gesture"), file=sys.stderr, flush=True)
        view = WebKit2.WebView(related_view=v)
        self.make(tab, view)
        self.openers[tab] = opener
        asked = action.get_request().get_uri() or ""
        view.connect("ready-to-show", lambda w: self.send(["newtab", w.get_uri() or asked, tab]))
        return view

    def closed_by_page(self, v, tab):
        """The page closed its own window (window.close(), as a sign-in popup does when it is done): lector closes
        its tab and brings back the tab that opened it."""
        opener = self.openers.get(tab, "")
        self.drop(tab)
        self.send(["closetab", tab, opener])


class Helper:
    def __init__(self, server, ephemeral, once):
        self.server = server
        # The helper ends with the last lector window, which frees all it held (the owner: "daca opresti programul
        # eliberezi resursele calculatorului?"); the icon starts it again. LECTOR_WEB_STAY=1 keeps it waiting.
        self.once = once or os.environ.get("LECTOR_WEB_STAY") != "1"
        self.windows = []
        self.ever = False
        self.context = web_context(ephemeral)
        if os.environ.get("LR_CACHE") == "doc":
            self.context.set_cache_model(WebKit2.CacheModel.DOCUMENT_VIEWER)
        self.content = WebKit2.UserContentManager()
        drive.hold(self.content)
        if os.environ.get("LECTOR_WEB_SHIELDS") != "off":
            shields.Shields(self.content)
        GLib.io_add_watch(server.fileno(), GLib.IO_IN, self.accept)
        # A helper that no lector window ever reached (its lector failed to start) does not wait for ever.
        GLib.timeout_add_seconds(ALONE, self.alone)

    def alone(self):
        if self.once and not self.ever:
            print("lector-web: no lector window came in %d s; ending" % ALONE, file=sys.stderr, flush=True)
            Gtk.main_quit()
        return False

    def accept(self, fd, condition):
        conn, _ = self.server.accept()
        window = Window(self, conn)
        # A connection that went at once (another helper looking whether this one listens) is not a window.
        if window.conn is not None:
            self.windows.append(window)
            self.ever = True
        return True

    def closed(self, window):
        # A connection that was no window (a newer helper looking whether this one listens) changes nothing.
        if window not in self.windows:
            return
        self.windows.remove(window)
        if self.once and not self.windows:
            print("lector-web: the last lector window went; ending", file=sys.stderr, flush=True)
            Gtk.main_quit()
        elif not self.windows and start.replaced():
            # A newer helper was installed while this one ran: go, so that the next lector starts that one.
            print("lector-web: replaced on disk; ending with the last window", file=sys.stderr, flush=True)
            Gtk.main_quit()


def load_toolkit():
    """GTK and WebKit take a few hundred milliseconds to load: the socket listens before, so that a lector started
    just after this helper finds it at once, and waits in the socket for the helper to answer."""
    global Gdk, GLib, Gtk, WebKit2, shields, drive, reader
    import gi

    gi.require_version("Gdk", "3.0")
    gi.require_version("Gtk", "3.0")
    gi.require_version("WebKit2", "4.1")
    from gi.repository import Gdk, GLib, Gtk, WebKit2
    from lector_web import drive, reader, shields


def main():
    args = sys.argv[1:]
    if "-h" in args or "--help" in args:
        print("usage: lector-web.py [--ephemeral] [--once] [--background]\n"
              "  --ephemeral   keep no cookies or cache (for tests)\n"
              "  --once        end when the last lector window goes (also the default, unless LECTOR_WEB_STAY=1)\n"
              "  --background  return as soon as the socket listens, and go on in the background; do nothing if\n"
              "                a helper already listens, unless it is older than this file and no lector window\n"
              "                runs: then replace it (what lector's launcher runs)")
        return
    if os.environ.get("LECTOR_WEB") == "off":
        return
    runtime = os.environ.get("XDG_RUNTIME_DIR") or "/tmp"
    path = os.environ.get("LECTOR_WEB") or os.path.join(runtime, "lector-web.sock")
    server = start.listen(path)
    if server is None:
        if "--background" in args:
            return
        sys.exit("lector-web: another helper already listens on " + path)
    if "--background" in args:
        # The parent returns to the launcher, which starts lector: the socket listens already. The child, in a
        # session of its own, serves; it is forked before GTK is loaded, which must not be shared across a fork.
        if os.fork() != 0:
            os._exit(0)
        os.setsid()
    # WebKit painting on the GPU (Skia) took 1.4 to 3.2 GB of the graphics card's memory for one YouTube page, on an
    # NVIDIA card at scale 2; painting on the processor, 178 MB, with the same frame times on a long page
    # (docs/WEBKIT.md). Set before WebKit starts its page processes, which inherit it. LECTOR_WEB_GPU=1 keeps the GPU.
    if os.environ.get("LECTOR_WEB_GPU") != "1":
        os.environ.setdefault("WEBKIT_SKIA_ENABLE_CPU_RENDERING", "1")
    load_toolkit()
    Helper(server, "--ephemeral" in args, "--once" in args)
    print("lector-web: listening on " + path, file=sys.stderr, flush=True)
    Gtk.main()


if __name__ == "__main__":
    main()
