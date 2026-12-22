#!/bin/bash
# Build a release in dist/, for the processor it's run on:
#
#   scripts/package-linux.sh
#
#   dist/drift_<version>_amd64.deb            for Debian, Ubuntu and what's made from them
#   dist/Drift-<version>-linux-x86_64.tar.gz  the same files, to unpack into ~/.local or /usr/local
#
# Drift uses the WebKitGTK the system has, which the .deb names as something it needs. That keeps
# the download small, and the system's updates keep the engine safe. The program needs a C library
# at least as new as the one here, so build on the oldest system it's meant for.
set -euo pipefail
cd "$(dirname "$0")/.."

for tool in cargo dpkg-deb dpkg-shlibdeps desktop-file-validate; do
  command -v "$tool" >/dev/null || { echo "$tool is missing: sudo apt install dpkg-dev desktop-file-utils" >&2; exit 1; }
done

# The compiler writes where each source file was into the program. Not whose home folder that was.
export CARGO_ENCODED_RUSTFLAGS="--remap-path-prefix=$HOME=/build"
cargo build --release --locked -p drift-linux
if grep -aqF "$HOME/" target/release/drift; then echo "the program still names $HOME" >&2; exit 1; fi
version=$(sed -n 's/^version = "\(.*\)"/\1/p' Cargo.toml | head -1)
id=io.github.beroris.drift
res=platforms/linux/res
work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT
mkdir -p dist
rm -f dist/drift_*.deb dist/Drift-*-linux-*.tar.gz

# What goes under /usr, or under ~/.local.
fill() {
  install -Dm755 target/release/drift "$1/bin/drift"
  install -Dm644 "$res/$id.desktop" "$1/share/applications/$id.desktop"
  install -Dm644 "$res/$id.metainfo.xml" "$1/share/metainfo/$id.metainfo.xml"
  install -Dm644 assets/icon.svg "$1/share/icons/hicolor/scalable/apps/$id.svg"
  install -Dm644 assets/icon.png "$1/share/icons/hicolor/256x256/apps/$id.png"
  install -Dm644 LICENSE "$1/share/doc/drift/LICENSE"
  install -Dm644 assets/fonts/Geist-LICENSE.txt "$1/share/doc/drift/Geist-LICENSE.txt"
  install -Dm644 ui/shared/bangs-LICENSE.txt "$1/share/doc/drift/bangs-LICENSE.txt"
  install -Dm644 platforms/linux/lists/README.md "$1/share/doc/drift/lists.md"
}
desktop-file-validate "$res/$id.desktop"

# The .deb.
root=$work/deb
umask 022
fill "$root/usr"
# What the password dialog says when this copy updates itself.
install -Dm644 "$res/$id.policy" "$root/usr/share/polkit-1/actions/$id.policy"
cat > "$root/usr/share/doc/drift/copyright" <<'EOF'
Format: https://www.debian.org/doc/packaging-manuals/copyright-format/1.0/
Upstream-Name: Drift
Source: https://github.com/Beroris/drift

Files: *
Copyright: Beroris
License: GPL-3

License: GPL-3
 The whole text is in /usr/share/common-licenses/GPL-3. The font, the list of
 bangs and the ad lists have licences of their own, in the files beside this one.
EOF
arch=$(dpkg --print-architecture)
mkdir -p "$work/debian" "$root/DEBIAN"
printf 'Source: drift\n\nPackage: drift\nArchitecture: any\n' > "$work/debian/control"
# Which packages have the libraries the program uses, and the oldest version of each that will do.
needs=$(cd "$work" && dpkg-shlibdeps -O deb/usr/bin/drift | sed -n 's/^shlibs:Depends=//p')
# The interface to WebKitGTK is built for 2.52, whatever the library's own list of names says.
needs=$(sed -E 's/libwebkitgtk-6\.0-4( \([^)]*\))?/libwebkitgtk-6.0-4 (>= 2.52)/' <<< "$needs")
cat > "$root/DEBIAN/control" <<EOF
Package: drift
Version: $version
Architecture: $arch
Maintainer: Beroris <118312675+Beroris@users.noreply.github.com>
Installed-Size: $(du -sk "$root/usr" | cut -f1)
Depends: $needs
Recommends: pkexec, gstreamer1.0-plugins-good, gstreamer1.0-plugins-bad, gstreamer1.0-libav, xdg-desktop-portal
Provides: www-browser
Section: web
Priority: optional
Homepage: https://github.com/Beroris/drift
Description: light web browser with its tabs down the side
 Drift keeps tabs, the address and the window's own buttons in one sidebar, so
 pages get the full height of the window. It has workspaces with their own
 sign-ins, split view, folders, translation and ad blocking, and it shows
 pages with WebKitGTK.
EOF
dpkg-deb --root-owner-group --build "$root" "dist/drift_${version}_$arch.deb" >/dev/null

# The same files, for everything else.
name=Drift-$version-linux-$(uname -m)
fill "$work/$name"
tar -C "$work" --owner=0 --group=0 --sort=name -czf "dist/$name.tar.gz" "$name"

echo "wrote dist/drift_${version}_$arch.deb"
echo "wrote dist/$name.tar.gz"
