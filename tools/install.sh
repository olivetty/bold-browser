#!/bin/bash
# Builds lector and installs it for this user, as one more version beside those that are there: tools/install.sh
# The next start takes it, and goes back to the one before if it fails. Only the sandbox's permission needs root, once.
set -euo pipefail
cd "$(dirname "$0")/.."

# On a Mac it is one application, moved among the others: tools/install.sh [FOLDER]
if [ "$(uname)" = Darwin ]; then
    app="${1:-/Applications}/lector.app"
    # Chromium starts more of its processes from there for as long as it runs: they must stay of one version.
    ! pgrep -qf "^$app/Contents/MacOS/lector" || { echo "install: lector runs. Quit it with Cmd + Q, then try again." >&2; exit 1; }
    tools/mac.sh
    rm -rf "$app"
    mv dist/lector.app "$app"
    echo "Installed: $app. At its first start macOS asks for your password, for the key that keeps your cookies."
    exit
fi

lib="$HOME/.local/lib/lector"
bin="$HOME/.local/bin/lector"
share="${XDG_DATA_HOME:-$HOME/.local/share}"

cargo build --release --workspace
built="${CARGO_TARGET_DIR:-target}/release"
# Chromium: where CEF_PATH says, or where the build has just downloaded it.
cef="${CEF_PATH:-}"
[ -n "$cef" ] || cef=$(dirname "$(find "$built/build" -name libcef.so -path '*cef*' -printf '%T@ %p\n' | sort -rn | head -1 | cut -d' ' -f2-)")
[ -f "$cef/libcef.so" ] || { echo "install: no libcef.so in \"$cef\"" >&2; exit 1; }

# After the release it was made from, and before the next one.
release=$(sed -n '/^\[workspace.package\]/,/^$/s/^version = "\(.*\)"/\1/p' Cargo.toml)
mkdir -p "$lib/versions" "$(dirname "$bin")" "$share/applications"
last=$(ls "$lib/versions" | sed -n "s/^$release+\([0-9]*\)$/\1/p" | sort -n | tail -1)
version="$release+$((${last:-0} + 1))"
new="$lib/versions/.$version"
rm -rf "$new"
tools/gather.sh "$built" "$cef" "$new"
# What the last one has too is kept once on the disk.
if [ -n "$last" ]; then
    (cd "$new" && find . -type f) | while read -r file; do
        ! cmp -s "$new/$file" "$lib/versions/$release+$last/$file" || ln -f "$lib/versions/$release+$last/$file" "$new/$file"
    done
fi
# lector before 0.3 was in this folder itself. One that still runs from there needs its files.
if [ -z "$(find /proc/[0-9]*/exe -maxdepth 0 -lname "$lib/lector*" 2>/dev/null)" ]; then
    find "$lib" -mindepth 1 -maxdepth 1 ! -name versions ! -name state ! -name 'lector-start*' -exec rm -rf {} +
fi
"$built/lector-seal" --list "$new" "$version"
mv "$new" "$lib/versions/$version"
install -m755 "$built/lector-start" "$lib/lector-start.new"
mv "$lib/lector-start.new" "$lib/lector-start"
ln -sf "$lib/lector-start" "$bin"

for size in 48 128 256 512; do
    install -Dm644 "data/icon/lector-$size.png" "$share/icons/hicolor/${size}x$size/apps/lector.png"
done
sed "s|@BIN@|$bin|" data/lector.desktop > "$share/applications/lector.desktop"
gtk-update-icon-cache -qtf "$share/icons/hicolor" 2>/dev/null || true
update-desktop-database -q "$share/applications" 2>/dev/null || true
echo "Installed lector $version in $lib."

if [ "$(cat /proc/sys/kernel/apparmor_restrict_unprivileged_userns 2>/dev/null || echo 0)" = 1 ] && ! cmp -s data/lector.apparmor /etc/apparmor.d/lector; then
    echo "Ubuntu needs a permission for the sandbox, once: this asks for your password and writes /etc/apparmor.d/lector."
    sudo install -m644 data/lector.apparmor /etc/apparmor.d/lector
    sudo apparmor_parser -r /etc/apparmor.d/lector
fi
echo "Ready: open lector from its icon."
