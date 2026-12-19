#!/usr/bin/env bash
# Copyright 2026 olivetty (https://github.com/olivetty)
# SPDX-License-Identifier: AGPL-3.0-only
#
# Puts lector in this user's application menu, as the Desktop Entry spec says (docs/WINDOW.md, "An icon"):
#   ~/.local/bin/lector                                   the proved build, bazel-bin/lector
#   ~/.local/share/applications/lector.desktop            the launcher: lector --window, and Develop (tools/dev.sh)
#   ~/.local/share/icons/hicolor/scalable/apps/lector.svg the icon
# Nothing outside the home folder changes.
#
#   tools/install.sh            install, or update after a new build
#   tools/install.sh --remove   take the three files away
set -eu
cd "$(dirname "$0")/.."
repo=$(pwd)
data=${XDG_DATA_HOME:-$HOME/.local/share}
bin=$HOME/.local/bin/lector
entry=$data/applications/lector.desktop
icon=$data/icons/hicolor/scalable/apps/lector.svg
if [ "${1:-}" = --remove ]; then
    rm -f "$bin" "$entry" "$icon"
    command -v update-desktop-database > /dev/null && update-desktop-database "$data/applications" 2> /dev/null || true
    echo "lector: removed $bin, $entry and $icon"
    exit 0
fi
if [ ! -x bazel-bin/lector ]; then
    echo "lector: no proved build yet; run: bazel build //:lector" >&2
    exit 1
fi
mkdir -p "$(dirname "$bin")" "$(dirname "$entry")" "$(dirname "$icon")"
cp -L bazel-bin/lector "$bin.new" && chmod 755 "$bin.new" && mv "$bin.new" "$bin"
cp data/lector.svg "$icon"
sed -e "s|@BIN@|$bin|g" -e "s|@REPO@|$repo|g" data/lector.desktop > "$entry.new" && mv "$entry.new" "$entry"
command -v desktop-file-validate > /dev/null && desktop-file-validate "$entry"
command -v update-desktop-database > /dev/null && update-desktop-database "$data/applications" 2> /dev/null || true
touch "$data/icons/hicolor"
echo "lector: installed $bin ($(sha256sum < "$bin" | cut -c1-12)), $entry and $icon"
