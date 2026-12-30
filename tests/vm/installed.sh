#!/bin/bash
# Runs as root in a system that dualboot.py installed. Prints PASS or FAIL lines.
set -u
here=$(dirname "$(readlink -f "$0")")
phase=$(<"$here/phase")
failures=0
pass() { echo "PASS $*"; }
fail() { echo "FAIL $*"; failures=$((failures + 1)); }

echo "SANDCORE-TEST-BEGIN installed system, $phase"
secure_boot=/sys/firmware/efi/efivars/SecureBoot-8be4df61-93ca-11d2-aa0d-00e098032b8c
echo "INFO SecureBoot=$(od -An -t u1 -j 4 -N 1 "$secure_boot" | tr -d ' ')"
grep -qw boot=live /proc/cmdline && fail "this is the live system" || pass "started from the disk"
for _ in $(seq 60); do
    systemctl is-active --quiet greetd && break
    sleep 1
done
systemctl is-active --quiet greetd && pass "login screen is up" || fail "no login screen"
sandcore --version && pass "sandcore is installed" || fail "no sandcore"

if [[ $phase == first ]]; then
    lsblk -o NAME,SIZE,FSTYPE,PARTTYPENAME,MOUNTPOINTS
    find /boot/efi -type f
    df -h / /boot/efi
    efibootmgr
    dpkg -l live-boot live-config 2>/dev/null | grep -q '^ii' && fail "live packages are left" ||
        pass "live packages are gone"
    id -nG test | grep -qw sudo && pass "the user can use sudo" || fail "no sudo for the user"
    grep -qx LOCAL /etc/adjtime && pass "the clock is kept as Windows expects" || fail "clock: $(cat /etc/adjtime)"
    grep -q 'XKBLAYOUT="de"' /etc/default/keyboard && pass "keyboard layout kept" || fail "keyboard layout"
    apt-get check -qq && pass "packages are consistent" || fail "packages"
    grep -rhE '^(deb|URIs|Suites)' /etc/apt/sources.list /etc/apt/sources.list.d
    grep -rqE '^deb cdrom|^URIs: *cdrom' /etc/apt/sources.list /etc/apt/sources.list.d && fail "updates want the USB stick" ||
        pass "updates do not need the USB stick"
    nm-online -q -t 60
    grep -q trixie-security /etc/apt/sources.list.d/debian.sources && pass "security updates are set up" || fail "no security updates"
    echo "INFO clock: $(date) $(timedatectl show -p NTPSynchronized)"
    apt-get update -qq && pass "package lists load" || fail "package lists"
    apt-cache policy linux-image-amd64 | grep -q 'Candidate:.*bpo13' && pass "driver updates arrive" ||
        fail "no driver updates"
    locale -a | grep -qi '^de_DE' && pass "German is set up" || fail "German is missing"
    # dualboot.py types the name and password once it reads the next line.
    sleep 5
    echo "READY-FOR-LOGIN"
    for _ in $(seq 60); do
        [[ -S /run/user/1000/wayland-1 ]] && break
        sleep 1
    done
    [[ -S /run/user/1000/wayland-1 ]] && pass "login starts Sway" || fail "login did not start Sway"
    for _ in $(seq 20); do
        pgrep -f sandcore-setup >/dev/null && break
        sleep 0.5
    done
    pgrep -f sandcore-setup >/dev/null && pass "the setup assistant opens" || fail "no setup assistant"
    # Before it asks Microsoft for a sign-in code.
    pkill -f sandcore-setup
    windows=$(grep -o "Windows Boot Manager[^']*" /boot/grub/grub.cfg | head -1)
    [[ -n $windows ]] && pass "boot menu offers: $windows" || fail "Windows is not in the boot menu"
    [[ -n $windows ]] && grub-reboot "$windows" && pass "Windows chosen for the next start" || fail "grub-reboot"
fi
echo "INFO failed units: $(systemctl --failed --no-legend --plain | cut -d' ' -f1 | tr '\n' ' ')"
echo "SANDCORE-TEST-END failures=$failures"
sync
