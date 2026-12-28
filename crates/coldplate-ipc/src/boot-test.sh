#!/bin/sh
set -eu
HOME=$(mktemp -d)
export HOME
trap 'rm -rf "$HOME"' EXIT
mkdir "$HOME/rules" "$HOME/bin"
export PATH="$HOME/bin:$PATH"
cat >"$HOME/bin/systemd-analyze" <<'VERIFY'
#!/bin/sh
[ "$1" = --user ] && [ "$2" = verify ] && [ -f "$3" ] && [ ! -e "$HOME/invalid" ]
VERIFY
chmod +x "$HOME/bin/systemd-analyze"
setup=$1
access=$2
body=$3
unit=$HOME/.config/systemd/user/coldplated.service
rule=$HOME/rules/71-coldplate-boot.rules
echo no >"$HOME/linger"

cat >"$HOME/stubs" <<'STUBS'
id() {
    case "$1" in
        -u) echo 1234 ;;
        -nu) echo test ;;
        -nG) cat "$HOME/member" ;;
        *) exit 2 ;;
    esac
}
systemctl() { [ "$*" = "--user show-environment" ]; }
getent() {
    case "$1" in
        group) echo 'coldplate-boot:x:570:' ;;
        passwd) echo 'test:x:1234:1234:' ;;
    esac
}
usermod() { echo coldplate-boot >"$HOME/member"; }
gpasswd() { rm "$HOME/member"; }
loginctl() {
    case "$1" in
        show-user) cat "$HOME/linger" ;;
        enable-linger) echo yes >"$HOME/linger" ;;
        disable-linger) echo no >"$HOME/linger" ;;
        *) exit 2 ;;
    esac
}
pkexec() (
    if [ -e "$HOME/cancel" ]; then exit "$(cat "$HOME/cancel")"; fi
    export PKEXEC_UID=1234
    [ "$*" = "sh -s Reason for $(cat "$HOME/action")" ] || exit 3
    "$@"
)
STUBS
stubs=$(cat "$HOME/stubs")
exercise() {
    echo "$1" >"$HOME/action"
    sh -c "$stubs
$setup" setup "$1" "$stubs
$access" "$body" "Reason for $1"
}
[ "$(exercise status)" = off ]
echo 'GROUP="fans"' >"$HOME/rules/70-coldplate.rules"
[ "$(exercise status)" = manual ]
if exercise enable; then exit 1; fi
rm "$HOME/rules/70-coldplate.rules"
touch "$HOME/invalid"
actual=0
exercise enable || actual=$?
[ "$actual" = 78 ]
[ "$(exercise status)" = off ]
[ ! -e "$HOME/member" ]
[ "$(cat "$HOME/linger")" = no ]
rm "$HOME/invalid"
for code in 126 127; do
    echo "$code" >"$HOME/cancel"
    actual=0
    exercise enable || actual=$?
    [ "$actual" = "$code" ]
    [ "$(exercise status)" = off ]
    [ ! -f "$unit" ]
    rm "$HOME/cancel"
done
echo manual >"$unit"
[ "$(exercise status)" = manual ]
if exercise enable; then exit 1; fi
exercise disable
[ "$(cat "$unit")" = manual ]
rm "$unit"
for before in no yes; do
    echo "$before" >"$HOME/linger"
    exercise enable
    [ "$(exercise status)" = on ]
    [ "$(exercise package)" = native ]
    [ "$(cat "$unit")" = "$body" ]
    [ "$(cat "$HOME/linger")" = yes ]
    echo 126 >"$HOME/cancel"
    actual=0
    exercise disable || actual=$?
    [ "$actual" = 126 ]
    [ "$(exercise status)" = on ]
    rm "$HOME/cancel"
    exercise disable
    [ "$(exercise status)" = off ]
    [ ! -e "$HOME/member" ]
    [ "$(cat "$HOME/linger")" = "$before" ]
done
echo no >"$HOME/linger"
exercise enable
rm "$unit"
[ "$(exercise status)" = partial ]
exercise keep
[ "$(cat "$HOME/linger")" = yes ]
[ ! -e "$rule" ]
[ "$(exercise status)" = off ]
echo '# Coldplate 999 no' >"$rule"
[ "$(exercise status)" = manual ]
exercise disable
[ -e "$rule" ]
