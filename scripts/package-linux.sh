#!/usr/bin/env bash
# One native payload for dpkg, rpmbuild, AppImage and the Arch repack.
set -euo pipefail
exe="$(realpath "$1")"
bundle="$(dirname "$exe")/bundle"
version="$(node -p 'require("./package.json").version')"
arch="$(uname -m)"
case "$arch" in
  x86_64) deb=amd64; image=amd64; sha=ed4ce84f0d9caff66f50bcca6ff6f35aae54ce8135408b3fa33abfc3cb384eb0 ;;
  aarch64) deb=arm64; image=aarch64; sha=f0837e7448a0c1e4e650a93bb3e85802546e60654ef287576f46c71c126a9158 ;;
  *) exit 2 ;;
esac
test "$(dpkg --print-architecture)" = "$deb"
test "$(basename "$(dirname "$(dirname "$exe")")")" = "$arch-unknown-linux-gnu"
work="$(mktemp -d)"
trap 'rm -rf "$work"' EXIT
mkdir -p "$bundle"/{deb,rpm,appimage}
root="$work/AppDir"
install -Dm755 "$exe" "$root/usr/bin/vidcord"
install -Dm644 native/linux/vidcord.desktop "$root/usr/share/applications/vidcord.desktop"
for n in 32 64 128 256; do
  icon="${n}x$n"
  if [[ $n == 256 ]]; then icon=128x128@2x; fi
  install -Dm644 "native/icons/$icon.png" "$root/usr/share/icons/hicolor/${n}x$n/apps/vidcord.png"
done

mkdir "$root/DEBIAN"
cat > "$root/DEBIAN/control" <<EOF
Package: vidcord
Version: $version
Architecture: $deb
Section: video
Priority: optional
Maintainer: cyroz1 <cyroz1@users.noreply.github.com>
Homepage: https://vidcord.app/
Installed-Size: $(du -sk "$root/usr" | cut -f1)
Depends: libc6 (>= 2.35), libgcc-s1, ffmpeg, libasound2 | libasound2t64, libfontconfig1, libfreetype6, libxkbcommon0, libxkbcommon-x11-0, libxcb1, libwayland-client0, xdg-utils
Description: Local video compressor and trim editor
EOF
dpkg-deb --root-owner-group -Zgzip --build "$root" "$bundle/deb/vidcord_${version}_$deb.deb"
rm "$root/DEBIAN/control"
rmdir "$root/DEBIAN"

# Preserve the Cargo binary exactly, including its build ID.
cat > "$work/vidcord.spec" <<EOF
%global __os_install_post %{nil}
%global _build_id_links none
Name: vidcord
Version: $version
Release: 1
Summary: Local video compressor and trim editor
License: MIT
URL: https://vidcord.app/
Requires: ffmpeg, alsa-lib, fontconfig, freetype, libxkbcommon, libxkbcommon-x11, libxcb, libwayland-client.so.0()(64bit), xdg-utils
%description
Compress, trim and export videos locally with FFmpeg.
%install
mkdir -p "%{buildroot}"
cp -a "$root/usr" "%{buildroot}/"
%files
/usr/bin/vidcord
/usr/share/applications/vidcord.desktop
/usr/share/icons/hicolor/*/apps/vidcord.png
EOF
rpmbuild --define "_topdir $work/rpm" -bb "$work/vidcord.spec"
cp "$work/rpm/RPMS/$arch/vidcord-$version-1.$arch.rpm" "$bundle/rpm/vidcord_${version}_$arch.rpm"

# Use the host FFmpeg and desktop stack. Never run a WebKit deployment plugin.
cd "$work"
ln -s usr/bin/vidcord AppDir/AppRun
cp AppDir/usr/share/applications/vidcord.desktop AppDir/
cp AppDir/usr/share/icons/hicolor/256x256/apps/vidcord.png AppDir/
curl -fsSL --retry 3 -o tool "https://github.com/AppImage/appimagetool/releases/download/1.9.1/appimagetool-${arch}.AppImage"
echo "$sha  tool" | sha256sum -c -
chmod +x tool
asset="vidcord_${version}_$image.AppImage"
ARCH="$arch" ./tool --appimage-extract-and-run AppDir \
  --updateinformation "gh-releases-zsync|cyroz1|vidcord|latest|vidcord_*_${image}.AppImage.zsync" "$asset"
mv "$asset" "$asset.zsync" "$bundle/appimage/"
