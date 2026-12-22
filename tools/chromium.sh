#!/bin/bash
# Builds lector's own Chromium (CEF): as fast as Chrome, with H.264 and AAC. The ready-made one has neither.
#   tools/chromium.sh FOLDER    leaves it in FOLDER/cef, for CEF_PATH
# It needs git, python3, gperf, bison, 60 GB of disk and 32 GB of memory; the first build took an hour on 24 cores,
# without the download. Run it again after a change here: only what changed is built.
# H.264 and AAC are patented: build it for yourself, and ask before giving it to others.
set -euo pipefail
[ $# = 1 ] || { sed -n 3p "$0"; exit 2; }
# These go together: the commit is that of the crate `cef` in Cargo.toml.
branch=8127
commit=89004482e7003e635a6178275ac8c294c1512103

patch=$(realpath "$(dirname "$0")/chromium.patch")
mkdir -p "$1/tmp"
cd "$1"
here=$PWD
for tool in git python3 gperf bison; do
    command -v $tool > /dev/null || { echo "chromium: $tool is missing" >&2; exit 1; }
done

export GN_DEFINES="is_official_build=true proprietary_codecs=true ffmpeg_branding=Chrome use_sysroot=true symbol_level=0 blink_symbol_level=0 v8_symbol_level=0"
export CEF_ARCHIVE_FORMAT=tar.bz2 DEPOT_TOOLS_METRICS=0
# Its own folder for temporary files: /tmp is often kept in memory, and too small.
export TMPDIR="$here/tmp"
# As many at once as the memory can hold.
export SISO_LIMITS="local=$(($(awk '/MemTotal/ { print $2 }' /proc/meminfo) / 3300000))"
options=(--download-dir="$here/src" --depot-tools-dir="$here/depot_tools" --branch=$branch --checkout=$commit
    --no-chromium-history --with-pgo-profiles --x64-build --no-debug-build --minimal-distrib-only --no-distrib-docs
    --no-distrib-symbols)

chromium=src/chromium/src
cef=$chromium/cef
if [ ! -d "$cef" ]; then
    curl -sSfL "https://raw.githubusercontent.com/chromiumembedded/cef/$commit/tools/automate/automate-git.py" -o automate-git.py
    python3 automate-git.py "${options[@]}" --no-build --no-distrib
fi
git -C "$chromium" apply --reverse --check "$patch" 2> /dev/null || git -C "$chromium" apply "$patch"
nice python3 automate-git.py "${options[@]}" --no-update --force-build

made=$(ls -d "$cef"/binary_distrib/*_minimal)
rm -rf cef.new
mkdir cef.new
cp -r "$made"/{CMakeLists.txt,CREDITS.html,cmake,include,libcef_dll} "$made"/{Resources,Release}/* cef.new/
strip cef.new/{libcef.so,libvk_swiftshader.so,libvulkan.so.1}
echo "{ \"type\": \"minimal\", \"name\": \"$(basename "$made").tar.bz2\", \"sha1\": \"$(sha1sum "$made.tar.bz2" | cut -d' ' -f1)\" }" > cef.new/archive.json
rm -rf cef
mv cef.new cef
echo "Ready: CEF_PATH=$here/cef tools/install.sh"
