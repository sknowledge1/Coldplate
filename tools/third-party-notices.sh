#!/usr/bin/env bash
# Writes THIRD-PARTY-NOTICES.md: every crate the packages are built from,
# with the text of its licence. Run it after dependencies change.
#
# Needs cargo-about in the development container, once:
#   tools/dev cargo install --locked --version 0.9.3 cargo-about --features cli
set -euo pipefail

root="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
cd "$root"
tools/dev cargo about generate --locked --fail \
    --config about.toml \
    --output-file THIRD-PARTY-NOTICES.md \
    packaging/notices/notices.hbs
wc -c THIRD-PARTY-NOTICES.md
