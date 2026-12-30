#!/usr/bin/env python3
"""Installs Sandcore from the ISO next to a stand-in for Windows and checks what happened to it.

    sudo apt-get install --no-install-recommends qemu-system-x86 ovmf python3 python3-virt-firmware \\
        grub-common grub-efi-amd64-bin ntfs-3g dosfstools e2fsprogs mtools fdisk xorriso cpio sbsigntool tzdata
    sudo python3 tests/vm/dualboot.py out/sandcore-amd64.iso

One disk has free space: the installer must use only that, and both systems must start afterwards.
The other has none: the installer must stop and change nothing. Windows itself is not involved; its
place is taken by partitions of the same types and an EFI program that says it was started.
"""
import argparse
import contextlib
import datetime
import hashlib
import json
import pathlib
import shutil
import socket
import subprocess
import sys
import tempfile
import threading
import time
import zoneinfo

from run import HERE, OVMF, UNIT, WANT, credential, uefi

MIB = 1 << 20
ESP = "C12A7328-F81F-11D2-BA4B-00A0C93EC93B"
RESERVED = "E3C9E316-0B5C-4DB8-817D-F92DF00215AE"
DATA = "EBD0A0A2-B9E5-4433-87C0-68B6B72699C7"
RECOVERY = "DE94BBA4-06D1-4D40-A16A-BFD50179D6AC"
LINUX = "0FC63DAF-8483-4772-8E79-3D69D8477DE4"
STARTED = "FAKE-WINDOWS-STARTED"
# Answers for the questions a person would answer. The account exists only in this throwaway machine.
ANSWERS = """d-i debian-installer/locale string de_DE.UTF-8
d-i keyboard-configuration/xkb-keymap select de
d-i netcfg/choose_interface select auto
d-i passwd/user-fullname string Test
d-i passwd/username string test
d-i passwd/user-password password test
d-i passwd/user-password-again password test
d-i user-setup/allow-password-weak boolean true
d-i time/zone string Europe/Berlin
d-i partman-partitioning/confirm_write_new_label boolean true
d-i partman/choose_partition select finish
d-i partman/confirm boolean true
d-i partman/confirm_nooverwrite boolean true
d-i finish-install/reboot_in_progress note
d-i debian-installer/exit/poweroff boolean true
"""
problems = []


def check(good, text):
    print(("PASS " if good else "FAIL ") + text, flush=True)
    if not good:
        problems.append(text)


def tool(*command, **options):
    return subprocess.run([str(c) for c in command], check=True, stdout=subprocess.PIPE, **options).stdout


def make_disk(path, fake_efi, free_mib, temp):
    """A disk laid out like a Windows 11 PC's, with FREE_MIB unused after drive C."""
    sizes = [("esp", ESP, 100), ("reserved", RESERVED, 16), ("c", DATA, 4096), (None, None, free_mib),
             ("recovery", RECOVERY, 600), ("linux", LINUX, 512)]
    start, table = 1, ["label: gpt"]
    parts = {}
    for name, kind, size in sizes:
        if name:
            table.append(f"start={start}MiB, size={size}MiB, type={kind}")
            parts[name] = (start * MIB, size * MIB)
        start += size
    with open(path, "wb") as disk:
        disk.truncate((start + 1) * MIB)
    tool("sfdisk", "--quiet", path, input="\n".join(table).encode())

    tree = temp / f"{path.stem}-files"
    tree.mkdir()
    (tree / "important.txt").write_text("the user's file\n" * 5000)
    for name, (offset, size) in parts.items():
        image = temp / f"{path.stem}-{name}.img"
        with open(image, "wb") as f:
            f.truncate(size)
        if name == "esp":
            tool("mkfs.fat", "-F", "32", image)
            tool("mmd", "-i", image, "::/EFI", "::/EFI/Microsoft", "::/EFI/Microsoft/Boot", "::/EFI/Boot")
            bcd = temp / "BCD"
            bcd.write_bytes(b"stand-in for the boot configuration data")
            tool("mcopy", "-i", image, fake_efi, "::/EFI/Microsoft/Boot/bootmgfw.efi")
            tool("mcopy", "-i", image, bcd, "::/EFI/Microsoft/Boot/BCD")
            tool("mcopy", "-i", image, fake_efi, "::/EFI/Boot/bootx64.efi")
        elif name in ("c", "recovery"):
            tool("mkntfs", "--force", "--quick", "--quiet", image)
            tool("ntfscp", "--force", image, tree / "important.txt", "important.txt")
        elif name == "linux":
            tool("mke2fs", "-q", "-t", "ext4", "-d", tree, image)
        else:
            image.write_bytes(b"\xa5" * size)
        tool("dd", f"if={image}", f"of={path}", "bs=1M", f"seek={offset // MIB}", "conv=notrunc,sparse",
             stderr=subprocess.DEVNULL)
        image.unlink()
    return parts


