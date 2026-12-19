## Downloads

| System | File |
| --- | --- |
| Windows 10/11 (x64) | `UmlCraft-*-windows-x64-setup.exe`: installs for you alone without administrator rights, or for all users, and opens `.ucraft` files with UmlCraft |
| Windows 11 on Arm (Snapdragon and other Arm PCs) | `UmlCraft-*-windows-arm64-setup.exe`: the same, built for Arm processors |
| Windows 10/11 (x64) or Windows 11 on Arm, without installing | `UmlCraft-*-windows-x64-portable.zip` or `UmlCraft-*-windows-arm64-portable.zip`: unpack into a folder of its own and start `umlcraft.exe` |
| macOS 11 or later (Apple Silicon and Intel) | `UmlCraft-*-macos-universal.dmg`: drag UmlCraft into Applications |
| Debian, Ubuntu (x64 or arm64) | `UmlCraft-*-linux-x64.deb` or `UmlCraft-*-linux-arm64.deb`: `sudo apt install ./UmlCraft-*-linux-x64.deb` |
| Fedora, openSUSE (x64 or arm64) | `UmlCraft-*-linux-x64.rpm` or `UmlCraft-*-linux-arm64.rpm`: `sudo dnf install ./UmlCraft-*-linux-x64.rpm` or `sudo zypper install ./UmlCraft-*-linux-x64.rpm` |
| Arch Linux (x64) | `UmlCraft-*-linux-x64.pkg.tar.zst`: `sudo pacman -U ./UmlCraft-*-linux-x64.pkg.tar.zst` |
| Linux (x64 or arm64), any distribution | `UmlCraft-*-x86_64.AppImage` or `UmlCraft-*-aarch64.AppImage`: make it executable and start it (`UmlCraft-*-linux-x64.AppImage` is the x64 one under its former name, for updating older versions) |
| Linux (x64), Flatpak | `UmlCraft-*-linux-x64.flatpak`: `flatpak install --user ./UmlCraft-*-linux-x64.flatpak` |
| Linux (x64), Snap | `UmlCraft-*-linux-x64.snap`: `sudo snap install --dangerous ./UmlCraft-*-linux-x64.snap` |
| Linux (x64 or arm64, glibc 2.35 or later) | `UmlCraft-*-linux-x64.tar.gz` or `UmlCraft-*-linux-arm64.tar.gz`: unpack and start `umlcraft` |
| NixOS (x64), built from source | no file: `nix run github:udvlp/UmlCraft/v@VERSION@` or `nix profile install github:udvlp/UmlCraft/v@VERSION@`, or the flake as an input of your NixOS configuration, with its `overlays.default` and `pkgs.umlcraft` |

`SHA256SUMS.txt` lists the checksums of all files.

Notes for each system:

- **Windows:** Setup and the programs, also those in the zip, are signed. SmartScreen may still
  warn about a new release for a while; choose *More info* › *Run anyway*. On an Arm PC the
  arm64 packages run natively; the x64 ones run there too, emulated and slower. Either
  installer replaces the other.
- **macOS:** the app and the disk image are signed and notarized by Apple; the app opens without
  a warning.
- **Linux:** the `.deb`, `.rpm` and Arch packages bring the libraries UmlCraft needs, Flatpak
  and Snap bring their own. The AppImage brings xkbcommon and needs Vulkan, Wayland or X11 and Fontconfig,
  which every graphical desktop has. The `.tar.gz` needs xkbcommon too, e.g. on Debian/Ubuntu
  `sudo apt install libvulkan1 libxkbcommon-x11-0 libwayland-client0 libfontconfig1`.
  The Snap is not in the Snap Store yet, hence `--dangerous`; Flatpak and Snap do not update
  themselves.
- **NixOS:** Nix builds UmlCraft from this release's source; a newer release comes with its own
  tag, the update button opens its page. It needs a Vulkan driver
  (`hardware.graphics.enable = true`).

Exporting to Astah projects needs an installed Astah Professional, UML or SysML. On Windows it is
found under Program Files; elsewhere set `ASTAH_HOME` to its install folder. The Flatpak and the
Snap cannot start Astah from their sandbox; for the export use one of the other Linux packages.
