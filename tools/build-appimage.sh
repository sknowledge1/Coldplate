#!/usr/bin/env bash
set -euo pipefail

root="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
app_id=io.github.sknowledge1.Coldplate
image=localhost/coldplate-appimage-build:22.04
glibc_ceiling=2.35
cd "$root"

usage() {
    cat <<'EOF'
usage: tools/build-appimage.sh [--no-smoke-test]

Builds the AppImage and writes dist/Coldplate-<version>-x86_64.AppImage,
with its .zsync file and its CycloneDX SBOM (.cdx.json) beside it: upload
all three to the release. The version comes from Cargo.toml. Run it on the
host. Needs podman, and git unless SOURCE_DATE_EPOCH is set.

The same commit gives the same bytes; times come from the commit, or from
SOURCE_DATE_EPOCH. A tree with uncommitted or untracked files builds only
with SOURCE_DATE_EPOCH set.

Last, tools/smoke-test-package.sh starts the result in demo mode, unless
--no-smoke-test is given.
EOF
}

smoke_test=yes
[ "$#" -le 1 ] || { usage >&2; exit 2; }
case "${1:-}" in
    "") ;;
    --no-smoke-test) smoke_test=no ;;
    -h | --help) usage; exit 0 ;;
    *) usage >&2; exit 2 ;;
esac

needs=(podman)
[ -n "${SOURCE_DATE_EPOCH:-}" ] || needs+=(git)
for tool in "${needs[@]}"; do
    if ! command -v "$tool" >/dev/null; then
        echo "build-appimage: $tool is missing. Run this on the host, with $tool installed." >&2
        exit 1
    fi
done

rust="$(sed -n 's/^channel = "\(.*\)"$/\1/p' rust-toolchain.toml)"
if ! grep -qx "ARG RUST_VERSION=$rust" packaging/appimage/Containerfile; then
    echo "packaging/appimage/Containerfile pins another Rust than rust-toolchain.toml ($rust)" >&2
    exit 1
fi
if [ -z "${SOURCE_DATE_EPOCH:-}" ] && [ -n "$(git status --porcelain)" ]; then
    echo "The tree differs from the commit, so the AppImage would not match a build of it." >&2
    echo "Commit first, or set SOURCE_DATE_EPOCH to build this tree anyway." >&2
    exit 1
fi
epoch="${SOURCE_DATE_EPOCH:-$(git log -1 --format=%ct)}"
version="$(sed -n 's/^version = "\(.*\)"$/\1/p' Cargo.toml | head -n 1)"
if [ -z "$version" ]; then
    echo "build-appimage: cannot read the version from Cargo.toml" >&2
    exit 1
fi
image_file="Coldplate-$version-x86_64.AppImage"

podman build --tag "$image" --file packaging/appimage/Containerfile packaging/appimage

mkdir -p dist packaging/appimage/build

