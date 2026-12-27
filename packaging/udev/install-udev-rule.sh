#!/bin/sh
set -eu

rule_dst=/etc/udev/rules.d/70-coldplate.rules

if [ "$#" -ne 1 ]; then
    echo "usage: install-udev-rule.sh 70-coldplate.rules" >&2
    echo "Access for a group: see \"Before login\" in docs/01_user-guide.md." >&2
    exit 2
fi
if [ "$(id -u)" -ne 0 ]; then
    echo "This script must run as root, for example: sudo $0 70-coldplate.rules" >&2
    exit 1
fi

rule_tmp="$(mktemp)"
trap 'rm -f "$rule_tmp"' EXIT
cat <"$1" >"$rule_tmp"

install -o root -g root -m 0644 "$rule_tmp" "$rule_dst"
if command -v restorecon >/dev/null 2>&1; then
    restorecon "$rule_dst" || true
fi

udevadm control --reload-rules
udevadm trigger --action=change --subsystem-match=hidraw
udevadm trigger --action=change --subsystem-match=usb --attr-match=idVendor=0c70
udevadm settle --timeout=10 || true

echo "Installed $rule_dst"
