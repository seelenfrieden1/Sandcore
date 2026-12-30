# Sandcore

Runs many Horizon instances (Minecraft: Java Edition in Rust, no JVM) at once. README.md explains the
tools, INSTALL.md the Sandcore ISO, DEBIAN.md the way now preferred: normal Debian 13 next to Windows,
set up and tuned on the machine itself.

## The user

New to Linux. Explain in simple words, in the language of their latest message, and explain technical
terms. They want to run many instances at once, as fast as the PC allows.

## Rules

- Windows is on the same disk. Never format, delete, resize or mount for writing a partition that was
  there before Debian, including an old Linux partition whose origin is unknown.
- `sudo` needs the user's password: give them the command to run in their terminal. Never ask for it.
- Pin a version and checksum for everything that does not come from apt.
- Horizon's own client ID must not be put into another build, and its launcher is never bundled:
  `sandcore-official-launcher` downloads it at the user's request. The user has no client ID.
- This repository is public: no names, account data or details of the user's PC in it.
- Enable zram, KSM or sysctl changes only if a measurement on this PC shows that they help.
- Say plainly what was not tested.

## Setting up a normal Debian 13

Everything here ran only in QEMU, and only as the Sandcore ISO. The packages have never been installed on
a normal Debian desktop. Take one step at a time and check each before the next.

1. Look first: `lsblk -f`, `uname -r`, `lspci -nnk`, `free -h`, `mokutil --sb-state`, `systemctl --failed`,
   and that Windows is in the boot menu.
2. Suggest a restore point (for example Timeshift, not onto a Windows partition) before larger changes.
3. Newer drivers for new graphics cards: add `trixie-backports` and copy
   `image/includes-early/etc/apt/preferences.d/sandcore-backports`, which takes only the kernel, Mesa and
   firmware from there. Components: `main contrib non-free non-free-firmware`. Keep the old kernel installed as
   a fallback. Afterwards check `vulkaninfo --summary` (package `vulkan-tools`) for the real card, not llvmpipe.
4. The `sandcore` and `horizon-launcher` packages: `build.sh` makes the whole ISO and installs build tools.
   To make only the packages, follow its steps for them with `packaging/launcher/build-deb.sh` and
   `packaging/build-deb.sh`. Read what they install before installing them on a desktop system.
5. `sandcore-official-launcher`, then `sandcore-setup`. The user signs in to Microsoft themselves.
6. Start one real instance first. Then measure 1, 4 and 8 with `sandcore-measure`, and only then tune.
   Compare a session on Sway, which the game grid needs, with the normal desktop.

## Checks

`cargo fmt --check`, `cargo clippy` and `cargo test` in `sandcore/`; `shellcheck` for the scripts. Pushes that
change more than `.md` files build the ISO and test it on GitHub Actions.
