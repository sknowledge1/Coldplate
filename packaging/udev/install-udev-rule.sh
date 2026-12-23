#!/bin/sh
set -eu

here="$(cd "$(dirname "$0")" && pwd)"
rule_dst=/etc/udev/rules.d/70-coldplate.rules

usage() {
    cat <<EOF
usage: install-udev-rule.sh [--group NAME] [path to 70-coldplate.rules]

Installs the Coldplate udev rule as $rule_dst and
applies it to devices that are already plugged in. Must run as root.

Without --group, the logged-in desktop user gets access (uaccess). With
--group, members of that group get it too (GROUP=, MODE=0660): for
headless machines, lingering services and switched users.

Without a path, it installs the rule that lies beside this script.
EOF
}

group=""
rule_src=""
while [ "$#" -gt 0 ]; do
    case "$1" in
        -h | --help)
            usage
            exit 0
            ;;
        --group)
            if [ "$#" -lt 2 ] || [ -z "$2" ]; then
                echo "--group needs a group name" >&2
                exit 2
            fi
            group="$2"
            shift 2
            ;;
        --group=*)
            group="${1#--group=}"
            [ -n "$group" ] || { echo "--group needs a group name" >&2; exit 2; }
            shift
            ;;
        -*)
            usage >&2
            exit 2
            ;;
        *)
            rule_src="$1"
            shift
            ;;
    esac
done
rule_src="${rule_src:-$here/70-coldplate.rules}"

if [ "$(id -u)" -ne 0 ]; then
    echo "This script must run as root, for example: sudo $0" >&2
    exit 1
fi

if [ -n "$group" ]; then
    case "$group" in
        *[!A-Za-z0-9_.-]* | -*)
            echo "Not a group name: $group" >&2
            exit 2
            ;;
    esac
    if ! getent group "$group" >/dev/null; then
        echo "There is no group $group; create it first, for example: groupadd --system $group" >&2
        exit 1
    fi
fi

rule_tmp="$(mktemp)"
trap 'rm -f "$rule_tmp"' EXIT
if [ -n "$group" ]; then
    sed -E "s/^((KERNEL|SUBSYSTEM)==.*TAG\+=\"uaccess\")$/\1, GROUP=\"$group\", MODE=\"0660\"/" \
        "$rule_src" >"$rule_tmp"
else
    cat "$rule_src" >"$rule_tmp"
fi

install -o root -g root -m 0644 "$rule_tmp" "$rule_dst"
if command -v restorecon >/dev/null 2>&1; then
    restorecon "$rule_dst" || true
fi

udevadm control --reload-rules
udevadm trigger --action=change --subsystem-match=hidraw
udevadm trigger --action=change --subsystem-match=usb --attr-match=idVendor=0c70
udevadm settle --timeout=10 || true

echo "Installed $rule_dst"
