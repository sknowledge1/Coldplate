#!/bin/sh
set -eu
uid=${PKEXEC_UID:?}
user=$(id -nu "$uid")
group=coldplate-boot
rule=/etc/udev/rules.d/71-coldplate-boot.rules
exec 8</etc/udev/rules.d
flock -n 8

case "$1" in
    enable)
        [ ! -e "$rule" ] && [ ! -L "$rule" ] || exit 1
        if [ -e /etc/udev/rules.d/71-coldplate-group.rules ] ||
            grep -Eq 'GROUP[[:space:]]*[:+]?=' /etc/udev/rules.d/70-coldplate.rules 2>/dev/null; then
            exit 1
        fi
        linger=$(loginctl show-user "$uid" -p Linger --value)
        case "$linger" in yes|no) ;; *) exit 1 ;; esac
        if ! getent group "$group" >/dev/null; then
            groupadd --system "$group"
        fi
        entry=$(getent group "$group")
        [ -z "${entry##*:}" ] || exit 1
        gid=$(printf '%s\n' "$entry" | cut -d: -f3)
        if getent passwd | cut -d: -f4 | grep -qx "$gid"; then exit 1; fi
        tmp=$(mktemp "$rule.XXXXXX")
        trap 'rm -f "$tmp"' EXIT
        printf '# Coldplate %s %s\n' "$uid" "$linger" >"$tmp"
        cat >>"$tmp" <<END
KERNEL=="hidraw*", SUBSYSTEM=="hidraw", ATTRS{idVendor}=="0c70", GROUP="$group", MODE="0660"
SUBSYSTEM=="usb", ENV{DEVTYPE}=="usb_device", ATTR{idVendor}=="0c70", GROUP="$group", MODE="0660"
END
        chmod 644 "$tmp"
        usermod -aG "$group" -- "$user"
        trap 'gpasswd -d "$user" "$group"; rm -f "$tmp"' EXIT
        if [ "$linger" = no ]; then loginctl enable-linger "$uid"; fi
        if ! ln "$tmp" "$rule"; then
            if [ "$linger" = no ]; then loginctl disable-linger "$uid"; fi
            exit 1
        fi
        trap - EXIT
        rm -f "$tmp"
        ;;
    disable|keep)
        read -r mark app owner linger <"$rule"
        [ "$mark $app $owner" = "# Coldplate $uid" ] || exit 1
        if [ "$linger" = no ] && [ "$1" = disable ]; then
            loginctl disable-linger "$uid"
        fi
        if id -nG "$user" | tr ' ' '\n' | grep -qx "$group"; then
            gpasswd -d "$user" "$group"
        fi
        rm "$rule"
        ;;
    *) exit 1 ;;
esac
