"""Check the complete 7.9-compatible update layout before signing."""
import hashlib
import json
from pathlib import Path
import sys

root = Path(sys.argv[1])
version = json.loads(Path("native/tauri.conf.json").read_text())["version"]
previous = json.loads(Path("scripts/release-7.9.json").read_text())
# Existing 7.9 clients have this verifier compiled in. A replacement key
# requires a separate migration before publishing updates for those clients.
legacy_key = "94fc00f182bfe4c3499e6c5d88b053392f1208a94b720d0266c8c7830e01b96e"
if Path("native/update-signing-public-key.hex").read_text().strip() != legacy_key:
    raise SystemExit("The update signing key does not match the released 7.9 updater")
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
