#!/usr/bin/env bash
# Builds the Sandcore ISO from a clean Debian 13 (amd64) host:  sudo ./build.sh
# Results: out/sandcore-amd64.iso, out/*.deb, out/SHA256SUMS and out/packages.txt
set -euo pipefail
cd "$(dirname "$(readlink -f "$0")")"
root=$PWD
work=$root/work
out=$root/out
say() { printf '\n== %s\n' "$*"; }
die() { printf 'error: %s\n' "$*" >&2; exit 1; }

# shellcheck source=versions.env
. ./versions.env
if [[ -f build.local.env ]]; then
  # shellcheck source=/dev/null
  . ./build.local.env
fi
client_id=${HORIZON_MSA_CLIENT_ID:-}

[[ $EUID -eq 0 ]] || die "run it as root: sudo ./build.sh"
# shellcheck source=/dev/null
. /etc/os-release
[[ ${ID:-} == debian && ${VERSION_ID:-} == 13 ]] || die "needs Debian 13, this is ${PRETTY_NAME:-unknown}"
[[ $(dpkg --print-architecture) == amd64 ]] || die "needs amd64"
[[ $root != *[[:space:]]* ]] || die "live-build can't work in a path with spaces: $root"
if [[ -z $client_id && ${ALLOW_NO_SIGN_IN:-0} != 1 ]]; then
  die "HORIZON_MSA_CLIENT_ID is not set (see build.local.env.example)"
fi
mkdir -p "$work" "$out"
free=$(df --output=avail -BG "$work" | tail -1 | tr -dc 0-9)
((free >= 40)) || die "needs 40 GB free in $work, there are $free"

# Compiling runs as the person who called sudo; only apt and live-build need root.
builder=${SUDO_USER:-root}
as_builder() { runuser -u "$builder" -- env HOME="$work/home" "$@"; }

say "Build tools"
export DEBIAN_FRONTEND=noninteractive
apt-get update
apt-get install -y --no-install-recommends \
  build-essential ca-certificates cmake curl dpkg-dev git pkg-config xz-utils \
  libasound2-dev libfontconfig-dev libudev-dev libvulkan-dev libwayland-dev \
  libx11-xcb-dev libxkbcommon-x11-dev \
  debootstrap dosfstools isolinux live-build mtools squashfs-tools syslinux-common xorriso

mkdir -p "$work/home" "$work/download" "$work/cargo"
chown "$builder" "$work" "$out" "$work/home" "$work/download" "$work/cargo"

# fetch URL SHA256 FILE
fetch() {
  if ! echo "$2  $3" | sha256sum --check --status 2>/dev/null; then
    as_builder curl --fail --location --proto '=https' --retry 3 --output "$3.part" "$1"
    echo "$2  $3.part" | sha256sum --check --quiet || die "$1 does not have the pinned checksum"
    mv "$3.part" "$3"
  fi
}

say "Rust $RUST_VERSION"
rust=$work/rust-$RUST_VERSION
if [[ ! -x $rust/bin/cargo ]]; then
  name=rust-$RUST_VERSION-x86_64-unknown-linux-gnu
  fetch "https://static.rust-lang.org/dist/$name.tar.xz" "$RUST_SHA256" "$work/download/$name.tar.xz"
  unpacked=$(as_builder mktemp -d "$work/rust-installer.XXXXXX")
  as_builder tar -xJf "$work/download/$name.tar.xz" -C "$unpacked" --strip-components=1
  as_builder "$unpacked/install.sh" --prefix="$rust" --disable-ldconfig \
    --components=rustc,cargo,rust-std-x86_64-unknown-linux-gnu,clippy-preview,rustfmt-preview
  rm -rf "${unpacked:?}"
fi
cargo_env=(env "PATH=$rust/bin:/usr/bin:/bin" "CARGO_HOME=$work/cargo")

say "Launcher $LAUNCHER_COMMIT"
source=$work/launcher-$LAUNCHER_COMMIT
if [[ ! -d $source/.git ]]; then
  as_builder git init --quiet "$source"
fi
if [[ $(as_builder git -C "$source" rev-parse --verify --quiet HEAD || true) != "$LAUNCHER_COMMIT" ]]; then
  as_builder git -C "$source" fetch --depth 1 "$LAUNCHER_REPO" "$LAUNCHER_COMMIT"
  as_builder git -C "$source" checkout --quiet --detach FETCH_HEAD
