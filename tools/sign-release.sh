#!/usr/bin/env bash
set -euo pipefail

root="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"

usage() {
    cat <<'EOF'
usage: tools/sign-release.sh

Writes dist/SHA256SUMS for the packages in dist/ and signs it into
dist/SHA256SUMS.minisig. Then it checks the signature with
packaging/release-key.pub. Run it on the host, or as
tools/dev tools/sign-release.sh.

The key is $COLDPLATE_SIGNING_KEY, or else internal_use/release/minisign.key
in the main checkout. The trusted comment is "Coldplate <version>", with the
version from Cargo.toml; the updater accepts nothing else for that release.
EOF
}

case "${1:-}" in
    "") ;;
    -h | --help) usage; exit 0 ;;
    *) usage >&2; exit 2 ;;
esac

cd "$root"

key="${COLDPLATE_SIGNING_KEY:-}"
if [ -z "$key" ]; then
    main="$(dirname "$(git rev-parse --path-format=absolute --git-common-dir)")"
    key="$main/internal_use/release/minisign.key"
fi
version="$(python3 -c 'import tomllib; print(tomllib.load(open("Cargo.toml", "rb"))["workspace"]["package"]["version"])')"
comment="Coldplate $version"
files=(Coldplate-x86_64.AppImage Coldplate-x86_64.AppImage.zsync Coldplate-x86_64.AppImage.cdx.json Coldplate.flatpak)

if command -v minisign >/dev/null; then
    minisign=(minisign)
else
    minisign=("$root/tools/dev" minisign)
fi

if [ ! -f "$key" ]; then
    echo "no signing key at $key; set COLDPLATE_SIGNING_KEY" >&2
    exit 1
fi
for file in "${files[@]}"; do
    if [ ! -f "dist/$file" ]; then
        echo "dist/$file is missing: build the packages first" >&2
        exit 1
    fi
done

(cd dist && sha256sum "${files[@]}" > SHA256SUMS)
rm -f dist/SHA256SUMS.minisig
"${minisign[@]}" -S -s "$key" -m dist/SHA256SUMS -t "$comment"

signed="$("${minisign[@]}" -V -Q -p packaging/release-key.pub -m dist/SHA256SUMS)"
if [ "$signed" != "$comment" ]; then
    echo "the signature says \"$signed\", not \"$comment\"" >&2
    exit 1
fi
cat dist/SHA256SUMS
echo "Signed for $comment. Upload dist/SHA256SUMS and dist/SHA256SUMS.minisig with the packages."
