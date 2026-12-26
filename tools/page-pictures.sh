#!/usr/bin/env bash
set -euo pipefail

usage() {
    cat <<'EOF'
usage: tools/page-pictures.sh <coldplate> <folder>

Saves a picture of every page of the window, light and dark, drawn with the
demo device. Needs a display.

  <coldplate>  the program, such as target/release/coldplate
  <folder>     where the pictures go, as <page>-<design>.png
  PAGES        draws only the pages this variable names: PAGES="fans alarms"
  JOBS         how many to draw at once, one for each processor if left out
EOF
}

case "${1:-}" in
    -h | --help) usage; exit 0 ;;
esac
if [ "$#" -ne 2 ]; then
    usage >&2
    exit 2
fi
if [ -z "${WAYLAND_DISPLAY:-}" ] && [ -z "${DISPLAY:-}" ]; then
    echo "page-pictures: no display; run it in a desktop session" >&2
    exit 1
fi
bin="$1"
out="$2"
jobs="${JOBS:-$(nproc)}"
if ! [[ "$jobs" =~ ^[1-9][0-9]*$ ]]; then
    echo "page-pictures: JOBS must be a whole number from 1" >&2
    exit 2
fi
mkdir -p "$out"
work="$(mktemp -d)"
trap 'rm -rf "$work"' EXIT

help=$("$bin" --help)
pages="${PAGES:-$(awk '
    /^ +--page / { on = 1; next }
    on && /^ +--/ { exit }
    on && $1 == "-" { sub(/:$/, "", $2); print $2 }' <<< "$help")}"
[ -n "$pages" ] || { echo "page-pictures: $bin --help names no pages" >&2; exit 1; }

if [[ "$pages" == *other-device* ]]; then
    pages+=" aquaero"
    if [[ "$help" == *"read-only aquaero 5 at --other 3"* ]]; then
        pages+=" aquaero-pair-overview aquaero-pair-outputs aquaero-pair-controllers"
    fi
    if [[ "$help" == *"--demo-aquaero shared-preset"* ]]; then
        pages+=" aquaero-shared-preset aquaero-shared-assignment"
    fi
    if [[ "$help" == *"--demo-aquaero shared-target"* ]]; then
        pages+=" aquaero-shared-target"
    fi
    if [[ "$help" == *"--demo-aquaero shared-curve"* ]]; then
        pages+=" aquaero-shared-curve"
    fi
    if [[ "$help" == *"overview can show an aquaero"* ]]; then
        pages+=" aquaero-overview"
    fi
    if [[ "$help" == *"13 aquaero 4"* ]]; then
        pages+=" aquaero4 aquaduct-iii aquaduct-iv tubemeter multiswitch"
    fi
    if [[ "$help" == *"poweradjust 3, aquaero 4, high flow USB"* ]]; then
        pages+=" aquaero4-sensors aquaero4-details aquaero4-overview"
    fi
    if [[ "$help" == *"12 farbwerk"* ]]; then
        pages+=" farbwerk-usb-sensors farbwerk-usb-details farbwerk-usb-overview"
    fi
    if [[ "$help" == *"10 high flow USB"* ]]; then
        pages+=" highflow-usb-sensors highflow-usb-details highflow-usb-overview mps-sensors mps-details"
    fi
    if [[ "$help" == *"18 AMPINEL"* ]]; then
        pages+=" ampinel-sensors ampinel-details ampinel-overview"
    fi
    if [[ "$help" == *"9 poweradjust 3"* ]]; then
        pages+=" poweradjust3-sensors poweradjust3-details poweradjust3-overview"
    fi
    if [[ "$help" == *"8 aquastream XT"* ]]; then
        pages+=" aquastream-xt-sensors aquastream-xt-details aquastream-xt-overview"
    fi
    if [[ "$help" == *"7 aquastream ULTIMATE"* ]]; then
        pages+=" aquastream-sensors aquastream-details aquastream-overview"
    fi
    if [[ "$help" == *"high flow NEXT or farbwerk 360"* ]]; then
        pages+=" highflow-overview farbwerk360-overview"
    fi
    if [[ "$help" == *"6 farbwerk 360"* ]]; then
        pages+=" farbwerk360-sensors farbwerk360-rgbpx farbwerk360-backup"
    fi
    if [[ "$help" == *"5 high flow NEXT"* ]]; then
        pages+=" highflow-sensors highflow-alarms highflow-rgbpx highflow-names highflow-backup"
        if [[ "$pages" != *usb-current* ]]; then
            pages+=" usb-current"
        fi
        if [[ "$pages" != *aquabus* ]]; then
            pages+=" aquabus"
        fi
        if [[ "$pages" != *standby* ]]; then
            pages+=" standby"
        fi
        if [[ "$pages" != *display* ]]; then
            pages+=" display"
        fi
    fi
    if [[ "$help" == *--demo-quadros* ]]; then
        pages+=" quadro leakshield-sensors d5next-sensors d5next-fan d5next-alarms d5next-rgbpx d5next-backup"
        if [[ "$pages" != *pump* ]]; then
            pages+=" pump"
        fi
        if [[ "$help" == *"other-device, overview,"* ]]; then
            pages+=" quadro-overview leakshield-details aquaero-sensors aquaero-details"
        fi
        if [[ "$help" == *"The overview can show"* ]]; then
            pages+=" d5next-overview leakshield-overview"
        fi
        if [[ "$help" == *"1 to 4 for QUADRO"* ]]; then
            pages+=" quadro-curve quadro-sensors quadro-details quadro-rgbpx quadro-aquabus"
        fi
    fi