fi
[[ $(as_builder git -C "$source" rev-parse HEAD) == "$LAUNCHER_COMMIT" ]] || die "wrong launcher commit"
# RUSTFLAGS replaces the repository's -Zthreads=8, as its own release builds do.
as_builder "${cargo_env[@]}" \
  RUSTFLAGS=-Cdebuginfo=0 \
  HORIZON_MSA_CLIENT_ID="$client_id" \
  HORIZON_LAUNCHER_VERSION="$LAUNCHER_VERSION" \
  cargo build --release --locked --manifest-path "$source/launcher/Cargo.toml" \
  --target-dir "$work/target-launcher"

say "sandcore: format, clippy, tests, build"
manifest=(--manifest-path "$root/sandcore/Cargo.toml")
target=(--locked --target-dir "$work/target-sandcore")
as_builder "${cargo_env[@]}" cargo fmt --check "${manifest[@]}"
as_builder "${cargo_env[@]}" cargo clippy --all-targets "${manifest[@]}" "${target[@]}" -- -D warnings
as_builder "${cargo_env[@]}" cargo test "${manifest[@]}" "${target[@]}"
as_builder "${cargo_env[@]}" cargo build --release "${manifest[@]}" "${target[@]}"

say "Debian packages"
rm -f "${out:?}"/*.deb
stage=$(mktemp -d "$work/stage.XXXXXX")
bash packaging/launcher/build-deb.sh "$work/target-launcher/release/horizon-launcher" \
  "$source" "$LAUNCHER_REPO" "$LAUNCHER_COMMIT" "$LAUNCHER_VERSION" "$stage/launcher" "$out"
bash packaging/build-deb.sh "$work/target-sandcore/release/sandcore" "$stage/sandcore" "$out"
rm -rf "${stage:?}"

say "Image"
fetch "$FLATHUB_URL" "$FLATHUB_SHA256" "$work/download/flathub.flatpakrepo"
live=$work/live
mkdir -p "$live"
cd "$live"
if [[ -d config ]]; then
  lb clean
  rm -rf "${live:?}/config"
fi
lb config \
  --mode debian \
  --distribution trixie \
  --architecture amd64 \
  --archive-areas "main contrib non-free non-free-firmware" \
  --apt-recommends false \
  --debootstrap-options "--variant=minbase" \
  --linux-flavours amd64 \
  --firmware-chroot false \
  --firmware-binary true \
  --security true \
  --updates true \
  --backports true \
  --binary-image iso-hybrid \
  --bootloaders "syslinux,grub-efi" \
  --uefi-secure-boot enable \
  --debian-installer live \
  --debian-installer-gui false \
  --bootappend-install "file=/cdrom/install/sandcore.cfg" \
  --bootappend-live "boot=live components quiet hostname=sandcore keyboard-layouts=$LIVE_KEYBOARD" \
  --image-name sandcore \
  --iso-application Sandcore \
  --iso-volume SANDCORE \
  --memtest none
includes=config/includes.chroot_after_packages
early=config/includes.chroot_before_packages
mkdir -p "$early"
cp -R "$root"/image/includes-early/. "$early/"
cp "$root"/image/package-lists/*.list.chroot config/package-lists/
cp "$root"/image/hooks/*.hook.chroot config/hooks/normal/
cp "$out"/*.deb config/packages.chroot/
mkdir -p config/bootloaders config/includes.binary
cp -R "$root"/image/bootloaders/. config/bootloaders/
cp -R "$root"/image/binary/. config/includes.binary/
cp -R "$root"/image/includes/. "$includes/"
install -Dm644 "$work/download/flathub.flatpakrepo" "$includes/etc/flatpak/remotes.d/flathub.flatpakrepo"
# The checkout may come from a file system without Unix modes.
chown -R root:root "$includes" "$early"
find "$includes" "$early" -type d -exec chmod 755 {} +
find "$includes" "$early" -type f -exec chmod 644 {} +
chmod 755 "$includes/usr/lib/live/config/2000-sandcore"
lb build 2>&1 | tee "$out/live-build.log"

iso=sandcore-amd64.hybrid.iso
[[ -f $iso ]] || die "live-build made no $iso, see out/live-build.log"
cp "$iso" "$out/sandcore-amd64.iso"
chroot chroot dpkg-query -W -f '${Installed-Size}\t${Package}\t${Version}\n' | sort -rn > "$out/packages.txt"
cd "$out"
sha256sum -- *.iso *.deb > SHA256SUMS
chown -R "$builder" "$out"
say "Done"
cat SHA256SUMS
