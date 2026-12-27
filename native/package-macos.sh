#!/bin/sh
# Run inside native on macOS after cargo build --release.
set -eu
app="$(mktemp -d)/vidcord.app"
mkdir -p "$app/Contents/MacOS" "$app/Contents/Resources"
cp target/release/vidcord-native "$app/Contents/MacOS/"
cp ../src-tauri/icons/icon.icns "$app/Contents/Resources/"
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
ditto -c -k --keepParent "$app" target/release/vidcord.app.zip
