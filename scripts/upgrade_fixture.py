"""Fetch only digest-pinned, public v7.9 installer fixtures for upgrade tests."""
import hashlib
import json
import os
from pathlib import Path
import subprocess
import sys


def fixture(name):
    pins = json.loads(Path(__file__).with_name("release-7.9.json").read_text())
    expected = pins[name]
    folder = Path(os.environ["RUNNER_TEMP"]) / "vidcord-7.9"
    folder.mkdir(exist_ok=True)
    path = folder / name
    subprocess.run(["curl", "--fail", "--silent", "--show-error", "--location",
                    "--retry", "3", "--max-time", "180", "--output", str(path),
                    "https://github.com/cyroz1/vidcord/releases/download/v7.9/" + name],
                   check=True)
    if hashlib.sha256(path.read_bytes()).hexdigest() != expected:
        raise RuntimeError(f"Unexpected 7.9 installer digest for {name}")
    return path


if __name__ == "__main__":
    print(fixture(sys.argv[1]))
