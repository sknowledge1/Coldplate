#!/usr/bin/env bash
# Saves a picture of every page of the window, light and dark, drawn with the
# demo device. Needs a display. PAGES="fans alarms" draws only those pages.
#
#   tools/page-pictures.sh target/release/coldplate <folder>
set -euo pipefail

if [ "$#" -ne 2 ]; then
    echo "usage: tools/page-pictures.sh <coldplate> <folder>" >&2
    exit 2
fi
bin="$1"
out="$2"
mkdir -p "$out"
work="$(mktemp -d)"
trap 'rm -rf "$work"' EXIT

pages="${PAGES:-$("$bin" --help | awk '
    /^ +--page / { on = 1; next }
    on && /^ +--/ { exit }
    on && $1 == "-" { sub(/:$/, "", $2); print $2 }')}"
[ -n "$pages" ] || { echo "page-pictures: $bin --help names no pages" >&2; exit 1; }

failed=0
for page in $pages; do
    for design in light dark; do
        file="$out/$page-$design.png"
        if ! env XDG_CONFIG_HOME="$work/config" XDG_DATA_HOME="$work/data" \
            XDG_STATE_HOME="$work/state" XDG_CACHE_HOME="$work/cache" \
            COLDPLATE_FOLDER="$work/coldplate" \
            timeout 120 "$bin" --demo --snapshot "$file" --page "$page" --design "$design" \
            2> "$work/stderr" || [ ! -s "$file" ]; then
            echo "FAILED: $page, $design" >&2
            cat "$work/stderr" >&2
            failed=1
        fi
    done
done
exit "$failed"