def digest(path, offset, size):
    total = hashlib.sha256()
    with open(path, "rb") as disk:
        disk.seek(offset)
        while size:
            block = disk.read(min(size, 16 * MIB))
            total.update(block)
            size -= len(block)
    return total.hexdigest()


def table(path):
    return json.loads(tool("sfdisk", "--json", path))["partitiontable"]["partitions"]


def esp_files(path, parts):
    where = f"{path}@@{parts['esp'][0]}"
    names = ["/EFI/Microsoft/Boot/bootmgfw.efi", "/EFI/Microsoft/Boot/BCD", "/EFI/Boot/bootx64.efi"]
    return {name: hashlib.sha256(tool("mcopy", "-i", where, "::" + name, "-")).hexdigest() for name in names}


def state(path, parts):
    return {
        "table": {(p["start"], p["size"], p["type"], p["uuid"]) for p in table(path)},
        "esp": esp_files(path, parts),
        "data": {name: digest(path, *parts[name]) for name in parts if name != "esp"},
    }


def compare(before, after, when):
    check(before["table"] <= after["table"], f"{when}: every old partition is where it was")
    check(before["esp"] == after["esp"], f"{when}: Windows' boot files are unchanged")
    for name, value in before["data"].items():
        check(value == after["data"][name], f"{when}: partition '{name}' is unchanged, byte for byte")


class Machine:
    def __init__(self, name, disk, variables, logs, temp, secure=False, extra=()):
        self.log = logs / f"dualboot-{name}.log"
        self.log.write_text("")
        self.last_picture = None
        self.monitor = temp / f"{name}.qmp"
        # Windows keeps the PC's clock in local time.
        clock = datetime.datetime.now(zoneinfo.ZoneInfo("Europe/Berlin")).strftime("%Y-%m-%dT%H:%M:%S")
        self.process = subprocess.Popen([
            "qemu-system-x86_64", "-machine", "q35,accel=kvm:tcg", "-cpu", "max", "-smp", "2",
            "-m", "4096", "-rtc", f"base={clock}", "-display", "none", "-vga", "virtio", "-no-reboot",
            "-serial", f"file:{self.log}", "-qmp", f"unix:{self.monitor},server=on,wait=off",
            "-nic", "user,model=virtio-net-pci",
            "-drive", f"file={disk},format=raw,if=none,id=disk,discard=unmap",
            "-device", "nvme,drive=disk,serial=sandcoretest",
            *uefi(variables, secure), *extra])

    def text(self):
        return self.log.read_text(errors="replace")

    def wait(self, seconds, until=None):
        """Until the machine is off, or the log has UNTIL. Says whether that happened in time."""
        end = time.monotonic() + seconds
        while time.monotonic() < end:
            if until and until in self.text():
                return True
            if self.process.poll() is not None:
                return until is None or until in self.text()
            time.sleep(1)
        return False

    def stop(self):
        if self.process.poll() is None:
            self.process.kill()
        self.process.wait()

    def command(self, commands, pause=0.0):
        with socket.socket(socket.AF_UNIX) as s:
            s.connect(str(self.monitor))
            stream = s.makefile("rw")
            stream.readline()
            for command in [{"execute": "qmp_capabilities"}, *commands]:
                stream.write(json.dumps(command) + "\n")
                stream.flush()
                while "return" not in (answer := json.loads(stream.readline())):
                    if "error" in answer:
                        raise RuntimeError(answer["error"])
                time.sleep(pause)

    def type(self, keys):
        for key in keys:
            self.command([{"execute": "send-key", "arguments": {"keys": [{"type": "qcode", "data": key}]}}])
            time.sleep(2 if key == "ret" else 0.3)

    def picture(self, name):
        """Saves the screen, unless it looks like the last one."""
        path = self.log.with_name(f"{self.log.stem}-{name}.png")
        with contextlib.suppress(OSError, RuntimeError, ValueError):
            self.command([{"execute": "screendump", "arguments": {"filename": str(path.resolve()), "format": "png"}}])
        if path.exists():
            data = path.read_bytes()
            if data == self.last_picture:
                path.unlink()
            self.last_picture = data


