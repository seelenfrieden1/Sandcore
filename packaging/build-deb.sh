#!/usr/bin/env bash
# Packages sandcore with its session: build-deb.sh BINARY STAGE OUTDIR
# STAGE must not exist yet.
set -euo pipefail
binary=$1 stage=$2 out=$3
here=$(cd "$(dirname "$0")" && pwd)
version=$(sed -n 's/^version = "\(.*\)"/\1/p' "$here/../sandcore/Cargo.toml" | head -1)
mkdir "$stage"
tree=$stage/tree
install -Dm755 "$binary" "$tree/usr/bin/sandcore"
install -m755 "$here"/bin/* "$tree/usr/bin/"
install -Dm644 "$here/etc/sway.conf" "$tree/etc/sandcore/sway.conf"
install -Dm644 "$here/systemd/user-delegate.conf" \
  "$tree/usr/lib/systemd/system/user@.service.d/50-sandcore-delegate.conf"
mkdir -p "$tree/usr/share/sandcore"
grep '^OFFICIAL_LAUNCHER_' "$here/../versions.env" > "$tree/usr/share/sandcore/official-launcher.env"
doc=$tree/usr/share/doc/sandcore
mkdir -p "$doc/examples"
install -m644 "$here"/../examples/*.toml "$doc/examples/"
install -m644 "$here/../README.md" "$doc/README.md"
install -m644 "$here/../LICENSE" "$doc/copyright"

mkdir -p "$stage/debian"
printf 'Source: sandcore\n\nPackage: sandcore\nArchitecture: amd64\n' > "$stage/debian/control"
linked=$(cd "$stage" && dpkg-shlibdeps -O tree/usr/bin/sandcore | sed -n 's/^shlibs:Depends=//p')
[[ -n $linked ]] || { echo "dpkg-shlibdeps found no libraries" >&2; exit 1; }

mkdir -p "$tree/DEBIAN"
echo /etc/sandcore/sway.conf > "$tree/DEBIAN/conffiles"
cat > "$tree/DEBIAN/control" <<EOF
Package: sandcore
Version: $version
Architecture: amd64
Maintainer: Sandcore <root@localhost>
Section: games
Priority: optional
Installed-Size: $(du -sk --exclude=DEBIAN "$tree" | cut -f1)
Depends: $linked, ca-certificates, curl, dbus-user-session, foot, horizon-launcher, jq, libpam-systemd, procps, sway, systemd (>= 257)
Description: Runs many Horizon clients and servers at once
 Starts each instance in its own systemd unit with enforced memory and CPU
 limits, refuses starts that would exceed the RAM or VRAM budget, and tiles the
 game windows in a grid on Sway.
EOF
find "$tree" -type d -exec chmod 755 {} +
dpkg-deb --root-owner-group --build "$tree" "$out/sandcore_${version}_amd64.deb"
