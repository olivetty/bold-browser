#!/bin/bash
# Builds lector and installs it for this user, with its icon. Run it again to update. Only the sandbox's permission
# needs root, once.
set -euo pipefail
cd "$(dirname "$0")/.."

lib="$HOME/.local/lib/lector"
bin="$HOME/.local/bin/lector"
share="${XDG_DATA_HOME:-$HOME/.local/share}"
profile=/etc/apparmor.d/lector

cargo build --release
target="${CARGO_TARGET_DIR:-target}/release"
# Chromium: where CEF_PATH says, or where the build has just downloaded it.
cef="${CEF_PATH:-}"
[ -n "$cef" ] || cef=$(dirname "$(find "$target/build" -name libcef.so -path '*cef*' -printf '%T@ %p\n' | sort -rn | head -1 | cut -d' ' -f2-)")
[ -f "$cef/libcef.so" ] || { echo "install: no libcef.so in \"$cef\"" >&2; exit 1; }

# Into a new folder, swapped at the end: a lector that is running keeps its own files.
new="$lib.new"
rm -rf "$new"
mkdir -p "$new/locales" "$(dirname "$bin")" "$share/applications"
cp "$target/lector" "$cef"/{icudtl.dat,v8_context_snapshot.bin,vk_swiftshader_icd.json,CREDITS.html} "$cef"/*.pak "$new/"
strip -o "$new/libcef.so" "$cef/libcef.so"
strip -o "$new/libvk_swiftshader.so" "$cef/libvk_swiftshader.so"
strip -o "$new/libvulkan.so.1" "$cef/libvulkan.so.1"
cp "$cef"/locales/*.pak "$new/locales/"
rm -rf "$lib.old"
[ ! -e "$lib" ] || mv "$lib" "$lib.old"
mv "$new" "$lib"
rm -rf "$lib.old"
ln -sf "$lib/lector" "$bin"

for size in 48 128 256 512; do
    install -Dm644 "data/icon/lector-$size.png" "$share/icons/hicolor/${size}x$size/apps/lector.png"
done
sed "s|@BIN@|$bin|" data/lector.desktop > "$share/applications/lector.desktop"
# What lector before 0.2 installed.
rm -f "$HOME"/.local/bin/lector-{chrome,launch,web} "$share/icons/hicolor/scalable/apps/lector.svg"
gtk-update-icon-cache -qtf "$share/icons/hicolor" 2>/dev/null || true
update-desktop-database -q "$share/applications" 2>/dev/null || true
echo "Installed in $lib ($(du -sh "$lib" | cut -f1))."

if [ "$(cat /proc/sys/kernel/apparmor_restrict_unprivileged_userns 2>/dev/null || echo 0)" = 1 ]; then
    wanted=$(sed "s|@LIB@|$lib|" data/lector.apparmor)
    if [ "$(cat $profile 2>/dev/null)" != "$wanted" ]; then
        echo "Ubuntu needs a permission for the sandbox, once: this asks for your password and writes $profile."
        echo "$wanted" | sudo tee $profile > /dev/null
        sudo apparmor_parser -r $profile
    fi
fi
echo "Ready: open lector from its icon."
