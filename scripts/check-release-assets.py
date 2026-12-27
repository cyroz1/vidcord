"""Check the complete 7.9-compatible update layout before signing."""
import hashlib
import json
from pathlib import Path
import sys

root = Path(sys.argv[1])
version = json.loads(Path("native/tauri.conf.json").read_text())["version"]
previous = json.loads(Path("scripts/release-7.9.json").read_text())
expected = {name.replace("7.9.0", version) for name in previous}
images = {name for name in expected if name.endswith(".AppImage")}
expected.update(name + ".zsync" for name in images)
actual = {path.name for path in root.iterdir() if path.is_file() and path.stat().st_size}
if expected != actual:
    raise SystemExit(f"Missing or empty: {expected - actual}, unexpected: {actual - expected}")

for name in images:
    image = root / name
    header = (root / (name + ".zsync")).read_bytes().split(b"\n\n", 1)[0]
    fields = dict(line.split(": ", 1) for line in header.decode().splitlines())
    # SHA-1 is a zsync format field. The updater separately requires SHA-256
    # and a detached Ed25519 signature on the AppImage.
    if (fields["Filename"] != name or fields["URL"] != name
            or int(fields["Length"]) != image.stat().st_size
            or fields["SHA-1"] != hashlib.sha1(image.read_bytes()).hexdigest()):
        raise SystemExit(f"Stale zsync metadata for {name}")
print(f"Verified all {len(expected)} release filenames and both AppImage indexes")
