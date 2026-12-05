#!/usr/bin/env bash
# Starts a built package and fails if it cannot: the three programs answer
# --version, and the window draws a demo page, once as it comes and once
# from settings in an older form (tools/smoke/old-settings), which it must
# bring up to date. Everything runs with --demo, so no device is opened.
#
#   tools/smoke-test-package.sh appimage   dist/Coldplate-x86_64.AppImage
#   tools/smoke-test-package.sh flatpak    the build folder of tools/build-flatpak.sh
#
# Run on the host, in a desktop session: the window needs a display.
# shellcheck disable=SC2317,SC2329 # the functions are called through check
set -euo pipefail

root="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
app_id=io.github.sknowledge1.Coldplate
flatpak_dir="$root/packaging/flatpak"
version="$(sed -n 's/^version = "\(.*\)"$/\1/p' "$root/Cargo.toml" | head -n 1)"
cd "$root"

if [ -z "${WAYLAND_DISPLAY:-}" ] && [ -z "${DISPLAY:-}" ]; then
    echo "smoke test: no display; run it in a desktop session" >&2
    exit 1
fi

work="$(mktemp -d)"
trap 'rm -rf "$work"' EXIT
mkdir -p "$work"/{config,data,state,cache,tmp}
cp -r tools/smoke/old-settings "$work/old-settings"

case "${1:-}" in
    appimage)
        package=dist/Coldplate-x86_64.AppImage
        run() {
            env XDG_CONFIG_HOME="$work/config" XDG_DATA_HOME="$work/data" \
                XDG_STATE_HOME="$work/state" XDG_CACHE_HOME="$work/cache" TMPDIR="$work/tmp" \
                COLDPLATE_FOLDER="$work/coldplate" \
                timeout 60 "$package" "$@"
        }
        tool() { run "$@"; }
        ;;
    flatpak)
        package="$flatpak_dir/build"
        # flatpak build drops WAYLAND_DISPLAY; for X11 it sets DISPLAY and XAUTHORITY itself.
        if [ -n "${WAYLAND_DISPLAY:-}" ]; then
            socket=--socket=wayland
            shown=("WAYLAND_DISPLAY=$WAYLAND_DISPLAY")
        else
            socket=--socket=x11
            shown=()
        fi
        run() {
            timeout 60 flatpak-builder --run --state-dir="$flatpak_dir/.flatpak-builder" \
                "$socket" --share=ipc --device=dri --filesystem="$work" \
                "$package" "$flatpak_dir/$app_id.yml" \
                env "${shown[@]}" COLDPLATE_FOLDER="$work/coldplate" coldplate "$@"
        }
        tool() {
            local name="$1"
            shift
            timeout 60 flatpak-builder --run --state-dir="$flatpak_dir/.flatpak-builder" \
                "$package" "$flatpak_dir/$app_id.yml" "$name" "$@"
        }
        ;;
    *)
        echo "usage: tools/smoke-test-package.sh appimage|flatpak" >&2
        exit 2
        ;;
esac

[ -e "$package" ] || { echo "smoke test: $package is not there; build it first" >&2; exit 1; }

check() {
    if "$@"; then echo "ok: $label"; else echo "FAILED: $label" >&2; failed=1; fi
}

answers() {
    local name="$1" said
    said="$( if [ "$name" = coldplate ]; then run --version; else tool "$name" --version; fi )" || return 1
    [ "$said" = "$name $version" ] || { echo "  said: $said" >&2; return 1; }
}

picture() {
    local file="$1"
    shift
    run --demo --snapshot "$file" "$@" 2> "$work/stderr" || { cat "$work/stderr" >&2; return 1; }
    if grep -q "coldplate: " "$work/stderr"; then cat "$work/stderr" >&2; return 1; fi
    [ "$(head -c 8 "$file" | od -An -tx1 | tr -d ' \n')" = 89504e470d0a1a0a ]
}

failed=0
for program in coldplate coldplated coldplatectl; do
    label="$program --version says $version"
    check answers "$program"
done
label="the window draws the Fans page"
check picture "$work/fans.png" --page fans
label="the window takes settings in the older form"
check picture "$work/profiles.png" --page global-profiles \
    --demo-config "$work/old-settings/engine.toml"

exit "$failed"
