# Copyright 2026 olivetty (https://github.com/olivetty)
# SPDX-License-Identifier: AGPL-3.0-only
"""lector's reader: WebKit, hidden, as the last tool. lector shows every page itself, as a book reader does: its text
from top to bottom, with its links. It fetches the page itself first; then asks here (`read TAB URL`), and the page
is loaded in a WebKit view that is never on screen, its scripts run, and what goes back to lector is the article that
Mozilla's Readability finds in it (the reader view of Firefox and GNOME Web), or the whole page after its scripts
when Readability says it holds no article. lector turns that into its Markdown, in place of its own fetch, and the
view goes (docs/WEBKIT.md, "WebKit hidden: lector's reader").

A view needs a window that shows for its page to run as on screen: in a window never shown, WebKit tells the page
that it is hidden and slows it (measured on Xvfb: 8 timer ticks and 1 frame in 2 s, against 164 and 126 shown). An
offscreen window counts as shown, and draws nothing on the screen."""
import hashlib
import os
import sys

import gi

gi.require_version("Gtk", "3.0")
gi.require_version("WebKit2", "4.1")
from gi.repository import GLib, Gtk, WebKit2  # noqa: E402

from . import drive  # noqa: E402

# The size of a desktop browser's page: sites choose their layout by it.
SIZE = (1280, 900)
# When the page is taken, in ms after its load ended: pages that fill themselves later are taken again, and only a
# change is sent. After the last, the view goes and its web process with it.
TAKES = (300, 1500, 5000)
# A page that never ends loading is taken anyway after this long, then let go.
LONGEST = 20000
# The article is sent only if it holds at least this share of the text the page shows; else the whole page. On a
# home page or a list Readability keeps one piece: measured on 50 pages, its article had much less text than lector's
# own fetch on 23 (techcrunch.com 1,722 characters against 23,634), and the owner wants all of a page's text.
SHARE = 0.6

FOLDER = os.path.join(os.path.dirname(os.path.abspath(__file__)), "readability")


def readability():
    """Readability's two files (readability/README.md says where they come from)."""
    parts = []
    for name in ("Readability-readerable.js", "Readability.js"):
        with open(os.path.join(FOLDER, name), encoding="utf-8") as f:
            parts.append(f.read())
    return "\n".join(parts)


# Run in lector's own script world, which the page's scripts cannot see or change. Readability works on a copy of
# the document and makes its links and pictures absolute. The first line says what came, an article or the page, and
# the article's share of the page's text (letters and signs, without spaces).
TAKE = readability() + r"""
;(function () {
  var page = function (share) { return "page " + share + "\n" + document.documentElement.outerHTML; };
  var letters = function (s) { return String(s || "").replace(/\s+/g, "").length; };
  try {
    if (!isProbablyReaderable(document)) return page("-");
    var a = new Readability(document.cloneNode(true)).parse();
    if (!a || !a.content) return page("-");
    var all = letters(document.body && document.body.innerText);
    var share = (all ? Math.min(1, letters(a.textContent) / all) : 1).toFixed(2);
    if (share < SHARE) return page(share);
    var esc = function (s) { return String(s || "").replace(/&/g, "&amp;").replace(/</g, "&lt;"); };
    return "article " + share + "\n<!DOCTYPE html><html><head><title>" + esc(a.title) + "</title></head><body>" +
      "<article><h1>" + esc(a.title) + "</h1>" + (a.byline ? "<p><em>" + esc(a.byline) + "</em></p>" : "") +
      a.content + "</article></body></html>";
  } catch (e) {
    return page("-");
  }
})()
""".replace("SHARE", repr(SHARE))


def read(win, tab, url):
    """Loads `url` for lector's tab `tab` (a number that lector gives each reading), in a view of its own."""
    if tab in win.views:
        win.drop(tab)
    v = WebKit2.WebView(web_context=win.helper.context, user_content_manager=win.helper.content)
    v.set_is_muted(True)
    s = v.get_settings()
    if os.environ.get("LR_IMAGES") == "0":
        s.set_auto_load_images(False)
    if os.environ.get("LR_MEDIA") == "0":
        s.set_enable_media(False); s.set_enable_mediasource(False); s.set_enable_webaudio(False)
        s.set_enable_webgl(False); s.set_enable_media_stream(False); s.set_enable_encrypted_media(False)
    holder = Gtk.OffscreenWindow()
    holder.set_default_size(*SIZE)
    holder.add(v)
    holder.show_all()
    win.views[tab] = v
    v.connect("load-changed", loaded, win, tab)
    v.connect("load-failed", win.load_failed, tab)
    v.connect("notify::title", lambda *a: win.state(tab))
    # A hidden page opens no window and closes no tab of lector's.
    v.connect("create", lambda *a: None)
    v.connect("close", lambda view: win.drop(tab) if win.views.get(tab) is view else None)
    drive.record(win, tab, v)
    v.load_uri(url)
    GLib.timeout_add(LONGEST, lambda: (take(win, tab, v, True), False)[1])


def loaded(v, event, win, tab):
    if event != WebKit2.LoadEvent.FINISHED:
        return
    for k, ms in enumerate(TAKES):
        GLib.timeout_add(ms, lambda last=(k == len(TAKES) - 1): (take(win, tab, v, last), False)[1])


def take(win, tab, v, last):
    if win.views.get(tab) is not v:
        return
    v.evaluate_javascript(TAKE, -1, drive.WORLD, None, None, taken, (win, tab, last))


def taken(v, result, data):
    win, tab, last = data
    try:
        text = v.evaluate_javascript_finish(result).to_string()
    except GLib.Error as e:
        text = None
        print("lector-web: reading %s failed: %s" % (v.get_uri(), e.message), file=sys.stderr, flush=True)
    if win.views.get(tab) is not v:
        return
    if text is not None and win.conn is not None:
        head, _, html = text.partition("\n")
        kind, _, share = head.partition(" ")
        body = html.encode("utf-8", "replace")
        uri = v.get_uri() or ""
        digest = hashlib.sha256(uri.encode() + b"\0" + body).digest()
        if win.sent.get(tab) != digest:
            win.sent[tab] = digest
            print("lector-web: read %s: %s, %d KB (the article's share of its text: %s)"
                  % (uri, "the article" if kind == "article" else "the whole page", len(body) // 1024, share),
                  file=sys.stderr, flush=True)
            win.send(["html", tab, uri, len(body)], body)
    if last:
        win.drop(tab)
