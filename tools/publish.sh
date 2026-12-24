#!/bin/bash
# Publishes what tools/release.sh made, on GitHub: tools/publish.sh VERSION NOTES.md
# A release has the package, and the signed list of its files. The files themselves are apart, in the release `updates`, one page
# for all versions: only those that are not there yet go up. They go first, so that the list never names one that is missing.
# GitHub takes 1000 files in a release: long before, those that the last list does not name can go.
set -euo pipefail
cd "$(dirname "$0")/.."

version=$1 notes=$(realpath "$2")
out="${BOLD_DIST:-$PWD/dist}/v$version"
commit=$(git rev-parse HEAD)
there() { gh release view updates --json assets --jq '.assets[] | select(.state == "uploaded") | .name' | sort; }

gh release view updates > /dev/null 2>&1 || gh release create updates --prerelease --latest=false --target "$commit" --title "Files for updates" \
    --notes "Bold takes from here, by itself, the files that change from one version to the next. To install it, download \`bold.deb\` from [the latest release](../latest)."
missing=$(comm -13 <(there) <(ls "$out/updates" | sort))
echo "$(wc -w <<< "$missing") files go up, of $(ls "$out/updates" | wc -l)."
[ -z "$missing" ] || (cd "$out/updates" && xargs gh release upload updates --clobber <<< "$missing")
[ -z "$(comm -13 <(there) <(ls "$out/updates" | sort))" ] || { echo "publish: some files are not there" >&2; exit 1; }

# As a draft until all of it is there: whoever looks for the last version sees it whole, or not at all.
gh release create "v$version" --draft --target "$commit" --title "The Bold Browser $version" --notes-file "$notes" "$out"/{bold.deb,manifest.json,manifest.sig}
gh release edit "v$version" --draft=false --latest
