#!/bin/bash
# Runs as root inside the live image (see run.py). Prints PASS or FAIL lines.
set -u
here=$(dirname "$(readlink -f "$0")")
failures=0
pass() { echo "PASS $*"; }
fail() { echo "FAIL $*"; failures=$((failures + 1)); }
# check NAME EXPECTED ACTUAL
check() { if [[ $2 == "$3" ]]; then pass "$1 = $3"; else fail "$1: expected '$2', got '$3'"; fi; }

echo "SANDCORE-TEST-BEGIN $(uname -r) $([[ -d /sys/firmware/efi ]] && echo UEFI || echo BIOS)"
secure_boot=/sys/firmware/efi/efivars/SecureBoot-8be4df61-93ca-11d2-aa0d-00e098032b8c
[[ -e $secure_boot ]] && echo "INFO SecureBoot=$(od -An -t u1 -j 4 -N 1 "$secure_boot" | tr -d ' ')"
for _ in $(seq 180); do
    [[ -S /run/user/1000/wayland-1 ]] && break
    sleep 1
done
[[ -S /run/user/1000/wayland-1 ]] && pass "Sway session is up" || fail "no Sway session"
sleep 3
user=$(id -nu 1000)
as_user() {
    runuser -u "$user" -- env "HOME=$(getent passwd 1000 | cut -d: -f6)" XDG_RUNTIME_DIR=/run/user/1000 \
        DBUS_SESSION_BUS_ADDRESS=unix:path=/run/user/1000/bus "$@"
}
home=$(getent passwd 1000 | cut -d: -f6)

# Stopped at once: it would download the launcher and ask Microsoft for a sign-in code.
pgrep -f sandcore-setup >/dev/null && pass "the setup assistant opens by itself" || fail "no setup assistant"
pkill -f sandcore-setup
pkill -f sandcore-official-launcher
sleep 1
as_user sandcore-official-launcher --remove # it may have been that fast

echo "== real launcher"
if as_user horizon-launcher --json account list; then pass "launcher runs"; else fail "launcher does not run"; fi

echo "== Horizon's own launcher"
nm-online -q -t 60
# Without a network, so that nothing reaches Microsoft: the answer shows whether sign-in is built in.
sign_in() {
    unshare --net timeout 30 runuser -u "$user" -- env "HOME=$home" XDG_RUNTIME_DIR=/run/user/1000 \
        horizon-launcher account sign-in 2>&1
}
official=$home/.local/share/sandcore/official-launcher/horizon-launcher
pins=/usr/share/sandcore/official-launcher.env
answer=$(sign_in)
echo "own build: $answer"
cp "$pins" /run/pins
sed -i 's/^OFFICIAL_LAUNCHER_SHA256=.*/OFFICIAL_LAUNCHER_SHA256=0000000000000000000000000000000000000000000000000000000000000000/' "$pins"
message=$(as_user sandcore-official-launcher 2>&1)
[[ $message == *"expected checksum"* && ! -e $official ]] && pass "wrong checksum refused" || fail "wrong checksum: $message"
cp /run/pins "$pins"
as_user sandcore-official-launcher && [[ -x $official ]] && pass "installed" || fail "not installed"
as_user horizon-launcher --json account list && pass "it runs" || fail "it does not run"
answer=$(sign_in)
echo "Horizon's: $answer"
[[ -n $answer && $answer != *HORIZON_MSA_CLIENT_ID* ]] && pass "it has Microsoft sign-in" || fail "no sign-in"
as_user sandcore-official-launcher --remove && [[ ! -e $official ]] && pass "removed" || fail "not removed"

echo "== setup assistant"
echo "INFO kernel and drivers: $(dpkg-query -W -f '${Package} ${Version}  ' linux-image-amd64 mesa-vulkan-drivers firmware-amd-graphics)"
grep -q 'XKBLAYOUT="de"' /etc/default/keyboard && pass "keyboard layout" || fail "keyboard layout"
# A stand-in that remembers what was done and fails the first sign-in.
mkdir -p /usr/local/stub && cat > /usr/local/stub/horizon-launcher <<'EOF'
#!/bin/bash
did=/tmp/stub-launcher
echo "$*" >> $did.log
case "$*" in
    "--json account list")
        [[ -e $did.in ]] && who='{"name":"Alex","uuid":"1","selected":true}'
        echo "{\"accounts\":[${who:-}],\"sign_in_configured\":true}" ;;
    "account sign-in") if [[ -e $did.failed ]]; then touch $did.in; else touch $did.failed; exit 1; fi ;;
    "--json versions --installed") [[ -e $did.version ]] && echo '{"installed":["v1"]}' || echo '{"installed":[]}' ;;
    "install latest") touch $did.version ;;
esac
EOF
chmod 755 /usr/local/stub/horizon-launcher
as_user env PATH=/usr/local/stub:/usr/bin:/bin sandcore-setup <<<$'\nn' | tail -25
check "steps" "account sign-in,account sign-in,install latest,prepare --download" \
    "$(grep -v json /tmp/stub-launcher.log | paste -sd,)"
