#!/bin/sh
# Installs the Coldplate udev rule and applies it to devices that are already
# plugged in. Must run as root.
#
# Usage: install-udev-rule.sh [path to 70-coldplate.rules]
set -eu

here="$(cd "$(dirname "$0")" && pwd)"
rule_src="${1:-$here/70-coldplate.rules}"
rule_dst=/etc/udev/rules.d/70-coldplate.rules

if [ "$(id -u)" -ne 0 ]; then
    echo "This script must run as root, for example: sudo $0" >&2
    exit 1
fi

install -o root -g root -m 0644 "$rule_src" "$rule_dst"
if command -v restorecon >/dev/null 2>&1; then
    restorecon "$rule_dst" || true
fi

udevadm control --reload-rules
udevadm trigger --action=change --subsystem-match=hidraw
udevadm trigger --action=change --subsystem-match=usb --attr-match=idVendor=0c70
udevadm settle --timeout=10 || true

echo "Installed $rule_dst"
