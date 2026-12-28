#!/bin/sh
# Builds Tacita for Linux: a package for Debian, Ubuntu and derivatives, and an archive
# that runs from any folder. Both end up in build/linux/.
#
# They work on systems at least as recent as the one that builds them.
set -eu
umask 022
cd "$(dirname "$0")/../.."

version=$(sed -n 's/^version: *\([0-9.]*\).*/\1/p' pubspec.yaml)
arch=$(dpkg --print-architecture)
case $arch in
  amd64) folder=x64 ;;
  *) folder=$arch ;;
esac

flutter build linux --release
bundle=build/linux/$folder/release/bundle
root=$(mktemp -d)
trap 'rm -rf "$root"' EXIT
chmod 755 "$root"

# The program looks for its files beside itself, so they stay together.
install -d "$root/opt" "$root/usr/share/doc/tacita" "$root/DEBIAN"
cp -r "$bundle" "$root/opt/tacita"
install -Dm644 -t "$root/usr/share/applications" linux/package/im.tacita.app.desktop
install -Dm644 -t "$root/usr/share/icons/hicolor/scalable/apps" linux/package/im.tacita.app.svg
install -m644 ../LICENSE "$root/usr/share/doc/tacita/copyright"
chmod -R u=rwX,go=rX "$root/opt"

# The oldest C library that has every function in use.
glibc=$(find "$bundle" -type f \( -name tacita -o -name '*.so' \) -exec objdump -T {} + |
  grep -o 'GLIBC_[0-9.]*' | sort -uV | tail -n 1 | cut -d_ -f2)

cat > "$root/DEBIAN/control" <<CONTROL
Package: tacita
Version: $version
Architecture: $arch
Maintainer: Simo23-M <76664967+Simo23-M@users.noreply.github.com>
Installed-Size: $(du -sk "$root/opt" | cut -f1)
Depends: libc6 (>= $glibc), libstdc++6, libgcc-s1, libgtk-3-0 | libgtk-3-0t64, libsecret-1-0, libgstreamer1.0-0, libgstreamer-plugins-base1.0-0, gstreamer1.0-plugins-base, gstreamer1.0-plugins-good
Recommends: gstreamer1.0-libav, gstreamer1.0-plugins-bad, gstreamer1.0-plugins-ugly, gnome-keyring | kwalletmanager | keepassxc
Section: net
Priority: optional
Homepage: https://github.com/Simo23-M/tacita-im
Description: experimental private messenger
 End-to-end encrypted messages and calls through a relay that anyone can run and that learns
 as little as possible. Nobody has audited it yet.
CONTROL

deb=build/linux/tacita_${version}_$arch.deb
dpkg-deb --root-owner-group --build "$root" "$deb"

tar=build/linux/tacita-$version-linux-$arch.tar.gz
tar -C "$root/opt" --owner=0 --group=0 -czf "$tar" tacita
echo "$tar"
