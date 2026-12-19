#!/usr/bin/env bash
# Copyright 2026 olivetty (https://github.com/olivetty)
# SPDX-License-Identifier: AGPL-3.0-only
#
# lector's development loop (docs/WINDOW.md, "The development loop"). One window stays open for the whole session.
# When a file of src/ or proofs/ changes, lector is rebuilt and the new build takes the window over, at the same
# page and place. A failed build leaves the running one as it is and shows its first error in the window's bar.
# Escape or Q in the window, its close button, or Ctrl-C here ends the session.
#
#   tools/dev.sh [URL]            LECTOR_DEV_PROVED=1 builds //:lector (proved) instead of //:lector_fast

set -u
cd "$(dirname "$0")/.."
source ~/code/rattle-tools/env.sh > /dev/null 2>&1 || true

target=//:lector_fast
binary=bazel-bin/lector_fast
if [ "${LECTOR_DEV_PROVED:-}" = 1 ]; then
    target=//:lector
    binary=bazel-bin/lector
fi
dir=${XDG_RUNTIME_DIR:-/tmp}/lector-dev
mkdir -p "$dir"
rm -f "$dir/window" "$dir/status"
url=${1:-}
if [ -n "$url" ]; then
    # A new address starts afresh; without one, the last session's page and place come back.
    rm -f "$dir/page.md" "$dir/place"
fi
count=0
holder=
viewer=

say() { printf '%s\n' "$@" > "$dir/status.new" && mv "$dir/status.new" "$dir/status"; }

fingerprint() { stat -c '%n %Y %s' src/* proofs/* BUILD.bazel MODULE.bazel 2> /dev/null | md5sum; }

build() {
    count=$((count + 1))
    say building
    local start
    start=$(date +%s.%N)
    if bazel build "$target" > "$dir/build.log" 2>&1; then
        local took
        took=$(awk "BEGIN { printf \"%.1f\", $(date +%s.%N) - $start }")
        cp "$binary" "$dir/lector-$count"
        say "ok $took $count"
        echo "dev: build $count ok in $took s"
        return 0
    fi
    local took first where
    took=$(awk "BEGIN { printf \"%.1f\", $(date +%s.%N) - $start }")
    first=$(grep -m1 -E '^error' "$dir/build.log" || grep -m1 -E '^ERROR' "$dir/build.log" | cut -c1-160)
    where=$(grep -m1 -E '^ *--> ' "$dir/build.log" | sed 's/^ *//')
    say "failed $took $count" "$first" "$where"
    echo "dev: build $count failed: $first $where"
    return 1
}

start_viewer() {
    LECTOR_DEV=1 "$dir/lector-$count" --window --into "$dir" $url &
    viewer=$!
    url=
}

stop() {
    [ -n "$viewer" ] && kill "$viewer" 2> /dev/null
    [ -n "$holder" ] && kill "$holder" 2> /dev/null
    exit 0
}
trap stop INT TERM

if ! build; then
    echo "dev: the first build failed; see $dir/build.log"
    exit 1
fi
cp "$binary" "$dir/holder"
"$dir/holder" --hold "$dir" &
holder=$!
for _ in $(seq 1 50); do
    [ -s "$dir/window" ] && break
    sleep 0.1
done
start_viewer
seen=$(fingerprint)
running=$count

while :; do
    sleep 0.3
    if ! kill -0 "$holder" 2> /dev/null; then
        # The window was closed.
        kill "$viewer" 2> /dev/null
        break
    fi
    if [ -n "$viewer" ] && ! kill -0 "$viewer" 2> /dev/null; then
        wait "$viewer"
        code=$?
        viewer=
        if [ "$code" -eq 0 ]; then
            # Escape or Q: lector destroyed the window, and the holder stops by itself.
            break
        fi
        echo "dev: lector stopped with code $code; the next good build takes the window over"
    fi
    now=$(fingerprint)
    if [ "$now" != "$seen" ]; then
        # Let the editor finish writing, then build what is there.
        sleep 0.2
        seen=$(fingerprint)
        if build; then
            if [ -n "$viewer" ]; then
                kill "$viewer" 2> /dev/null
                wait "$viewer" 2> /dev/null
            fi
            start_viewer
            rm -f "$dir/lector-$running"
            running=$count
        fi
    fi
done
wait 2> /dev/null
rm -f "$dir"/lector-* "$dir/holder"
echo "dev: session ended"
