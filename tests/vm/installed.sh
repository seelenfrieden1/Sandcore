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
    # dualboot.py types the name and password once it reads the next line.
    sleep 5
    echo "READY-FOR-LOGIN"
    for _ in $(seq 60); do
        [[ -S /run/user/1000/wayland-1 ]] && break
        sleep 1
    done
    [[ -S /run/user/1000/wayland-1 ]] && pass "login starts Sway" || fail "login did not start Sway"
    windows=$(grep -o "Windows Boot Manager[^']*" /boot/grub/grub.cfg | head -1)
    [[ -n $windows ]] && pass "boot menu offers: $windows" || fail "Windows is not in the boot menu"
    grub-reboot "$windows" && pass "Windows chosen for the next start" || fail "grub-reboot"
fi
echo "INFO failed units: $(systemctl --failed --no-legend --plain | cut -d' ' -f1 | tr '\n' ' ')"
echo "SANDCORE-TEST-END failures=$failures"
sync
