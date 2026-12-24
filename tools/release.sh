#!/bin/bash
# Makes a release: the package that people install once, and the signed files that those who have it update from.
#   CEF_PATH=FOLDER tools/release.sh    leaves them in dist/vVERSION, for tools/publish.sh
# It builds in Ubuntu 22.04, in docker, so that it runs there and on all that is newer. The key that signs is in
# ~/.config/lector-release/key: whoever loses it can send no more updates, and whoever has it can send them for us.
# On a Mac it makes the application, zipped, and its files, for Macs with the same kind of processor. They have a key of their own.
set -euo pipefail
cd "$(dirname "$0")/.."

if [ "$(uname)" = Darwin ]; then
    key="${BOLD_RELEASE_KEY:-$HOME/.config/bold-release/key-mac}"
    [ -f "$key" ] || { echo "release: no key in $key" >&2; exit 1; }
    version="${BOLD_VERSION:-$(sed -n '/^\[workspace.package\]/,/^$/s/^version = "\(.*\)"/\1/p' Cargo.toml)}"
    out="${BOLD_DIST:-$PWD/dist}/v$version-mac"
    [ ! -e "$out" ] || { echo "release: $out is there already" >&2; exit 1; }
    # Apart from the everyday build: without the names of folders on this computer, which the compilers write in.
    export CARGO_TARGET_DIR="$PWD/target/mac" RUSTFLAGS="--remap-path-prefix=$HOME=." CFLAGS="-ffile-prefix-map=$HOME=." CXXFLAGS="-ffile-prefix-map=$HOME=."
    BOLD_VERSION="$version" tools/mac.sh
    tree="$out.new/tree"
    rm -rf "$out.new"
    mkdir -p "$tree"
    mv "dist/The Bold Browser.app" "$tree/"
    "$CARGO_TARGET_DIR/release/bold-seal" --release "$tree" "$version" "$key" "$out.new"
    ditto -c -k --keepParent "$tree/The Bold Browser.app" "$out.new/The.Bold.Browser.zip"
    rm -r "$tree"
    mv "$out.new" "$out"
    echo "Ready: $out. To publish it: tools/publish.sh $version"
    exit
fi

cef=$(realpath "${CEF_PATH:?made by tools/chromium.sh: the ready-made one has no H.264 and AAC}")
key="${BOLD_RELEASE_KEY:-$HOME/.config/lector-release/key}"
[ -f "$key" ] || { echo "release: no key in $key" >&2; exit 1; }
version="${BOLD_VERSION:-$(sed -n '/^\[workspace.package\]/,/^$/s/^version = "\(.*\)"/\1/p' Cargo.toml)}"
work="$PWD/target/ubuntu-22.04"
dist="${BOLD_DIST:-$PWD/dist}"
out="$dist/v$version"
[ ! -e "$out" ] || { echo "release: $out is there already" >&2; exit 1; }
mkdir -p "$work" "$dist"

docker build -q -t bold-build - <<'DOCKER' > /dev/null
FROM ubuntu:22.04
RUN apt-get update && apt-get install -y --no-install-recommends ca-certificates clang cmake ninja-build make pkg-config
COPY --from=rust:1-slim-bookworm /usr/local/cargo /usr/local/cargo
COPY --from=rust:1-slim-bookworm /usr/local/rustup /usr/local/rustup
ENV RUSTUP_HOME=/usr/local/rustup PATH=/usr/local/cargo/bin:/usr/bin:/bin CC=clang CXX=clang++
DOCKER
docker run --rm --user "$(id -u):$(id -g)" -v "$PWD:/bold:ro" -v "$cef:/cef:ro" -v "$work:/work" -w /bold \
    -e CEF_PATH=/cef -e CARGO_HOME=/work/cargo -e CARGO_TARGET_DIR=/work/target -e HOME=/work \
    ${BOLD_KEY:+-e BOLD_KEY} ${BOLD_UPDATES:+-e BOLD_UPDATES} bold-build cargo build --release --workspace --locked

built="$work/target/release"
root="$work/package"
rm -rf "$root"
tree="$root/usr/lib/bold/versions/$version"
tools/gather.sh "$built" "$cef" "$tree"
"$built/bold-seal" --release "$tree" "$version" "$key" "$out.new"

# The package: that version, what starts it, and its place on the desktop.
install -Dm755 "$built/bold-start" "$root/usr/lib/bold/bold-start"
install -Dm644 data/bold.apparmor "$root/usr/share/bold/apparmor"
install -Dm644 LICENSE "$root/usr/share/doc/bold-browser/copyright"
mkdir -p "$root/usr/bin" "$root/usr/share/applications" "$root/DEBIAN"
ln -s ../lib/bold/bold-start "$root/usr/bin/bold"
sed 's|@BIN@|/usr/bin/bold|' data/bold.desktop > "$root/usr/share/applications/bold.desktop"
for size in 48 128 256 512; do
    install -Dm644 "data/icon/bold-$size.png" "$root/usr/share/icons/hicolor/${size}x$size/apps/bold.png"
done
install -m755 data/package/{postinst,postrm} "$root/DEBIAN/"
sed -e "s|@VERSION@|$version|" -e "s|@SIZE@|$(du -sk "$root" | cut -f1)|" data/package/control > "$root/DEBIAN/control"
dpkg-deb --root-owner-group -Zxz --build "$root" "$out.new/bold.deb" > /dev/null
mv "$out.new" "$out"

echo "Ready: $out/bold.deb ($(du -h "$out/bold.deb" | cut -f1)) and $(find "$out/updates" -type f | wc -l) files for updates. To publish them: tools/publish.sh $version NOTES.md"
