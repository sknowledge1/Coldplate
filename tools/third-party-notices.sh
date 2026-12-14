#!/usr/bin/env bash
set -euo pipefail

root="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
install="tools/dev cargo install --locked --version 0.9.3 cargo-about --features cli"

usage() {
    cat <<EOF
usage: tools/third-party-notices.sh

Writes THIRD-PARTY-NOTICES.md: every crate the packages are built from, with
the text of its licence. Run it after dependencies change.

Needs cargo-about in the coldplate-dev container, once:
  $install
EOF
}

case "${1:-}" in
    "") ;;
    -h | --help) usage; exit 0 ;;
    *) usage >&2; exit 2 ;;
esac

cd "$root"
commands="$(tools/dev cargo --list)"
if ! grep -qE '^ +about( |$)' <<< "$commands"; then
    echo "third-party-notices: cargo-about is not in the coldplate-dev container. Install it once:" >&2
    echo "  $install" >&2
    exit 1
fi
mkdir -p target
log=target/third-party-notices.log
tools/dev cargo about generate --locked --fail \
    --config about.toml \
    --format json \
    --output-file target/third-party-notices.json < /dev/null 2> "$log" || { cat "$log" >&2; exit 1; }
cat "$log" >&2
if grep -q 'clarification' "$log"; then
    echo "third-party-notices: a licence file named in about.toml has changed or is missing. Read it, then put its new SHA-256 in about.toml." >&2
    exit 1
fi
python3 tools/third-party-notices.py target/third-party-notices.json > target/THIRD-PARTY-NOTICES.md
mv target/THIRD-PARTY-NOTICES.md THIRD-PARTY-NOTICES.md
wc -c THIRD-PARTY-NOTICES.md
