#!/usr/bin/env bash
set -euo pipefail

version=1.32.0

usage() {
    cat <<EOF
usage: tools/zizmor.sh [arguments for zizmor...]

Lints the GitHub workflows with zizmor $version.
Run it as tools/dev tools/zizmor.sh. It uses pipx if there is one, otherwise
a virtual environment in ~/.cache. With GH_TOKEN set, zizmor also asks GitHub
about the pinned actions.
EOF
}

case "${1:-}" in
    -h | --help) usage; exit 0 ;;
esac

cd "$(dirname "${BASH_SOURCE[0]}")/.."
source_file=$(find .github -type f \( \
    -name action.yml -o -name action.yaml -o -name dependabot.yml -o -name dependabot.yaml \
    -o -path '.github/workflows/*.yml' -o -path '.github/workflows/*.yaml' \
    \) -print -quit)
if [[ -z "$source_file" ]]; then
    echo "No workflow files to check."
    exit 0
fi
if command -v pipx >/dev/null; then
    exec pipx run --spec "zizmor==$version" zizmor "$@" .github
fi
if ! command -v python3 >/dev/null; then
    echo "zizmor: neither pipx nor python3 is here. Run it as tools/dev tools/zizmor.sh." >&2
    exit 1
fi
venv="${XDG_CACHE_HOME:-$HOME/.cache}/coldplate/zizmor-$version"
if [ ! -x "$venv/bin/zizmor" ]; then
    python3 -m venv "$venv"
    "$venv/bin/pip" install --quiet --disable-pip-version-check "zizmor==$version"
fi
exec "$venv/bin/zizmor" "$@" .github
