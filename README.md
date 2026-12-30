# Sandcore

A small Debian 13 (trixie, x86_64) system for running many
[Horizon](https://playhorizon.dev/docs) clients and servers on one machine. Horizon is Minecraft:
Java Edition rewritten in Rust. Every instance runs in its own systemd unit with hard memory and
CPU limits.

> **State:** every push builds the ISO and tests it in QEMU, live, installed next to another system and
> with Secure Boot. Real games and real graphics cards are not covered: see [Not verified](#not-verified).

**Installing it on a PC with Windows:** [INSTALL.md](INSTALL.md).

**Using a normal Debian 13 instead, set up by Claude (German):** [DEBIAN.md](DEBIAN.md).

## Build

On Debian 13 (amd64) with 40 GB free, in a folder whose path has no spaces:

```sh
cp build.local.env.example build.local.env   # put your Microsoft client ID in it
sudo ./build.sh
```

This installs the build tools, compiles the launcher and `sandcore`, runs clippy and the tests,
makes both `.deb` files and builds `out/sandcore-amd64.iso` (UEFI and BIOS, with Debian's
installer in the boot menu).

`versions.env` pins what does not come from apt: the launcher's commit, Rust and Flathub's
repository file, the last two by SHA-256. apt packages are the current ones of Debian 13;
the kernel, Mesa and the firmware come from its `trixie-backports`, for graphics cards newer than Debian 13.

**Use your fork:** set `LAUNCHER_REPO`, `LAUNCHER_COMMIT` and `LAUNCHER_VERSION` in
`versions.env`. The build expects upstream's layout: `launcher/Cargo.toml`, a program called
`horizon-launcher`, `packaging/linux/horizon-launcher.desktop` and `packaging/icons/hicolor`.

**Client ID:** Horizon's `docs/forking.md` does not allow other builds to use Horizon's own ID.
Without an ID of yours that Mojang has approved, nobody can sign in with the launcher in the ISO.

**Horizon's own launcher:** `sandcore-official-launcher` downloads Horizon's unmodified release
from Horizon's page, checks it against the SHA-256 in `versions.env` and installs it for the
current user; `horizon-launcher` and `sandcore` then use it. It has Horizon's sign-in. The ISO
does not contain it, `--remove` undoes it, and the live system forgets it on shutdown. The pin is for
the first download; afterwards it updates itself and checks Horizon's signature. Ask the Horizon project before you publish a system that relies on it.

**On GitHub:** `.github/workflows/build.yml` runs the same `build.sh` in a Debian 13 container on
every push, tests the ISO in QEMU and keeps it as an artifact. The repository variable
`HORIZON_MSA_CLIENT_ID` sets the client ID; without it the ISO cannot sign anyone in.

## First use

`Super` is the Windows key.

| Keys | Does |
| --- | --- |
| Super+Return | terminal |
| Super+L | launcher window |
| Super+S | app store |
| Super+1, Super+2 | desktop, game grid |
| Super+G | tile the games again |
| Super+F | one window in full screen |
| Super+Shift+Q, Super+Shift+E | close window, log out |

After the first login the assistant `sandcore-setup` does the first five of these steps and creates the
instance `main`. By hand:

```sh
nmtui                                   # Wi-Fi
sandcore-official-launcher              # Horizon's own launcher, if the ISO has no client ID
horizon-launcher install latest         # Horizon's signed release
horizon-launcher account sign-in        # once for each account; the code works on any device
horizon-launcher prepare --download     # Minecraft's files from Mojang, for an owner

sandcore create main --account Alex --memory-mb 4096
sandcore create bot-1 --account Steve --memory-mb 2048 --profile background --connect localhost
sandcore create lobby --type server --memory-mb 3072 --port 25565 --accept-eula
sandcore start-all
sandcore status
```

Neither the game nor Minecraft's files are in the image. `prepare` runs a Java that the launcher
downloads from Mojang, once. Playing and hosting use no Java.

## Instances

One file each, `~/.config/sandcore/instances/<name>.toml`; see [examples](examples).

| Field | Meaning |
| --- | --- |
| `name`, `type` | `client` or `server` |
| `version` | an installed Horizon tag, or `latest` |
| `account` | name or UUID of a signed-in account (clients) |
| `memory_mb` | hard limit for all processes together (`memory.max`) |
| `swap_mb` | swap on top, 0 by default |
| `vram_mb` | share of the VRAM budget (clients) |
| `cpu_weight` | 1 to 10000, 100 is normal |
| `cpu_pinning` | CPUs to run on, such as `0-3,8` |
| `launch_args` | game arguments (clients; the launcher's `server` command takes none) |
| `autostart` | started when the session opens |
| `profile` | `normal` or `background` |
| `connect`, `port`, `accept_eula` | server to join; port and EULA of a server |

Commands: `create`, `list`, `start`, `stop`, `restart`, `status`, `logs`, `start-all`,
`stop-all`, and `grid`, which tiles the windows.

**Limits.** `sandcore start` reads the limits back from `/sys/fs/cgroup` and stops the instance
if they are not the configured ones. An instance that goes over its memory is killed as a whole.

**Budgets.** A start is refused, with the numbers, when the limits of running instances plus the
new one exceed RAM less `reserve_ram_mb`, when too little memory is free now, or when clients'
`vram_mb` exceed video memory less `reserve_vram_mb`. Sandcore does not limit VRAM per process:
this is a check before the start, not a limit. The defaults (1536 MB, 768 MB in the background)
are guesses until measured. GPUs that report no memory of their own count against RAM.

**Accounts.** Each client passes `--account` to `horizon-launcher play`, which applies to that
launch only. The launcher's selected account is global, but it is neither used nor changed.

**Background profile.** Before each start it writes these keys to the instance's `options.txt`:
10 FPS (the lowest Horizon accepts), render distance 2, simulation distance 5, sound off, and
the cheapest clouds, particles, shadows and mipmaps. All exist in Horizon's `options_file.rs`.

**Sign-ins** are kept by the launcher in an encrypted file only your user can read, because the
image has no keyring service.

## Measuring

```sh
sandcore-measure --counts "1 4 8" bot-1 bot-2 bot-3 bot-4 bot-5 bot-6 bot-7 bot-8
sandcore-tune-test zram 8192 -- --counts 8 bot-1 ...
```

The first prints RAM, CPU, GPU load and VRAM for each count, and stops at the first refused
start. The second measures one change before, with and after, then takes it back.

The image enables no zram, KSM or sysctl change: nothing has been measured, so nothing has shown
that it helps. Instances have no swap by default, so zram cannot help them until `swap_mb` is set.

## NVIDIA

The free driver works out of the box. For NVIDIA's own, run `sandcore-nvidia-install` on the
installed system and read what it says first. Debian 13 has version 550.

## What is in the image

Every package is listed with its reason in [image/package-lists](image/package-lists).
Recommended packages are not installed. Sizes calculated from Debian 13.8's package index:

| | Packages | Installed | Download |
| --- | --- | --- | --- |
| System without the app store, Horizon and Sandcore | 347 | 1260 MiB | 407 MiB |
| Added by the app store | 131 | 266 MiB | 50 MiB |

About 40 % of the system is firmware and microcode. The app store does not start with the session, so it
should use no memory until opened; `tests/vm/run.py` measures what it uses then. To leave it out,
delete `image/package-lists/appstore.list.chroot` and the check for Flathub in `image/hooks`.

Xwayland is not included: Horizon and its launcher are Wayland programs.

## Test in QEMU

```sh
sudo apt-get install --no-install-recommends qemu-system-x86 ovmf python3
python3 tests/vm/run.py out/sandcore-amd64.iso
```

Boots the ISO by BIOS and UEFI, starts three instances, reads their limits from the kernel and
checks refusals, the memory limit, restart and stop. The instances run
`tests/vm/fake-horizon-launcher`, a stand-in: the real game needs an account and a GPU.

## Switching to a fork

What Sandcore relies on was read in upstream's source at the pinned commit. A fork must keep
`play` (with `--instance`, `--account`, `--version`, `--server` and `--arg`), `server`,
`instance list` and `create`, `account list` and `versions --installed`, all with `--json`.
Without the `server` command, clients still work but servers do not start.

## Verified

GitHub Actions run 52650963162 (2026-12-30) built the ISO and both `.deb` files with `build.sh`
and booted the live system in QEMU, by BIOS and by UEFI. All 33 checks passed each time: Sway starts,
the real launcher runs, three instances start with the cgroup limits they were given (read back
from the kernel), an instance over budget is refused, one over its memory limit is killed
without touching the others, and stopping leaves no process behind. The instances ran a
stand-in for the game, not Horizon itself.

In that VM the idle system used 639 to 658 MiB of RAM; GNOME Software's own process group
used 156 to 159 MiB.

## Not verified

- Installing next to a real Windows: the test uses partitions like Windows' and a stand-in for its boot program.
- Any real hardware: graphics, sound, Wi-Fi.
- Real clients and servers: sign-in, several accounts at once, rendering, the grid with game windows.
- RAM, VRAM, CPU and GPU figures for 1, 4 and 8 clients, the machine's limit, and any effect of
  zram, KSM or sysctl changes.
- The NVIDIA script.