[[ -e $home/.local/state/sandcore/setup-done ]] && pass "it finishes" || fail "it does not finish"
grep -q 'account = "Alex"' "$home/.config/sandcore/instances/main.toml" && pass "first instance" || fail "no first instance"
as_user env PATH=/usr/local/stub:/usr/bin:/bin sandcore-setup <<<n >/dev/null
check "steps repeated by a second run" 4 "$(grep -vc json /tmp/stub-launcher.log)"
rm "$home/.config/sandcore/instances/main.toml"

echo "== instances"
install -m755 "$here/fake-horizon-launcher" /usr/local/bin/fake-horizon-launcher
as_user mkdir -p "$home/.config/sandcore"
printf 'launcher = "/usr/local/bin/fake-horizon-launcher"\nreserve_ram_mb = 512\n' |
    as_user tee "$home/.config/sandcore/config.toml" >/dev/null
as_user sandcore create alpha --account Alex --memory-mb 512 --vram-mb 16 --cpu-weight 50 --cpu-pinning 0
as_user sandcore create beta --account Steve --memory-mb 384 --vram-mb 16 --cpu-weight 300 --cpu-pinning 0-1 \
    --profile background
as_user sandcore create lobby --type server --memory-mb 256 --port 25570 --accept-eula
as_user sandcore create hog --account Alex --memory-mb 300 --vram-mb 16
as_user sandcore create huge --account Alex --memory-mb 999999
for name in alpha beta lobby; do
    as_user sandcore start "$name" && pass "start $name" || fail "start $name"
done

cgroup() { echo "/sys/fs/cgroup$(as_user systemctl --user show "sandcore-$1.service" --property=ControlGroup --value)"; }
limits() { # NAME MEMORY-MB WEIGHT CPUS
    local dir
    dir=$(cgroup "$1")
    echo "cgroup of $1: $dir"
    check "$1 memory.max" $(($2 * 1048576)) "$(<"$dir/memory.max")"
    check "$1 memory.swap.max" 0 "$(<"$dir/memory.swap.max")"
    check "$1 cpu.weight" "$3" "$(<"$dir/cpu.weight")"
    check "$1 cpuset.cpus" "$4" "$(cat "$dir/cpuset.cpus" 2>&1)"
    # The launcher, its loop's sleep and the helper in another session.
    local count
    count=$(wc -l < "$dir/cgroup.procs")
    ((count >= 3)) && pass "$1 has all $count processes in its cgroup" || fail "$1 has only $count processes"
}
limits alpha 512 50 0
limits beta 384 300 0-1
limits lobby 256 100 ""
as_user sandcore status
check "enforced instances" 3 "$(as_user sandcore status --json alpha beta lobby | jq '[.[] | select(.limits_enforced)] | length')"
as_user sandcore logs alpha | grep -q -- '--account Alex' && pass "alpha plays as Alex" || fail "alpha's account"
as_user sandcore logs beta | grep -q -- '--account Steve' && pass "beta plays as Steve" || fail "beta's account"
grep -qx 'maxFps:10' "$home/.local/share/fake-launcher/beta/options.txt" && pass "background profile written" ||
    fail "background profile"
grep -qx 'server-port=25570' "$home/.local/share/sandcore/servers/lobby/server.properties" &&
    pass "server port written" || fail "server port"

echo "== budgets"
if message=$(as_user sandcore start huge 2>&1); then fail "huge started"; else
    [[ $message == *"budget exceeded"* ]] && pass "refused: $message" || fail "wrong reason: $message"
fi

echo "== a limit that is reached"
as_user sandcore start hog && pass "start hog" || fail "start hog"
sleep 15
check "hog ends as" oom-kill "$(as_user systemctl --user show sandcore-hog.service --property=Result --value)"
check "alpha after the kill" active "$(as_user systemctl --user is-active sandcore-alpha.service)"

echo "== restart and stop"
as_user sandcore restart beta && pass "restart beta" || fail "restart beta"
as_user sandcore stop-all && pass "stop-all" || fail "stop-all"
check "left-over processes" 0 "$(pgrep -fc 'sleep 1000|fake-horizon-launcher (play|server)')"

echo "== app store"
as_user systemd-run --user --quiet --unit=appstore-test --property=MemoryAccounting=yes \
    gnome-software --gapplication-service && sleep 30
echo "INFO gnome-software idle memory: $(($(<"$(echo "/sys/fs/cgroup$(as_user systemctl --user show appstore-test.service --property=ControlGroup --value)")/memory.current") / 1048576)) MiB"
as_user systemctl --user stop appstore-test
as_user flatpak remotes | grep -q flathub && pass "Flathub is set up" || fail "no Flathub"
echo "INFO memory in use when idle: $(free -m | awk '/^Mem:/ { print $3 }') MiB"
echo "INFO failed units: $(systemctl --failed --no-legend --plain | cut -d' ' -f1 | tr '\n' ' ')"
echo "SANDCORE-TEST-END failures=$failures"
