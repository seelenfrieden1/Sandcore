#!/usr/bin/env bash
# Packages a built launcher: build-deb.sh BINARY SOURCE REPO COMMIT VERSION STAGE OUTDIR
# STAGE must not exist yet.
set -euo pipefail
binary=$1 source=$2 repo=$3 commit=$4 version=$5 stage=$6 out=$7
mkdir "$stage"
tree=$stage/tree
install -Dm755 "$binary" "$tree/usr/lib/horizon-launcher/horizon-launcher"
strip --strip-unneeded "$tree/usr/lib/horizon-launcher/horizon-launcher"

mkdir -p "$tree/usr/bin"
cat > "$tree/usr/bin/horizon-launcher" <<'EOF'
#!/bin/sh
export HORIZON_LAUNCHER_DESKTOP_EXEC=/usr/bin/horizon-launcher
# Horizon's own release, if this user installed it with sandcore-official-launcher. It updates
# itself and checks Horizon's signature, because new versions of the game can need a new launcher.
official=${XDG_DATA_HOME:-$HOME/.local/share}/sandcore/official-launcher/horizon-launcher
[ ! -x "$official" ] || exec "$official" "$@"
# The package manager updates this one, so its own updater stays off.
export HORIZON_LAUNCHER_NO_SELF_UPDATE=1
exec /usr/lib/horizon-launcher/horizon-launcher "$@"
EOF
chmod 755 "$tree/usr/bin/horizon-launcher"
install -Dm644 "$source/packaging/linux/horizon-launcher.desktop" \
  "$tree/usr/share/applications/horizon-launcher.desktop"
mkdir -p "$tree/usr/share/icons"
cp -R "$source/packaging/icons/hicolor" "$tree/usr/share/icons/"

doc=$tree/usr/share/doc/horizon-launcher
mkdir -p "$doc"
{
  echo "Horizon launcher, built for Sandcore from source."
  echo "Source: $repo"
  echo "Commit: $commit"
  echo
  echo "Copyright: the Horizon contributors"
  echo "License: LGPL-3.0-or-later"
  echo
  cat "$source/LICENSE"
} > "$doc/copyright"
install -m644 "$source/THIRD_PARTY_NOTICES.md" "$doc/"

# Libraries the launcher links.
mkdir -p "$stage/debian"
printf 'Source: horizon-launcher\n\nPackage: horizon-launcher\nArchitecture: amd64\n' > "$stage/debian/control"
linked=$(cd "$stage" && dpkg-shlibdeps -O tree/usr/lib/horizon-launcher/horizon-launcher |
  sed -n 's/^shlibs:Depends=//p')
[[ -n $linked ]] || { echo "dpkg-shlibdeps found no libraries" >&2; exit 1; }
# Libraries the launcher and the game open while they run (Horizon's nix/horizon-client.nix), less
# X11's, which Sandcore's Wayland session does not use.
opened="libasound2t64, libegl1, libudev1, libvulkan1, libwayland-client0, libwayland-cursor0, libwayland-egl1, libxkbcommon0"

mkdir -p "$tree/DEBIAN"
cat > "$tree/DEBIAN/control" <<EOF
Package: horizon-launcher
Version: $version+sandcore1
Architecture: amd64
Maintainer: Sandcore <root@localhost>
Section: games
Priority: optional
Installed-Size: $(du -sk --exclude=DEBIAN "$tree" | cut -f1)
Depends: $linked, $opened, ca-certificates
Description: Launcher for Horizon, Minecraft: Java Edition rewritten in Rust
 Installs, prepares and starts Horizon clients and servers.
 Built from commit $commit.
EOF
find "$tree" -type d -exec chmod 755 {} +
dpkg-deb --root-owner-group --build "$tree" "$out/horizon-launcher_$version+sandcore1_amd64.deb"
