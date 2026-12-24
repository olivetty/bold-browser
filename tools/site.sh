#!/usr/bin/env bash
# Puts the page in site/ on the web, at https://boldbrowser.net. Needs, once: npx wrangler@latest login
set -euo pipefail
site=$(cd "$(dirname "$0")/../site" && pwd)
# From a folder of its own: wrangler leaves a cache where it runs, and would send the last commit's message.
work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT
cd "$work"
export WRANGLER_SEND_METRICS=false WRANGLER_HIDE_BANNER=true
npx --yes wrangler@latest pages deploy "$site" --project-name bold-browser --branch main
