#!/usr/bin/env bash
# Builds the Coldplate AppImage and writes dist/Coldplate-x86_64.AppImage,
# with dist/Coldplate-x86_64.AppImage.zsync beside it. Upload both to the
# release: the update information in the AppImage points AppImageUpdate and
# similar tools at the .zsync file of the newest release, beta or not.
#
# Run on the host. Needs podman. The build happens in an Ubuntu 22.04
# container so the result runs on older distributions too.
set -euo pipefail

root="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
app_id=io.github.sknowledge1.Coldplate
image=localhost/coldplate-appimage-build:22.04
cd "$root"

podman build --tag "$image" --file packaging/appimage/Containerfile packaging/appimage

mkdir -p dist packaging/appimage/build

# The container gets its own target folder: objects built against another
# glibc must not be mixed with the development build.
podman run --rm --userns=keep-id --security-opt label=disable \
    --volume "$root:/src" --workdir /src \
    --env CARGO_TARGET_DIR=/src/packaging/appimage/build/target \
    --env APP_ID="$app_id" \
    "$image" bash -euo pipefail -c '
        cargo build --release --locked -p coldplate-ui -p coldplatectl -p coldplate-engine

        appdir=packaging/appimage/build/AppDir
        rm -rf "$appdir"
        install -Dm755 "$CARGO_TARGET_DIR/release/coldplate" "$appdir/usr/bin/coldplate"
        install -Dm755 "$CARGO_TARGET_DIR/release/coldplatectl" "$appdir/usr/bin/coldplatectl"
        install -Dm755 "$CARGO_TARGET_DIR/release/coldplated" "$appdir/usr/bin/coldplated"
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

        # Libraries the window loads at run time that not every system has,
        # with what they need in turn. Libraries every system has (glibc,
        # libX11, libxcb, libGL, libEGL, libwayland-client, fontconfig,
        # freetype) stay out, following the AppImage excludelist. Each gets
        # its own folder: AppRun uses only those the system lacks.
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
        done
        ln -s "usr/share/applications/$APP_ID.desktop" "$appdir/$APP_ID.desktop"
        ln -s "usr/share/icons/hicolor/scalable/apps/$APP_ID.svg" "$appdir/$APP_ID.svg"
        ln -s "$APP_ID.svg" "$appdir/.DirIcon"

        ARCH=x86_64 appimagetool --no-appstream --runtime-file /opt/appimage-runtime-x86_64 \
            --updateinformation "gh-releases-zsync|sknowledge1|Coldplate|latest-all|Coldplate-x86_64.AppImage.zsync" \
            "$appdir" dist/Coldplate-x86_64.AppImage
        # appimagetool writes the .zsync file into the current folder.
        mv Coldplate-x86_64.AppImage.zsync dist/
    '

ls -lh dist/Coldplate-x86_64.AppImage dist/Coldplate-x86_64.AppImage.zsync
