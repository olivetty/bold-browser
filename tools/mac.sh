#!/bin/bash
# Builds Bold and makes dist/The Bold Browser.app, on a Mac: CEF_PATH=~/cef-build tools/mac.sh
# BOLD_VERSION is another version than that of Cargo.toml, as tools/install.sh gives. It is signed for this computer only. To give it to others it needs a signature that Apple knows.
set -euo pipefail
cd "$(dirname "$0")/.."

cargo build --release --package bold --package bold-card --package bold-keeper
built="${CARGO_TARGET_DIR:-target}/release"
framework="Chromium Embedded Framework.framework"
# Chromium: where CEF_PATH says, or where the build has just downloaded it.
cef=$(dirname "$(find ${CEF_PATH:+"$CEF_PATH"} "$built/build" -type d -name "$framework" -prune -print 2>/dev/null | head -1)")
[ -d "$cef/$framework" ] || { echo "mac: no Chromium in \"${CEF_PATH:-$built/build}\"" >&2; exit 1; }
version=$(sed -n '/^\[workspace.package\]/,/^$/s/^version = "\(.*\)"/\1/p' Cargo.toml)
id=net.boldbrowser.bold
app="dist/The Bold Browser.app"
new=dist/.new.app
rm -rf "$new"

# One application: FOLDER NAME ID [PROGRAM]. A copy costs no room on the disk (`cp -c`).
make() {
    mkdir -p "$1/Contents/MacOS"
    cp -c "$built/${4:-bold}" "$1/Contents/MacOS/$2"
    sed "s|@NAME@|$2|; s|@ID@|$3|; s|@VERSION@|$version|" data/mac/Info.plist > "$1/Contents/Info.plist"
}

make "$new" bold "$id"
cp -c "$built/bold-start" "$new/Contents/MacOS/"
# What its updates go by.
plutil -insert BoldVersion -string "${BOLD_VERSION:-$version}" "$new/Contents/Info.plist"
# In the menu bar, and in the Dock.
plutil -replace CFBundleName -string "Bold" "$new/Contents/Info.plist"
plutil -replace CFBundleDisplayName -string "The Bold Browser" "$new/Contents/Info.plist"
# What it opens from other programs; its helpers open nothing.
plutil -insert CFBundleURLTypes -json '[{"CFBundleURLName": "Web page", "CFBundleTypeRole": "Viewer", "CFBundleURLSchemes": ["http", "https"]}]' "$new/Contents/Info.plist"
plutil -insert CFBundleDocumentTypes -json '[{"CFBundleTypeName": "Web page", "CFBundleTypeRole": "Viewer", "LSHandlerRank": "Alternate", "LSItemContentTypes": ["public.html", "public.xhtml"]}]' "$new/Contents/Info.plist"
mkdir -p "$new/Contents/Resources" "$new/Contents/Frameworks"
cp -Rc "$cef/$framework" "$new/Contents/Frameworks/"
# Chromium looks for these names, each for another kind of process.
for kind in "" " (GPU)" " (Renderer)" " (Plugin)" " (Alerts)"; do
    helper="$new/Contents/Frameworks/bold Helper$kind.app"
    make "$helper" "bold Helper$kind" "$id.helper"
    plutil -insert LSUIElement -bool true "$helper/Contents/Info.plist"
done
card="$new/Contents/Frameworks/bold Card.app"
make "$card" "bold Card" "$id.card" bold-card
plutil -insert LSUIElement -bool true "$card/Contents/Info.plist"

# A square: macOS 26 rounds its corners. The others in data/icon are rounded already.
icons=$(mktemp -d)/bold.iconset
mkdir "$icons"
for size in 16 32 128 256 512; do
    sips -z $size $size data/icon/bold-1024.png --out "$icons/icon_${size}x$size.png" > /dev/null
    sips -z $((size * 2)) $((size * 2)) data/icon/bold-1024.png --out "$icons/icon_${size}x$size@2x.png" > /dev/null
done
iconutil -c icns "$icons" -o "$new/Contents/Resources/bold.icns"
rm -r "$(dirname "$icons")"

# From the inside out: a signature covers what is in it.
codesign --force --sign - "$new/Contents/Frameworks/$framework"/Libraries/*.dylib "$new/Contents/Frameworks/$framework" "$new"/Contents/Frameworks/*.app "$new/Contents/MacOS/bold-start" "$new" 2>&1 | grep -v 'replacing existing signature' || true
codesign --verify --deep --strict "$new"
rm -rf "$app"
mv "$new" "$app"
echo "Ready: $app"
