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
#    The generator is pinned: change the commit together with its SHA-256.
generator="$generated/flatpak-cargo-generator.py"
generator_commit=41c20aa10819cdb2a4f3ca171758a96d1955c018
generator_sha256=0a2db6be87d75910facef28ab46d4d6460802e8419ab850d0caa6a364d26b380
if ! echo "$generator_sha256  $generator" | sha256sum --check --status 2>/dev/null; then
    curl --proto '=https' --fail --silent --show-error --location --output "$generator" \
        "https://raw.githubusercontent.com/flatpak/flatpak-builder-tools/$generator_commit/cargo/flatpak-cargo-generator.py"
    echo "$generator_sha256  $generator" | sha256sum --check --strict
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
