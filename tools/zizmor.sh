#!/usr/bin/env bash
set -euo pipefail

version=1.32.0
cd "$(dirname "${BASH_SOURCE[0]}")/.."
if command -v pipx >/dev/null; then
    exec pipx run --spec "zizmor==$version" zizmor "$@" .github
fi
venv="${XDG_CACHE_HOME:-$HOME/.cache}/coldplate/zizmor-$version"
if [ ! -x "$venv/bin/zizmor" ]; then
    python3 -m venv "$venv"
    "$venv/bin/pip" install --quiet --disable-pip-version-check "zizmor==$version"
fi
exec "$venv/bin/zizmor" "$@" .github
