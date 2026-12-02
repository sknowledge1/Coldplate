#!/usr/bin/env bash
# Builds the Coldplate Flatpak and writes dist/Coldplate.flatpak. Last,
# tools/smoke-test-package.sh starts the result in demo mode.
#
# Run on the host. Needs flatpak-builder, the coldplate-dev container (for the
# crate list generator) and, once, the SDK:
#   flatpak install --user flathub org.freedesktop.Sdk//26.08 \
#       org.freedesktop.Sdk.Extension.rust-stable//26.08
set -euo pipefail

root="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
app_id=io.github.sknowledge1.Coldplate
flatpak_dir="$root/packaging/flatpak"
generated="$flatpak_dir/generated"
cd "$root"

mkdir -p "$generated" dist

# 1. Every crate in Cargo.lock as a flatpak-builder source, so that the build
#    itself can run without network access.
generator="$generated/flatpak-cargo-generator.py"
if [ ! -f "$generator" ]; then
    curl --fail --silent --show-error --location --output "$generator" \
        https://raw.githubusercontent.com/flatpak/flatpak-builder-tools/master/cargo/flatpak-cargo-generator.py
fi
tools/dev python3 -I "$generator" Cargo.lock -o "$generated/cargo-sources.json"

# 2. Build, export to a local repository and bundle into one file.
flatpak-builder --user --force-clean --disable-rofiles-fuse \
    --state-dir="$flatpak_dir/.flatpak-builder" \
    --repo="$flatpak_dir/repo" \
    "$flatpak_dir/build" "$flatpak_dir/$app_id.yml"

flatpak build-bundle "$flatpak_dir/repo" "dist/Coldplate.flatpak" "$app_id"
ls -lh dist/Coldplate.flatpak

"$root/tools/smoke-test-package.sh" flatpak
