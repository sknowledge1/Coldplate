#!/usr/bin/env bash
# Writes THIRD-PARTY-NOTICES.md: every crate the packages are built from,
# with the text of its licence. Run it after dependencies change.
#
# Needs cargo-about in the development container, once:
#   tools/dev cargo install --locked --version 0.9.3 cargo-about --features cli
set -euo pipefail

root="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
cd "$root"
mkdir -p target
tools/dev cargo about generate --locked --fail \
    --config about.toml \
    --format json \
    --output-file target/third-party-notices.json
python3 tools/third-party-notices.py target/third-party-notices.json > target/THIRD-PARTY-NOTICES.md
mv target/THIRD-PARTY-NOTICES.md THIRD-PARTY-NOTICES.md
wc -c THIRD-PARTY-NOTICES.md
