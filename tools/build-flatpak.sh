#!/usr/bin/env bash
set -euo pipefail

root="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
app_id=io.github.sknowledge1.Coldplate
flatpak_dir="$root/packaging/flatpak"
generated="$flatpak_dir/generated"
manifest="$flatpak_dir/$app_id.yml"
container=coldplate-dev
cd "$root"

branch="$(sed -n "s/^runtime-version: *'\(.*\)'\$/\1/p" "$manifest")"
needed=()
while read -r name; do
    needed+=("$name//$branch")
done < <(sed -n -e 's/^runtime: *//p' -e 's/^sdk: *//p' -e '/^sdk-extensions:/,/^[^ ]/s/^ *- *//p' "$manifest")
install="flatpak install --user flathub"

usage() {
    cat <<EOF
usage: tools/build-flatpak.sh

Builds the Flatpak and writes dist/Coldplate-<version>.flatpak, with the
version from Cargo.toml. Last, tools/smoke-test-package.sh starts the result
in demo mode.

Run it on the host. Needs flatpak-builder, the $container container for
the crate list generator and Python 3.11 or later for the shared build queue
(tools/dev --help). Install the runtime, SDK and Rust extension once:
  $install ${needed[*]}
EOF
}

case "${1:-}" in
    "") ;;
    -h | --help) usage; exit 0 ;;
    *) usage >&2; exit 2 ;;
esac

version="$(sed -n 's/^version = "\(.*\)"$/\1/p' Cargo.toml | head -n 1)"
if [ -z "$version" ]; then
    echo "build-flatpak: cannot read the version from Cargo.toml" >&2
    exit 1
fi
if [ -z "$branch" ] || [ "${#needed[@]}" -eq 0 ]; then
    echo "build-flatpak: cannot read the runtime from ${manifest#"$root"/}" >&2
    exit 1
fi

for tool in flatpak flatpak-builder; do
    if ! command -v "$tool" >/dev/null; then
        echo "build-flatpak: $tool is missing. Run this on the host, with flatpak-builder installed." >&2
        exit 1
    fi
done
containers="$(distrobox list 2>/dev/null)" || containers=""
if ! grep -qw "$container" <<< "$containers"; then
    echo "build-flatpak: there is no $container container. Make it first: tools/setup-dev-container.sh" >&2
    exit 1
fi
missing=()
for ref in "${needed[@]}"; do
    flatpak info "$ref" >/dev/null 2>&1 || missing+=("$ref")
done
if [ "${#missing[@]}" -gt 0 ]; then
    echo "build-flatpak: the runtime, the SDK or its Rust extension is missing. Install it once:" >&2
    echo "  $install ${missing[*]}" >&2
    exit 1
fi

mkdir -p "$generated" dist

generator="$generated/flatpak-cargo-generator.py"
generator_commit=41c20aa10819cdb2a4f3ca171758a96d1955c018
generator_sha256=0a2db6be87d75910facef28ab46d4d6460802e8419ab850d0caa6a364d26b380
if ! echo "$generator_sha256  $generator" | sha256sum --check --status 2>/dev/null; then
    curl --proto '=https' --fail --silent --show-error --location --output "$generator" \
        "https://raw.githubusercontent.com/flatpak/flatpak-builder-tools/$generator_commit/cargo/flatpak-cargo-generator.py"
    echo "$generator_sha256  $generator" | sha256sum --check --strict
fi
tools/dev python3 -I "$generator" Cargo.lock -o "$generated/cargo-sources.json"

tools/dev --package flatpak-builder --user --force-clean --disable-rofiles-fuse \
    --state-dir="$flatpak_dir/.flatpak-builder" \
    --repo="$flatpak_dir/repo" \
    "$flatpak_dir/build" "$manifest"

flatpak build-bundle "$flatpak_dir/repo" "dist/Coldplate-$version.flatpak" "$app_id"
ls -lh "dist/Coldplate-$version.flatpak"

"$root/tools/smoke-test-package.sh" flatpak
