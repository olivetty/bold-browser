#!/bin/bash
# Makes a release: the package that people install once, and the signed files that those who have it update from.
#   CEF_PATH=FOLDER tools/release.sh    leaves them in dist/vVERSION, and says how to publish them
# It builds in Ubuntu 22.04, in docker, so that it runs there and on all that is newer. The key that signs is in
# ~/.config/lector-release/key: whoever loses it can send no more updates, and whoever has it can send them for us.
set -euo pipefail
cd "$(dirname "$0")/.."

cef=$(realpath "${CEF_PATH:?made by tools/chromium.sh: the ready-made one has no H.264 and AAC}")
key="${LECTOR_RELEASE_KEY:-$HOME/.config/lector-release/key}"
[ -f "$key" ] || { echo "release: no key in $key" >&2; exit 1; }
version="${LECTOR_VERSION:-$(sed -n '/^\[workspace.package\]/,/^$/s/^version = "\(.*\)"/\1/p' Cargo.toml)}"
work="$PWD/target/ubuntu-22.04"
dist="${LECTOR_DIST:-$PWD/dist}"
out="$dist/v$version"
[ ! -e "$out" ] || { echo "release: $out is there already" >&2; exit 1; }
mkdir -p "$work" "$dist"

docker build -q -t lector-build - <<'DOCKER' > /dev/null
FROM ubuntu:22.04
RUN apt-get update && apt-get install -y --no-install-recommends ca-certificates clang cmake ninja-build make pkg-config
COPY --from=rust:1-slim-bookworm /usr/local/cargo /usr/local/cargo
COPY --from=rust:1-slim-bookworm /usr/local/rustup /usr/local/rustup
ENV RUSTUP_HOME=/usr/local/rustup PATH=/usr/local/cargo/bin:/usr/bin:/bin CC=clang CXX=clang++
DOCKER
docker run --rm --user "$(id -u):$(id -g)" -v "$PWD:/lector:ro" -v "$cef:/cef:ro" -v "$work:/work" -w /lector \
    -e CEF_PATH=/cef -e CARGO_HOME=/work/cargo -e CARGO_TARGET_DIR=/work/target -e HOME=/work \
    ${LECTOR_KEY:+-e LECTOR_KEY} ${LECTOR_UPDATES:+-e LECTOR_UPDATES} lector-build cargo build --release --workspace --locked

built="$work/target/release"
root="$work/package"
rm -rf "$root"
tree="$root/usr/lib/lector/versions/$version"
tools/gather.sh "$built" "$cef" "$tree"
"$built/lector-seal" --release "$tree" "$version" "$key" "$out.new"

# The package: that version, what starts it, and its place on the desktop.
install -Dm755 "$built/lector-start" "$root/usr/lib/lector/lector-start"
install -Dm644 data/lector.apparmor "$root/usr/share/lector/apparmor"
install -Dm644 LICENSE "$root/usr/share/doc/lector-browser/copyright"
mkdir -p "$root/usr/bin" "$root/usr/share/applications" "$root/DEBIAN"
ln -s ../lib/lector/lector-start "$root/usr/bin/lector"
sed 's|@BIN@|/usr/bin/lector|' data/lector.desktop > "$root/usr/share/applications/lector.desktop"
for size in 48 128 256 512; do
    install -Dm644 "data/icon/lector-$size.png" "$root/usr/share/icons/hicolor/${size}x$size/apps/lector.png"
done
install -m755 data/package/{postinst,postrm} "$root/DEBIAN/"
sed -e "s|@VERSION@|$version|" -e "s|@SIZE@|$(du -sk "$root" | cut -f1)|" data/package/control > "$root/DEBIAN/control"
dpkg-deb --root-owner-group -Zxz --build "$root" "$out.new/lector.deb" > /dev/null
mv "$out.new" "$out"

echo "Ready: $out/lector.deb ($(du -h "$out/lector.deb" | cut -f1)) and $(find "$out" -name '*.zst' | wc -l) files for updates. To publish, all of it at once:"
echo "gh release create v$version --draft --title \"lector $version\" $out/* && gh release edit v$version --draft=false"
