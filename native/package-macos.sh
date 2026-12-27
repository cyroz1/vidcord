#!/bin/sh
# Run inside native on macOS after cargo build --release.
set -eu
work="$(mktemp -d)"
trap 'rm -rf "$work"' EXIT
app="$work/image/vidcord.app"
mkdir -p "$app/Contents/MacOS" "$app/Contents/Resources"
cp target/release/vidcord-native "$app/Contents/MacOS/"
cp icons/icon.icns "$app/Contents/Resources/"
python3 - "$app" <<'PY'
import plistlib
import sys
from pathlib import Path

version = next(line.split('"')[1] for line in Path('Cargo.toml').read_text().splitlines()
               if line.startswith('version = '))
info = dict(CFBundleIdentifier='com.cyroz1.vidcord-native', CFBundlePackageType='APPL',
            CFBundleVersion=version, CFBundleShortVersionString=version,
            CFBundleDisplayName='vidcord', CFBundleName='vidcord',
            CFBundleExecutable='vidcord-native', CFBundleIconFile='icon.icns',
            NSHighResolutionCapable=True, CFBundleDocumentTypes=[
                dict(CFBundleTypeName='Video', CFBundleTypeRole='Viewer',
                     LSHandlerRank='Alternate',
                     CFBundleTypeExtensions=['mp4','mov','avi','mkv','flv','webm','wmv']),
                dict(CFBundleTypeName='Folder', CFBundleTypeRole='Viewer',
                     LSHandlerRank='Alternate', LSItemContentTypes=['public.folder'])])
(Path(sys.argv[1]) / 'Contents/Info.plist').write_bytes(plistlib.dumps(info))
PY
plutil -lint "$app/Contents/Info.plist"
codesign --force --sign - "$app"
codesign --verify --strict "$app"
ln -s /Applications "$work/image/Applications"
dmg="target/release/vidcord.dmg"
hdiutil create -ov -volname vidcord -fs HFS+ -format UDZO -srcfolder "$work/image" "$dmg"
hdiutil verify "$dmg"
mount="$work/mounted"
mkdir "$mount"
hdiutil attach -readonly -nobrowse -mountpoint "$mount" "$dmg"
trap 'hdiutil detach "$mount" && rm -rf "$work"' EXIT
test "$(readlink "$mount/Applications")" = /Applications
test -x "$mount/vidcord.app/Contents/MacOS/vidcord-native"
codesign --verify --strict "$mount/vidcord.app"
