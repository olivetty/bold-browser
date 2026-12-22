#!/bin/bash
# Puts the files of a version of lector in a folder: tools/gather.sh BUILT CEF FOLDER
set -euo pipefail
built=$1 cef=$2 to=$3
mkdir -p "$to/locales"
cp "$built"/{lector,lector-card,lector-start} "$cef"/{icudtl.dat,v8_context_snapshot.bin,vk_swiftshader_icd.json,CREDITS.html} "$cef"/*.pak "$to/"
cp "$cef"/locales/*.pak "$to/locales/"
for library in libcef.so libvk_swiftshader.so libvulkan.so.1; do strip -o "$to/$library" "$cef/$library"; done
chmod -R u=rwX,go=rX "$to"
# Programs are what is started; a library only has to be read.
chmod 644 "$to"/*.so*
