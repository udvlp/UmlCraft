#!/usr/bin/env bash
# Checks the PKGBUILD the way the AUR uses it: builds the package with makepkg, installs it and
# looks at what it installed. Runs as root in a throwaway Arch container, from the repository
# root:
#   docker run --rm -v "$PWD:/src:ro" -w /src archlinux:base-devel bash packaging/arch/build.sh
# The PKGBUILD names a release's source archive on GitHub. By default this checkout stands in
# for that archive, under the workspace's version, so that the build shows what the next release
# would do; `build.sh release` builds the PKGBUILD as it is, from the release it names.
set -euo pipefail

mode=${1:-checkout}
src=$PWD
arch=$src/packaging/arch

pacman -Syu --noconfirm --needed base-devel
useradd -m build
echo 'build ALL=(ALL) NOPASSWD: ALL' > /etc/sudoers.d/build
work=/home/build/umlcraft
install -d -o build "$work"
install -m644 -o build "$arch/PKGBUILD" "$arch/.SRCINFO" "$work/"
cd "$work"

# The AUR reads the package's data from .SRCINFO, which has to follow the PKGBUILD.
sudo -u build makepkg --printsrcinfo | diff -u .SRCINFO -

if [[ $mode == release ]]; then
    sudo -u build makepkg --syncdeps --noconfirm
else
    # The release the PKGBUILD names is there and has the checksum.
    sudo -u build makepkg --verifysource
    version=$(sed -n '/^\[workspace\.package\]/,/^\[/s/^version = "\(.*\)"/\1/p' "$src/Cargo.toml")
    sed -i "s/^pkgver=.*/pkgver=$version/" PKGBUILD
    tar -C "$src" --exclude=./.git --exclude=./target --exclude=./dist \
        --transform "flags=r;s,^\.,UmlCraft-$version," -czf "umlcraft-$version.tar.gz" .
    chown build "umlcraft-$version.tar.gz"
    sudo -u build makepkg --syncdeps --noconfirm --skipchecksums
fi

pacman -U --noconfirm umlcraft-*.pkg.tar.zst
umlcraft-cli --version
test -x /usr/bin/umlcraft
test -f /usr/share/applications/com.umlcraft.app.desktop
test -f /usr/share/icons/hicolor/256x256/apps/com.umlcraft.app.png
test -f /usr/share/licenses/umlcraft/LICENSE-MIT
# Every library the programs link comes with the package's dependencies, and so do those GPUI
# loads at run time.
if ldd /usr/bin/umlcraft /usr/bin/umlcraft-cli | grep 'not found'; then
    exit 1
fi
for library in libvulkan.so.1 libwayland-client.so.0 libfontconfig.so.1 libxkbcommon-x11.so.0; do
    test -e "/usr/lib/$library"
done
