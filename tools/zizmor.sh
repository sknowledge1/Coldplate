#!/usr/bin/env bash
set -euo pipefail

version=1.32.0

usage() {
    cat <<EOF
usage: tools/zizmor.sh [arguments for zizmor...]

Lints the GitHub workflows with zizmor $version.
Run it as tools/dev tools/zizmor.sh. It keeps zizmor in a virtual environment
in ~/.cache. With GH_TOKEN set, zizmor also asks GitHub about the pinned
actions.
EOF
}

case "${1:-}" in
    -h | --help) usage; exit 0 ;;
esac

cd "$(dirname "${BASH_SOURCE[0]}")/.."
venv="${XDG_CACHE_HOME:-$HOME/.cache}/coldplate/zizmor-$version"
if [ ! -x "$venv/bin/zizmor" ]; then
    python3 -m venv "$venv"
    "$venv/bin/pip" install --quiet --disable-pip-version-check "zizmor==$version"
fi
exec "$venv/bin/zizmor" "$@" .github