fi

draw() {
    local file design args home
    read -r file design args <<< "$1"
    read -ra args <<< "$args"
    file="$out/$file-$design.png"
    home="$(mktemp -d -p "$work")"
    if ! env XDG_CONFIG_HOME="$home/config" XDG_DATA_HOME="$home/data" \
        XDG_STATE_HOME="$home/state" XDG_CACHE_HOME="$home/cache" \
        COLDPLATE_FOLDER="$home/coldplate" \
        timeout 120 "$bin" --demo --snapshot "$file" "${args[@]}" --design "$design" \
        2> "$home/stderr" || [ ! -s "$file" ]; then
        { echo "FAILED: ${file##*/}"; cat "$home/stderr"; } >&2
        return 1
    fi
    rm -rf "$home"
}
export -f draw
export bin out work

declare -A named
pictures=()
for page in $pages; do
    args=(--page "$page")
    case "$page" in
        service) args+=(--size 1500x3900 --zoom 90) ;;
        names) args+=(--other 3 --demo-quadros 2) ;;
        aquaero4) args=(--page other-device --other 13 --size 1350x880) ;;
        aquaero4-sensors) args=(--page sensors --other 13 --size 1350x1080) ;;
        aquaero4-details) args=(--page system --other 13 --size 1350x850) ;;
        aquaero4-overview) args=(--page overview --other 13 --size 1350x910) ;;
        aquaduct-iii) args=(--page other-device --other 14 --size 1350x880) ;;
        aquaduct-iv) args=(--page other-device --other 15 --size 1350x880) ;;
        tubemeter) args=(--page other-device --other 16 --size 1350x880) ;;
        multiswitch) args=(--page other-device --other 17 --size 1350x880) ;;
        aquaero) args=(--page other-device --other 2 --size 1350x1130) ;;
        aquaero-pair-overview) args=(--demo-aquaero pair --page overview --other 3 --size 1350x910) ;;
        aquaero-pair-outputs) args=(--demo-aquaero pair --page fans --other 3 --size 1350x1060) ;;
        aquaero-pair-controllers) args=(--demo-aquaero pair --page controllers --other 3 --size 1350x1230) ;;
        controllers) page=aquaero-controllers; args=(--page controllers --other 2 --size 1350x1230) ;;
        aquaero-software-sensors) args=(--page aquaero-software-sensors --other 2 --size 1350x1130) ;;
        targets) page=aquaero-targets; args=(--page targets --other 2 --size 1350x1160) ;;
        aquaero-shared-assignment) args=(--page fans --other 2 --demo-aquaero shared-preset --size 1350x1130) ;;
        aquaero-shared-preset) args=(--page presets --other 2 --demo-aquaero shared-preset --size 1350x1710) ;;
        aquaero-shared-target) args=(--page targets --other 2 --demo-aquaero shared-target --size 1350x1270) ;;
        aquaero-shared-curve) args=(--page controllers --other 2 --demo-aquaero shared-curve --size 1350x1450) ;;
        presets) page=aquaero-presets; args=(--page presets --other 2 --size 1350x1710) ;;
        aquaero-sensors) args=(--page sensors --other 2 --size 1350x1080) ;;
        aquaero-overview) args=(--page overview --other 2 --size 1350x910) ;;
        aquaero-details) args=(--page system --other 2 --size 1350x850) ;;
        rgb) page=farbwerk-usb-rgb; args=(--page rgb --other 12 --size 1350x910) ;;
        farbwerk-usb-sensors) args=(--page sensors --other 12 --size 1350x850) ;;
        farbwerk-usb-details) args=(--page system --other 12 --size 1350x980) ;;
        farbwerk-usb-overview) args=(--page overview --other 12 --size 1350x910) ;;
        highflow-usb-sensors) args=(--page sensors --other 10 --size 1350x850) ;;
        highflow-usb-details) args=(--page system --other 10 --size 1350x980) ;;
        highflow-usb-overview) args=(--page overview --other 10 --size 1350x910) ;;
        mps-sensors) args=(--page sensors --other 11 --size 1350x850) ;;
        mps-details) args=(--page system --other 11 --size 1350x980) ;;
        ampinel-sensors) args=(--page sensors --other 18 --size 1350x850) ;;
        ampinel-details) args=(--page system --other 18 --size 1350x850) ;;
        ampinel-overview) args=(--page overview --other 18 --size 1350x910) ;;
        poweradjust3-sensors) args=(--page sensors --other 9 --size 1350x850) ;;
        poweradjust3-details) args=(--page system --other 9 --size 1350x980) ;;
        poweradjust3-overview) args=(--page overview --other 9 --size 1350x910) ;;
        aquastream-xt-sensors) args=(--page sensors --other 8 --size 1350x850) ;;
        aquastream-xt-details) args=(--page system --other 8 --size 1350x980) ;;
        aquastream-xt-overview) args=(--page overview --other 8 --size 1350x910) ;;
        aquastream-sensors) args=(--page sensors --other 7 --size 1350x850) ;;
        aquastream-details) args=(--page system --other 7 --size 1350x980) ;;
        aquastream-overview) args=(--page overview --other 7 --size 1350x910) ;;
        d5next-sensors) args=(--page sensors --other 4 --size 1350x1030) ;;
        d5next-backup) args=(--page system --other 4 --size 1350x1310) ;;
        d5next-rgbpx)
            view=system
            if [[ "$help" == *"D5 NEXT lighting"* ]]; then view=rgbpx; fi
            args=(--page "$view" --other 4 --size 1350x1240)
            ;;
        pump|d5next-fan|d5next-alarms)
            if [[ "$page" == pump ]]; then page=d5next-pump; fi
            view=sensors
            if [[ "$help" == *"pump, fans"* ]]; then
                view="${page#d5next-}"
                if [[ "$view" == fan ]]; then view=fans; fi
            fi
            args=(--page "$view" --other 4 --size 1350x1030)
            ;;
        leakshield-sensors) args=(--page sensors --other 1 --size 1350x1250) ;;
        quadro) args=(--page other-device --other 3 --demo-quadros 2) ;;
        d5next-overview) args=(--page overview --other 4 --size 1350x910) ;;
        leakshield-overview) args=(--page overview --other 1 --size 1350x910) ;;
        leakshield-details) args=(--page system --other 1 --size 1350x1060) ;;
        quadro-overview) args=(--page overview --other 3 --demo-quadros 2) ;;
        quadro-curve) args=(--page fans --other 3 --demo-quadros 2 --fan 2 --size 1350x1250) ;;
        quadro-sensors) args=(--page sensors --other 3 --demo-quadros 2 --size 1350x1450) ;;
        highflow-overview) args=(--page overview --other 5 --size 1350x910) ;;
        farbwerk360-overview) args=(--page overview --other 6 --size 1350x910) ;;
        farbwerk360-backup) args=(--page system --other 6 --size 1350x1280) ;;
        farbwerk360-sensors) args=(--page sensors --other 6 --size 1350x1280) ;;
        farbwerk360-rgbpx) args=(--page rgbpx --other 6 --size 1350x1280) ;;
        highflow-sensors) args=(--page sensors --other 5 --size 1350x1560) ;;
        highflow-backup) args=(--page system --other 5 --size 1350x1370) ;;
        highflow-names)
            view=system
            if [[ "$help" == *"Edit the channel names of a high flow NEXT"* ]]; then view=names; fi
            args=(--page "$view" --other 5 --size 1350x1150)
            ;;
        highflow-rgbpx)
            view=system
            if [[ "$help" == *"Set RGBpx on a high flow NEXT"* ]]; then view=rgbpx; fi
            args=(--page "$view" --other 5 --size 1350x1430)
            ;;
        highflow-alarms)
            view=system
            if [[ "$help" == *"display, alarms or system"* ]]; then view=alarms; fi
            args=(--page "$view" --other 5 --size 1350x1430)
            ;;
        usb-current)
            view=system
            if [[ "$help" == *"Set the USB current limit of a high flow NEXT"* ]]; then view=usb-current; fi
            args=(--page "$view" --other 5 --size 1350x930)
            ;;
        aquabus)
            view=system
            if [[ "$help" == *"Set the aquabus address of a high flow NEXT"* ]]; then view=aquabus; fi
            args=(--page "$view" --other 5 --size 1350x930)
            ;;
        standby)
            view=system
            if [[ "$help" == *"Set standby on a high flow NEXT"* ]]; then view=standby; fi
            args=(--page "$view" --other 5 --size 1350x930)
            ;;
        display)
            view=system
            if [[ "$help" == *"Set the display of a high flow NEXT"* ]]; then view=display; fi
            args=(--page "$view" --other 5 --size 1350x1570)
            ;;
        quadro-aquabus)
            view=system
            if [[ "$help" == *"Set the aquabus address of a high flow NEXT or QUADRO"* ]]; then view=aquabus; fi
            args=(--page "$view" --other 3 --demo-quadros 2 --size 1350x930)
            ;;
        quadro-details) args=(--page system --other 3 --demo-quadros 2) ;;
        quadro-rgbpx)
            view=system
            if [[ "$help" == *"names, rgbpx"* ]]; then view=rgbpx; fi
            args=(--page "$view" --other 3 --demo-quadros 2 --size 1350x1020)
            ;;
    esac
    if [ -z "${named[$page]:-}" ]; then
        named[$page]=1
        pictures+=("$page light ${args[*]}" "$page dark ${args[*]}")
    fi
done
printf '%s\0' "${pictures[@]}" | xargs -0 -n 1 -P "$jobs" bash -c "draw \"\$1\"" _ || exit 1