def installer(iso, temp):
    """Kernel, initrd with the answers, and the boot line of the ISO's own menu entry."""
    target = temp / "installer"
    target.mkdir()
    for name in ("install/vmlinuz", "install/initrd.gz", "boot/grub/install_start.cfg"):
        tool("xorriso", "-osirrox", "on", "-indev", iso, "-extract", "/" + name,
             target / pathlib.Path(name).name, stderr=subprocess.DEVNULL)
    lines = (target / "install_start.cfg").read_text().split("next to Windows", 1)[1].splitlines()
    line = next(x for x in lines if x.strip().startswith("linux")).split(maxsplit=2)[2]
    answers = temp / "answers"
    answers.mkdir()
    (answers / "preseed.cfg").write_text(ANSWERS)
    extra = tool("cpio", "--quiet", "-o", "-H", "newc", input=b"preseed.cfg\n", cwd=answers)
    initrd = target / "initrd.gz"
    initrd.chmod(0o644)
    data = initrd.read_bytes()
    initrd.write_bytes(data + b"\0" * (-len(data) % 4) + extra)
    line = line.replace("--- quiet", "") + " priority=critical DEBCONF_DEBUG=developer log_host=10.0.2.2"
    print("menu entry:", line, flush=True)
    return ["-kernel", str(target / "vmlinuz"), "-initrd", str(initrd), "-append", line,
            "-device", "qemu-xhci", "-drive", f"file={iso},format=raw,if=none,id=stick,readonly=on",
            "-device", "usb-storage,drive=stick"]


def with_port(extra, port):
    """The same boot, with its system log sent to PORT."""
    return [x.replace("log_host=10.0.2.2", f"log_host=10.0.2.2 log_port={port}") for x in extra]


def receive_syslog(path, port):
    """An installer sends its system log here (log_host)."""
    with socket.socket(socket.AF_INET, socket.SOCK_DGRAM) as s, open(path, "wb", buffering=0) as log:
        s.bind(("127.0.0.1", port))
        while True:
            log.write(s.recv(65536).rstrip() + b"\n")


def start_installed(phase, disk, variables, args, temp, secure=False):
    share = temp / f"share-{phase}"
    share.mkdir()
    # The unit runs guest.sh.
    shutil.copy(HERE / "installed.sh", share / "guest.sh")
    (share / "phase").write_text(phase + "\n")
    return Machine(phase, disk, variables, args.logs, temp, secure, [
        "-drive", f"file=fat:{share},format=raw,if=none,id=sctest,readonly=on",
        "-device", "virtio-blk-pci,drive=sctest,serial=sctest",
        *credential("systemd.extra-unit.sandcore-vmtest.service", UNIT),
        *credential("systemd.unit-dropin.multi-user.target", WANT)])


def report(machine):
    for line in machine.text().splitlines():
        line = line.strip()
        if line.startswith("FAIL"):
            problems.append(line)
        print("   ", line)
    sys.stdout.flush()


def main():
    parser = argparse.ArgumentParser(description=__doc__.splitlines()[0])
    parser.add_argument("iso", type=pathlib.Path)
    parser.add_argument("--logs", type=pathlib.Path, default=pathlib.Path("."))
    parser.add_argument("--install-timeout", type=int, default=1500)
    args = parser.parse_args()
    args.logs.mkdir(parents=True, exist_ok=True)
    with tempfile.TemporaryDirectory(dir=".") as folder:
        temp = pathlib.Path(folder).resolve()
        run(args, temp)
    print(f"DUALBOOT-TEST-END failures={len(problems)}")
    for problem in problems:
        print("  ", problem)
    sys.exit(1 if problems else 0)


