#!/usr/bin/env bash
set -euo pipefail
cd "$(dirname "${BASH_SOURCE[0]}")/../../.."
target=x86_64-pc-windows-gnu
export_dir=target/collect-windows
flags=(
    "--remap-path-prefix=$HOME=/build"
    "--remap-path-prefix=$(realpath "$HOME")=/build"
    "--remap-path-prefix=$PWD=/coldplate"
    "--remap-path-prefix=$(pwd -P)=/coldplate"
)
encoded=$(IFS=$'\x1f'; printf '%s' "${flags[*]}")
tools/dev env CARGO_ENCODED_RUSTFLAGS="$encoded" cargo build --locked --release \
    --manifest-path collect_devices/source/Cargo.toml --target "$target" --target-dir "$export_dir"
mkdir -p dist
tools/dev x86_64-w64-mingw32-strip --strip-all -o dist/coldplate-collect.exe \
    "$export_dir/$target/release/coldplate-collect.exe"
install -Dm644 LICENSE collect_devices/source/THIRD-PARTY-NOTICES.txt \
    crates/coldplate-ui/ui/fonts/LICENSE-NotoSans.txt -t dist/coldplate-collect-licenses