podman run --rm --userns=keep-id --security-opt label=disable \
    --volume "$root:/src" --workdir /src \
    --env CARGO_TARGET_DIR=/src/packaging/appimage/build/target \
    --env APP_ID="$app_id" \
    --env GLIBC_CEILING="$glibc_ceiling" \
    --env SOURCE_DATE_EPOCH="$epoch" \
    --env IMAGE_FILE="$image_file" \
    "$image" bash -euo pipefail -c '
        umask 022
        export RUSTFLAGS="--remap-path-prefix=/src=/coldplate --remap-path-prefix=$CARGO_HOME=/cargo --remap-path-prefix=$RUSTUP_HOME=/rustup"
        cargo build --release --locked -p coldplate-ui -p coldplatectl -p coldplate-engine
        cargo cyclonedx --format json --spec-version 1.6 --target x86_64-unknown-linux-gnu \
            --override-filename appimage-sbom --quiet

        appdir=packaging/appimage/build/AppDir
        rm -rf "$appdir"
        install -Dm755 "$CARGO_TARGET_DIR/release/coldplate" "$appdir/usr/bin/coldplate"
        install -Dm755 "$CARGO_TARGET_DIR/release/coldplatectl" "$appdir/usr/bin/coldplatectl"
        install -Dm755 "$CARGO_TARGET_DIR/release/coldplated" "$appdir/usr/bin/coldplated"
        strip --strip-all "$appdir"/usr/bin/*
        install -Dm644 packaging/systemd/coldplated.service "$appdir/usr/share/coldplate/systemd/coldplated.service"
        install -Dm644 "packaging/$APP_ID.desktop" "$appdir/usr/share/applications/$APP_ID.desktop"
        install -Dm644 "packaging/$APP_ID.metainfo.xml" "$appdir/usr/share/metainfo/$APP_ID.metainfo.xml"
        install -Dm644 "assets/icons/flow-window/copper/hicolor/scalable/apps/$APP_ID.svg" "$appdir/usr/share/icons/hicolor/scalable/apps/$APP_ID.svg"
        install -Dm644 "assets/icons/flow-window/symbolic/hicolor/symbolic/apps/$APP_ID-symbolic.svg" "$appdir/usr/share/icons/hicolor/symbolic/apps/$APP_ID-symbolic.svg"
        install -Dm644 packaging/udev/70-coldplate.rules "$appdir/usr/share/coldplate/udev/70-coldplate.rules"
        install -Dm755 packaging/udev/install-udev-rule.sh "$appdir/usr/share/coldplate/udev/install-udev-rule.sh"
        install -Dm644 LICENSE "$appdir/usr/share/licenses/$APP_ID/LICENSE"
        install -Dm644 THIRD-PARTY-NOTICES.md "$appdir/usr/share/licenses/$APP_ID/THIRD-PARTY-NOTICES.md"
        install -Dm644 crates/coldplate-ui/ui/fonts/LICENSE-NotoSans.txt "$appdir/usr/share/licenses/$APP_ID/LICENSE-NotoSans.txt"
        install -Dm755 packaging/appimage/AppRun "$appdir/AppRun"

        debs=()
        for library in \
            libxkbcommon.so.0 libxkbcommon-x11.so.0 libxcb-xkb.so.1 \
            libXcursor.so.1 libXrender.so.1 libXfixes.so.3 libXi.so.6 libXext.so.6 \
            libwayland-egl.so.1
        do
            source="$(readlink -f "/usr/lib/x86_64-linux-gnu/$library")"
            package="$(dpkg -S "$source" | cut -d: -f1)"
            install -Dm644 "$source" "$appdir/usr/lib/fallback/$library/$library"
            install -Dm644 "/usr/share/doc/$package/copyright" \
                "$appdir/usr/share/licenses/$APP_ID/libraries/$package.copyright"
            debs+=(--deb "$package=$(dpkg-query --show --showformat="\${Version}" "$package")")
        done
        python3 tools/appimage-sbom.py "dist/$IMAGE_FILE.cdx.json" \
            crates/coldplate-ui/appimage-sbom.json crates/coldplatectl/appimage-sbom.json \
            crates/coldplate-engine/appimage-sbom.json "${debs[@]}"
        rm crates/*/appimage-sbom.json
        for file in "$appdir"/usr/bin/* "$appdir"/usr/lib/fallback/*/*; do
            needed="$(readelf --version-info --wide "$file" \
                | grep -oE "GLIBC_[0-9]+(\.[0-9]+)+" | sed s/GLIBC_// | sort -V | tail -n 1)"
            newest="$(printf "%s\n%s\n" "${needed:-0}" "$GLIBC_CEILING" | sort -V | tail -n 1)"
            if [ "$newest" != "$GLIBC_CEILING" ]; then
                echo "${file#"$appdir"/} needs glibc $needed, newer than $GLIBC_CEILING" >&2
                exit 1
            fi
        done
        echo "Every binary runs with glibc $GLIBC_CEILING."

        ln -s "usr/share/applications/$APP_ID.desktop" "$appdir/$APP_ID.desktop"
        ln -s "usr/share/icons/hicolor/scalable/apps/$APP_ID.svg" "$appdir/$APP_ID.svg"
        ln -s "$APP_ID.svg" "$appdir/.DirIcon"
        find "$appdir" -exec touch --no-dereference --date="@$SOURCE_DATE_EPOCH" {} +

        ARCH=x86_64 appimagetool --no-appstream --runtime-file /opt/appimage-runtime-x86_64 \
            --mksquashfs-opt=-no-xattrs \
            --updateinformation "gh-releases-zsync|sknowledge1|Coldplate|latest-all|Coldplate-*-x86_64.AppImage.zsync" \
            "$appdir" "dist/$IMAGE_FILE"
        rm "$IMAGE_FILE.zsync"
        touch --date="@$SOURCE_DATE_EPOCH" "dist/$IMAGE_FILE"
        cd dist
        /opt/appimagetool/usr/bin/zsyncmake -u "$IMAGE_FILE" "$IMAGE_FILE"
    '

ls -lh "dist/$image_file" "dist/$image_file.zsync" "dist/$image_file.cdx.json"
sha256sum "dist/$image_file"

if [ "$smoke_test" = yes ]; then
    "$root/tools/smoke-test-package.sh" appimage
fi
