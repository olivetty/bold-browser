#!/bin/bash
# Builds Bold and installs it for this user, as one more version beside those that are there: tools/install.sh
# The next start takes it, and goes back to the one before if it fails. Only the sandbox's permission needs root, once.
set -euo pipefail
cd "$(dirname "$0")/.."

# On a Mac the versions are apart too, and the application is a copy of one. If Bold runs, it shows Update in a moment.
if [ "$(uname)" = Darwin ]; then
    app="/Applications/The Bold Browser.app"
    own="$HOME/Library/Application Support/bold/app"
    version=$(sed -n '/^\[workspace.package\]/,/^$/s/^version = "\(.*\)"/\1/p' Cargo.toml)
    # After all that are here, or were: one that was bad is known by its number.
    last=$({ ls "$own/versions" "$own/state" 2>/dev/null; plutil -extract BoldVersion raw "$app/Contents/Info.plist" 2>/dev/null || true; } | sed -n "s/^.*$version+\([0-9]*\)$/\1/p" | sort -n | tail -1)
    version="$version+$((${last:-0} + 1))"
    BOLD_VERSION="$version" tools/mac.sh
    new="$own/versions/.$version"
    rm -rf "$new"
    mkdir -p "$new"
    mv "dist/The Bold Browser.app" "$new/"
    built="${CARGO_TARGET_DIR:-target}/release"
    "$built/bold-seal" --list "$new" "$version"
    mv "$new" "$own/versions/$version"
    if [ -x "$app/Contents/MacOS/bold-start" ] && "$app/Contents/MacOS/bold" --look 2> /dev/null; then
        echo "Bold $version is here: press Update in its window, or it starts the next time you open Bold."
    else
        "$built/bold-start" --put "$app"
        echo "Installed: $app, $version."
    fi
    echo "At its first start macOS asks for your password, for the key that keeps your cookies."
    exit
fi

lib="$HOME/.local/lib/bold"
bin="$HOME/.local/bin/bold"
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
"$built/bold-seal" --list "$new" "$version"
mv "$new" "$lib/versions/$version"
install -m755 "$built/bold-start" "$lib/bold-start.new"
mv "$lib/bold-start.new" "$lib/bold-start"
ln -sf "$lib/bold-start" "$bin"
# Its name was lector. That one's icon and command would start it again; its versions stay in ~/.local/lib/lector until they are deleted by hand.
rm -f "$HOME/.local/bin/lector" "$share/applications/lector.desktop"

for size in 48 128 256 512; do
    install -Dm644 "data/icon/bold-$size.png" "$share/icons/hicolor/${size}x$size/apps/bold.png"
done
sed "s|@BIN@|$bin|" data/bold.desktop > "$share/applications/bold.desktop"
gtk-update-icon-cache -qtf "$share/icons/hicolor" 2>/dev/null || true
update-desktop-database -q "$share/applications" 2>/dev/null || true
echo "Installed Bold $version in $lib."

if [ "$(cat /proc/sys/kernel/apparmor_restrict_unprivileged_userns 2>/dev/null || echo 0)" = 1 ] && ! cmp -s data/bold.apparmor /etc/apparmor.d/bold; then
    echo "Ubuntu needs a permission for the sandbox, once: this asks for your password and writes /etc/apparmor.d/bold."
    sudo install -m644 data/bold.apparmor /etc/apparmor.d/bold
    sudo apparmor_parser -r /etc/apparmor.d/bold
fi
echo "Ready: open Bold from its icon."
