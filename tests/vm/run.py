#!/usr/bin/env python3
"""Boots the ISO in QEMU, by BIOS, by UEFI and with Secure Boot at the same time, and runs guest.sh in it.

    sudo apt-get install --no-install-recommends qemu-system-x86 ovmf python3
    python3 tests/vm/run.py out/sandcore-amd64.iso

The ISO is not changed: a systemd credential passed through SMBIOS adds the test unit, and the
scripts come on a second, read-only disk. QEMU has no GPU, so this proves nothing about rendering.
"""
import argparse
import base64
import json
import pathlib
import shutil
import socket
import subprocess
import sys
import tempfile
import threading
import time

HERE = pathlib.Path(__file__).resolve().parent
OVMF = pathlib.Path("/usr/share/OVMF")
UNIT = """[Unit]
Description=Sandcore VM test
After=multi-user.target
[Service]
Type=oneshot
StandardOutput=file:/dev/ttyS0
StandardError=inherit
ExecStart=/bin/sh -c 'mkdir -p /run/sctest && mount -o ro /dev/disk/by-id/virtio-sctest-part1 /run/sctest && bash /run/sctest/guest.sh'
ExecStopPost=/bin/systemctl --no-block poweroff
"""
WANT = "[Unit]\nWants=sandcore-vmtest.service\n"


def credential(name, text):
    data = base64.b64encode(text.encode()).decode()
    return ["-smbios", f"type=11,value=io.systemd.credential.binary:{name}={data}"]


def uefi(variables, secure):
    """QEMU's options for UEFI. Secure Boot needs system management mode to protect its keys."""
    code = "OVMF_CODE_4M.secboot.fd" if secure else "OVMF_CODE_4M.fd"
    options = [
        "-drive", f"if=pflash,format=raw,readonly=on,file={OVMF}/{code}",
        "-drive", f"if=pflash,format=raw,file={variables}",
    ]
    if secure:
        options += ["-machine", "smm=on", "-global", "driver=cfi.pflash01,property=secure,value=on"]
    return options


def press_return(path, stop):
    """The boot menu waits for a key. Return picks its first entry, the live system."""
    with socket.socket(socket.AF_UNIX) as s:
        for _ in range(50):
            try:
                s.connect(str(path))
                break
            except OSError:
                time.sleep(0.2)
        stream = s.makefile("rw")
        stream.readline()
        commands = [{"execute": "qmp_capabilities"}]
        key = {"keys": [{"type": "qcode", "data": "ret"}]}
        commands += [{"execute": "send-key", "arguments": key}] * 6
        for command in commands:
            if stop.is_set():
                return
            stream.write(json.dumps(command) + "\n")
            stream.flush()
            time.sleep(5)


def boot(firmware, args, results):
    with tempfile.TemporaryDirectory() as temp:
        temp = pathlib.Path(temp)
        share = temp / "share"
        share.mkdir()
        for name in ("guest.sh", "fake-horizon-launcher"):
            shutil.copy(HERE / name, share / name)
        log = args.logs / f"vm-{firmware}.log"
        command = [
            "qemu-system-x86_64", "-machine", "q35,accel=kvm:tcg", "-cpu", "max",
            "-smp", "2", "-m", str(args.memory), "-display", "none", "-vga", "virtio",
            "-no-reboot", "-serial", f"file:{log}",
            "-qmp", f"unix:{temp}/qmp,server=on,wait=off",
            "-cdrom", str(args.iso), "-boot", "d",
            "-nic", "user,model=virtio-net-pci",
            "-drive", f"file=fat:{share},format=raw,if=none,id=sctest,readonly=on",
            "-device", "virtio-blk-pci,drive=sctest,serial=sctest",
            *credential("systemd.extra-unit.sandcore-vmtest.service", UNIT),
            *credential("systemd.unit-dropin.multi-user.target", WANT),
        ]
        if firmware != "bios":
            secure = firmware == "secureboot"
            variables = temp / "vars.fd"
            shutil.copy(OVMF / ("OVMF_VARS_4M.ms.fd" if secure else "OVMF_VARS_4M.fd"), variables)
            command += uefi(variables, secure)
        stop = threading.Event()
        vm = subprocess.Popen(command)
        keys = threading.Thread(target=press_return, args=(temp / "qmp", stop), daemon=True)
        keys.start()
        try:
            vm.wait(timeout=args.timeout)
        except subprocess.TimeoutExpired:
            vm.kill()
            vm.wait()
        stop.set()
        text = log.read_text(errors="replace") if log.exists() else ""
        passed = "SANDCORE-TEST-END failures=0" in text
        if firmware == "secureboot":
            passed = passed and "INFO SecureBoot=1" in text
        results[firmware] = (text, passed)


def main():
    parser = argparse.ArgumentParser(description=__doc__.splitlines()[0])
    parser.add_argument("iso", type=pathlib.Path)
    parser.add_argument("--firmware", choices=["bios", "uefi", "secureboot", "all"], default="all")
    parser.add_argument("--memory", type=int, default=4096, help="MiB for each machine")
    parser.add_argument("--timeout", type=int, default=600, help="seconds until a machine is given up")
    parser.add_argument("--logs", type=pathlib.Path, default=pathlib.Path("."))
    args = parser.parse_args()
    if not args.iso.is_file():
        parser.error(f"no such file: {args.iso}")
    args.logs.mkdir(parents=True, exist_ok=True)
    chosen = ["bios", "uefi", "secureboot"] if args.firmware == "all" else [args.firmware]
    results = {}
    threads = [threading.Thread(target=boot, args=(f, args, results)) for f in chosen]
    for thread in threads:
        thread.start()
    for thread in threads:
        thread.join()
    good = True
    for firmware in chosen:
        text, passed = results.get(firmware, ("", False))
        print(f"===== {firmware}: {'passed' if passed else 'FAILED'}\n{text}")
        good &= passed
    sys.exit(0 if good else 1)


if __name__ == "__main__":
    main()