def run(args, temp):
    config = temp / "fake.cfg"
    config.write_text(f"serial --unit=0 --speed=115200\nterminal_output serial\necho {STARTED}\nsleep 3\nhalt\n")
    fake = temp / "fake.efi"
    tool("grub-mkstandalone", "-O", "x86_64-efi", "-o", fake, f"boot/grub/grub.cfg={config}")
    disk, full = temp / "disk.img", temp / "full.img"
    parts, full_parts = make_disk(disk, fake, 40960, temp), make_disk(full, fake, 900, temp)
    before, full_before = state(disk, parts), state(full, full_parts)
    full_whole = digest(full, 0, full.stat().st_size)
    variables, full_variables = temp / "vars.fd", temp / "full-vars.fd"
    for target in (variables, full_variables):
        shutil.copy(OVMF / "OVMF_VARS_4M.fd", target)

    logs = {5514: args.logs / "dualboot-install-syslog.log", 5515: args.logs / "dualboot-nospace-syslog.log"}
    for port, path in logs.items():
        threading.Thread(target=receive_syslog, args=(path, port), daemon=True).start()
    extra = installer(args.iso.resolve(), temp)
    print("== installing: one disk with free space, one without", flush=True)
    good = Machine("install", disk, variables, args.logs, temp, extra=with_port(extra, 5514))
    bad = Machine("nospace", full, full_variables, args.logs, temp, extra=with_port(extra, 5515))
    began = time.monotonic()
    finished, last_log, quiet = False, b"", 0
    for number in range(args.install_timeout // 15):
        finished = good.wait(15)
        if number < 24:
            bad.picture(f"{number:03}")
        if finished:
            break
        good.picture(f"{number:03}")
        log = logs[5514].read_bytes()
        quiet = quiet + 1 if log == last_log else 0
        last_log = log
        if quiet >= 24:
            print("INFO the installer's log has been silent for 6 minutes, giving up", flush=True)
            break
    print(f"INFO installing took {time.monotonic() - began:.0f} s", flush=True)
    good.stop()
    # By now the other one has long reached the partitioning and waits there.
    asked = bad.process.poll() is None
    bad.stop()
    check(asked, "without free space the installer stops and asks")
    check(digest(full, 0, full.stat().st_size) == full_whole, "without free space nothing is written to the disk")
    log = logs[5515].read_text(errors="replace")
    choices = [x for x in log.splitlines() if "init_automatically_partition" in x and "hoices" in x.lower()]
    print("\n".join(choices[:6]))
    check("partman" in log, "without free space the installer got as far as the partitioning")
    check(not any("some_device" in x or "lvm" in x.lower() for x in choices),
          "erasing the whole disk is not offered")
    check(finished, "the installation finishes")
    print(tool("sfdisk", "--list", disk).decode(), flush=True)
    compare(before, state(disk, parts), "after installing")
    if not finished:
        return

    print("== first start", flush=True)
    first = start_installed("first", disk, variables, args, temp)
    if first.wait(300, "READY-FOR-LOGIN"):
        first.type([*"test", "ret", *"test", "ret"])
    first.wait(180)
    first.stop()
    report(first)
    check("SANDCORE-TEST-END failures=0" in first.text(), "the installed system works")

    print("== Windows from the boot menu", flush=True)
    windows = Machine("windows", disk, variables, args.logs, temp)
    check(windows.wait(90, STARTED), "the boot menu starts Windows' boot program")
    windows.stop()

    print("== Secure Boot", flush=True)
    secure_variables = temp / "secure-vars.fd"
    tool("virt-fw-vars", "--input", variables, "--output", secure_variables, "--enroll-redhat", "--secure-boot")
    secure = start_installed("secureboot", disk, secure_variables, args, temp, secure=True)
    secure.wait(300)
    secure.stop()
    report(secure)
    check("INFO SecureBoot=1" in secure.text() and "SANDCORE-TEST-END failures=0" in secure.text(),
          "the installed system starts with Secure Boot on")
    where = f"{disk}@@{parts['esp'][0]}"
    signed = subprocess.run(["mdir", "-i", where, "::/EFI/debian/shimx64.efi"], stdout=subprocess.DEVNULL).returncode == 0
    check(signed, "the boot program for Secure Boot is installed")
    if signed:
        shim = temp / "shim.efi"
        shim.write_bytes(tool("mcopy", "-i", where, "::/EFI/debian/shimx64.efi", "-"))
        print(tool("sbverify", "--list", shim, stderr=subprocess.STDOUT).decode())
    compare(before, state(disk, parts), "at the end")


if __name__ == "__main__":
    main()
