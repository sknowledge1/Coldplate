#!/bin/sh
set -eu
dir=${XDG_CONFIG_HOME:-$HOME/.config}/systemd/user
unit=$dir/coldplated.service
link=$dir/default.target.wants/coldplated.service
rule=/etc/udev/rules.d/71-coldplate-boot.rules
uid=$(id -u)
if [ "$1" != status ] && [ "$1" != package ]; then
    mkdir -p "$dir"
    exec 9<"$dir"
    flock -n 9
fi
managed=false
own=false
if [ -f "$unit" ] && [ ! -L "$unit" ] && grep -qx '# Coldplate before login' "$unit"; then
    managed=true
fi
if [ -f "$rule" ] && grep -q "^# Coldplate $uid " "$rule"; then own=true; fi
linked=false
if [ "$(readlink "$link" || :)" = ../coldplated.service ]; then linked=true; fi

as_root() {
    printf 'set -- %s\n%s\n' "$2" "$3" | pkexec sh -s "$1"
}

manual=false
if [ -e /etc/udev/rules.d/71-coldplate-group.rules ] ||
    grep -Eq 'GROUP[[:space:]]*[:+]?=' /etc/udev/rules.d/70-coldplate.rules 2>/dev/null; then
    manual=true
fi
case "$1" in
    package)
        if "$managed"; then sed -n '2s/^# Package //p' "$unit"; fi
        ;;
    status)
        if "$managed" && "$linked" && "$own" && [ "$(cat "$unit")" = "$3" ] &&
            [ "$(loginctl show-user "$uid" -p Linger --value)" = yes ] &&
            id -nG "$uid" | tr ' ' '\n' | grep -qx coldplate-boot; then
            echo on
        elif "$managed" || "$own"; then
            echo partial
        elif [ -e "$unit" ] || [ -L "$unit" ] || [ -e "$link" ] || [ -L "$link" ] ||
             [ -e "$rule" ] || "$manual"; then
            echo manual
        else
            echo off
        fi
        ;;
    enable)
        [ ! -e "$rule" ] && ! "$manual" || exit 1
        [ ! -e "$link" ] && [ ! -L "$link" ] || exit 1
        systemctl --user show-environment >/dev/null
        mkdir -p "$dir/default.target.wants"
        tmp=$(mktemp "$dir/.coldplate.XXXXXX")
        trap 'rm -f "$tmp"' EXIT
        printf '%s\n' "$3" >"$tmp"
        ln -T "$tmp" "$unit"
        if ! systemd-analyze --user verify "$unit"; then
            if [ "$unit" -ef "$tmp" ]; then rm "$unit"; fi
            exit 78
        fi
        as_root "$4" enable "$2" || {
            code=$?
            if [ "$unit" -ef "$tmp" ]; then rm "$unit"; fi
            exit "$code"
        }
        ln -sT ../coldplated.service "$link"
        ;;
    disable|keep)
        if "$own"; then as_root "$4" "$1" "$2"; fi
        if "$linked" && { "$managed" || { "$own" && [ ! -e "$unit" ]; }; }; then rm "$link"; fi
        if "$managed"; then rm "$unit"; fi
        ;;
    *) exit 1 ;;
esac
