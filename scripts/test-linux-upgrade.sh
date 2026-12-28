#!/usr/bin/env bash
# Run on disposable CI hosts. Package databases and files stay in isolated roots.
set -euo pipefail
arch="$1"
case "$arch" in
  x86_64) deb_arch=amd64; image_arch=amd64 ;;
  aarch64) deb_arch=arm64; image_arch=aarch64 ;;
  *) exit 2 ;;
esac
work="$(mktemp -d)"
version="$(node -p 'require("./native/tauri.conf.json").version')"
payload="$PWD/native/target/$arch-unknown-linux-gnu/release/vidcord-native"
old_deb="$(python3 scripts/upgrade_fixture.py "vidcord_7.9.0_$deb_arch.deb")"
old_rpm="$(python3 scripts/upgrade_fixture.py "vidcord_7.9.0_$arch.rpm")"
old_image="$(python3 scripts/upgrade_fixture.py "vidcord_7.9.0_$image_arch.AppImage")"

# The isolated databases contain no OS dependencies. Test real package
# replacement and ownership without changing the runner's installed packages.
mkdir -p "$work/deb/var/lib/dpkg/"{updates,info,triggers} "$work/rpm"
touch "$work/deb/var/lib/dpkg/status"
deb=(sudo dpkg --root="$work/deb" --force-depends)
"${deb[@]}" --install "$old_deb"
test -x "$work/deb/usr/bin/vidcord"
# Check the candidate seen by APT with 7.9 installed. Only the disposable
# local fixture is trusted here. Leave the runner's sources and lists alone.
mkdir -p "$work/apt/lists/partial" "$work/apt/empty"
cp "artifacts/vidcord_${version}_$deb_arch.deb" "$work/apt/"
(cd "$work/apt" && apt-ftparchive packages . > Packages)
echo "deb [trusted=yes] file:$work/apt ./" > "$work/apt/local.list"
apt_opts=(-o "Dir::Etc::sourcelist=$work/apt/local.list"
          -o "Dir::Etc::sourceparts=$work/apt/empty"
          -o "Dir::State::lists=$work/apt/lists"
          -o "Dir::State::status=$work/deb/var/lib/dpkg/status"
          -o Dir::Cache::pkgcache= -o Dir::Cache::srcpkgcache=)
apt-get "${apt_opts[@]}" update
LC_ALL=C apt-cache "${apt_opts[@]}" policy vidcord > "$work/policy"
grep -Fx "  Installed: 7.9.0" "$work/policy"
grep -Fx "  Candidate: $version" "$work/policy"
"${deb[@]}" --install "artifacts/vidcord_${version}_$deb_arch.deb"
test "$(dpkg-query --admindir="$work/deb/var/lib/dpkg" -W -f='${Version}' vidcord)" = "$version"
cmp "$work/deb/usr/bin/vidcord" "$payload"

rpm_db=(sudo rpm --root "$work/rpm" --dbpath /var/lib/rpm)
"${rpm_db[@]}" --initdb
mkdir "$work/repo"
cp "artifacts/vidcord_${version}_$arch.rpm" "$work/repo/"
createrepo_c "$work/repo"
for pkg in "$old_rpm" "artifacts/vidcord_${version}_$arch.rpm"; do
  "${rpm_db[@]}" -U --nodeps --noscripts --notriggers "$pkg"
  test -x "$work/rpm/usr/bin/vidcord"
  if [[ "$pkg" == "$old_rpm" ]]; then
    # Debian's rpm defaults to a per-user database. Point DNF at the same
    # isolated RPM database as the transaction above.
    sudo /usr/bin/python3 - "$work" "$version" <<'PY'
import dnf, rpm, sys
root, version = sys.argv[1:]
rpm.addMacro("_dbpath", "/var/lib/rpm")
with dnf.Base() as base:
    base.conf.installroot = root + "/rpm"
    # The isolated database only contains vidcord, so there is no distro
    # release RPM for libdnf to infer this mandatory string from.
    base.conf.substitutions["releasever"] = "1"
    base.conf.cachedir = root + "/cache"
    base.repos.add_new_repo("vidcord", base.conf, baseurl=["file://" + root + "/repo"])
    base.fill_sack()
    query = base.sack.query().filter(name="vidcord")
    installed = [p.version for p in query.installed()]
    candidates = [p.version for p in query.upgrades()]
    print("DNF installed:", installed, "upgrade candidates:", candidates)
    assert installed == ["7.9.0"] and candidates == [version]
PY
  fi
done
test "$("${rpm_db[@]}" -q --qf '%{VERSION}' vidcord)" = "$version"
cmp "$work/rpm/usr/bin/vidcord" "$payload"

# The AppImage updater hands the verified file to the user for replacement.
cp "$old_image" "$work/vidcord.AppImage"
chmod +x "$work/vidcord.AppImage"
(cd "$work" && ./vidcord.AppImage --appimage-version)
install -m755 "artifacts/vidcord_${version}_$image_arch.AppImage" "$work/new"
mv "$work/new" "$work/vidcord.AppImage"
(cd "$work" && ./vidcord.AppImage --appimage-extract >/dev/null)
test -x "$work/squashfs-root/AppRun"
test -x "$work/squashfs-root/usr/bin/vidcord"
echo "Verified 7.9 -> $version DEB, RPM and AppImage replacement for $arch"

cmp "$work/squashfs-root/usr/bin/vidcord" "$payload"
cmp "$work/squashfs-root/AppRun" "$payload"
dpkg-deb -f "artifacts/vidcord_${version}_$deb_arch.deb" Depends > "$work/dependencies"
rpm -qpR "artifacts/vidcord_${version}_$arch.rpm" >> "$work/dependencies"
ldd "$payload" >> "$work/dependencies"
if grep -Ei 'webkit|gstreamer|libgtk|not found' "$work/dependencies"; then
  echo "Unexpected runtime dependencies" >&2
  exit 1
fi
for root in "$work/deb" "$work/rpm" "$work/squashfs-root"; do
  cmp native/linux/vidcord.desktop "$root/usr/share/applications/vidcord.desktop"
  desktop="$(mktemp -d)"
  cp "$root/usr/share/applications/vidcord.desktop" "$desktop/"
  update-desktop-database "$desktop"
  for mime in inode/directory video/mp4 video/x-matroska video/webm; do
    grep -F "$mime=vidcord.desktop;" "$desktop/mimeinfo.cache"
  done
  test -z "$(find "$root/usr" -type f ! -path "$root/usr/bin/vidcord" ! -name vidcord.desktop ! -name vidcord.png -print -quit)"
done
