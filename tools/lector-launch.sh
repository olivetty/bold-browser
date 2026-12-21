#!/bin/sh
# Copyright 2026 olivetty (https://github.com/olivetty)
# SPDX-License-Identifier: AGPL-3.0-only
#
# What lector's icon runs (data/lector.desktop): starts lector-web, the Human view through WebKit (docs/WEBKIT.md),
# unless one listens already, then runs the command it is given: lector's window, or the development loop. lector
# cannot start a program itself (Rattle's standard library has no exec), so the helper starts here. The helper
# returns as soon as its socket listens, so the window does not wait for WebKit to load. Without Python, GTK 3 or
# WebKitGTK 4.1 the helper does not start, and lector shows its own Human view.
#
#   lector-launch ~/.local/bin/lector --window [URL]
#   lector-launch tools/dev.sh
here=$(dirname "$(readlink -f "$0")")
# The Human view is Google Chrome, held by lector-chrome (the owner, 2026-12-22); LECTOR_HUMAN=webkit, or a machine
# without Chrome, gets lector's reader with WebKit hidden, as below.
chrome=$here/lector-chrome
[ -f "$chrome" ] || chrome=$here/lector-chrome.py
if [ "${LECTOR_HUMAN:-chrome}" = chrome ] && [ "${LECTOR_WEB:-}" != off ] && [ -f "$chrome" ] &&
    command -v google-chrome > /dev/null && python3 -I -c 'import Xlib' 2> /dev/null; then
    export LECTOR_WEB="${XDG_RUNTIME_DIR:-/tmp}/lector-chrome.sock" LECTOR_WEB_SHOW=1
    python3 -I "$chrome" --background || true
    exec "$@"
fi
helper=$here/lector-web
[ -f "$helper" ] || helper=$here/lector-web.py
if [ -f "$helper" ] && command -v python3 > /dev/null; then
    python3 -I "$helper" --background || true
fi
exec "$@"
