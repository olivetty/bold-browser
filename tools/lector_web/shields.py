# Copyright 2026 olivetty (https://github.com/olivetty)
# SPDX-License-Identifier: AGPL-3.0-only
"""lector-web's shields: ads and trackers blocked in every view (docs/SHIELDS.md). Imported once GTK and WebKit are
loaded (load_toolkit in lector-web.py)."""
import os
import sys
import threading
import time
import urllib.request

from gi.repository import GLib, WebKit2

# Ads and trackers, blocked as GNOME Web blocks them (its "content-filters" default): uBlock Origin's lists (EasyList,
# EasyPrivacy, Peter Lowe's, uBlock's own) made into WebKit content blockers by github.com/bnema/ublock-webkit-filters,
# rebuilt each day and split at 150,000 rules, WebKit's limit for one list. Fetched again after a day, as GNOME Web does.
SHIELDS = (
    "https://github.com/bnema/ublock-webkit-filters/releases/latest/download/combined-part1.json",
    "https://github.com/bnema/ublock-webkit-filters/releases/latest/download/combined-part2.json",
)
SHIELDS_EVERY = 24 * 60 * 60


def cache_folder():
    return os.path.join(os.environ.get("XDG_CACHE_HOME") or os.path.expanduser("~/.cache"), "lector", "web")


class Shields:
    """Ads and trackers blocked in every view, as Brave does by default. WebKit compiles each list once into a
    content blocker (WebKitUserContentFilterStore), kept in the cache folder; the lists are fetched again after a day,
    and until a new one is compiled the old one keeps working. LECTOR_WEB_SHIELDS=off blocks nothing."""

    def __init__(self, content):
        self.content = content
        self.folder = os.path.join(cache_folder(), "shields")
        os.makedirs(self.folder, exist_ok=True)
        self.store = WebKit2.UserContentFilterStore.new(self.folder)
        for k, url in enumerate(SHIELDS):
            name = "list%d" % (k + 1)
            self.store.load(name, None, self.loaded, (name, url))

    def say(self, text):
        print("lector-web: shields: " + text, file=sys.stderr, flush=True)

    def stamp(self, name):
        return os.path.join(self.folder, name + ".fetched")

    def loaded(self, store, result, data):
        name, url = data
        try:
            self.content.add_filter(store.load_finish(result))
            self.say(name + " in use, as compiled before")
            fresh = time.time() - os.path.getmtime(self.stamp(name)) < SHIELDS_EVERY
        except (GLib.Error, OSError):
            fresh = False
        if not fresh:
            threading.Thread(target=self.fetch, args=(name, url), daemon=True).start()

    def fetch(self, name, url):
        start = time.time()
        try:
            with urllib.request.urlopen(url, timeout=120) as answer:
                rules = answer.read()
        except Exception as e:  # noqa: BLE001 - offline, or the list moved: keep what was compiled before
            GLib.idle_add(self.say, "%s not fetched (%s); the one compiled before stays" % (name, e))
            return
        GLib.idle_add(self.compile, name, rules, time.time() - start)

    def compile(self, name, rules, took):
        self.say("%s fetched, %d bytes in %.1f s; compiling" % (name, len(rules), took))
        self.store.save(name, GLib.Bytes.new(rules), None, self.saved, (name, time.time()))
        return False

    def saved(self, store, result, data):
        name, start = data
        try:
            blocker = store.save_finish(result)
        except GLib.Error as e:
            self.say("%s did not compile: %s" % (name, e.message))
            return
        self.content.remove_filter_by_id(name)
        self.content.add_filter(blocker)
        with open(self.stamp(name), "w"):
            pass
        self.say("%s compiled in %.1f s and in use" % (name, time.time() - start))
