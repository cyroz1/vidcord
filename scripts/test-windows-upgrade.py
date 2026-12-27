"""Exercise an in-place install on a fresh, disposable GitHub Windows runner."""
import ctypes
from ctypes import wintypes
import hashlib
import json
import os
from pathlib import Path
import subprocess
import sys
import time
import urllib.request
import winreg


def digest(path):
    return hashlib.sha256(path.read_bytes()).hexdigest()


def install_button(pid):
    user = ctypes.windll.user32
    user.GetDlgItem.restype = wintypes.HWND
    user.GetDlgItem.argtypes = [wintypes.HWND, ctypes.c_int]
    buttons = []

    @ctypes.WINFUNCTYPE(wintypes.BOOL, wintypes.HWND, wintypes.LPARAM)
    def inspect(hwnd, _):
        owner = wintypes.DWORD()
        user.GetWindowThreadProcessId(wintypes.HWND(hwnd), ctypes.byref(owner))
        if owner.value == pid:
            button = user.GetDlgItem(hwnd, 1)
            label = ctypes.create_unicode_buffer(64)
            user.GetWindowTextW(wintypes.HWND(button), label, len(label))
            if label.value == "&Install":
                buttons.append(button)
        return True

    user.EnumWindows(inspect, 0)
    return buttons[0] if buttons else None


def run(installer, payload):
    if os.getenv("GITHUB_ACTIONS") != "true" or os.getenv("VIDCORD_RUNNER") != "github-hosted":
        raise RuntimeError("Requires an ephemeral GitHub-hosted runner")
    folder = Path(os.environ["LOCALAPPDATA"]) / "vidcord"
    if folder.exists():
        raise RuntimeError("Expected a clean Windows profile")
    old = Path(os.environ["RUNNER_TEMP"]) / "vidcord_7.9.0_x64-setup.exe"
    urllib.request.urlretrieve("https://github.com/cyroz1/vidcord/releases/download/v7.9/" + old.name, old)
    if digest(old) != "ed8ac4270b53d752017b79a944f1858c0a89f2744f94708e6a0e15885afa8364":
        raise RuntimeError("Unexpected 7.9 installer digest")
    subprocess.run([old, "/S"], check=True, timeout=90)
    exe = folder / "vidcord.exe"
    assert exe.is_file() and digest(exe) != digest(payload)
    prefs = folder / "settings.json"
    prefs.write_text('{"quality_index":3,"completion_action":"none","remove_audio":true}')
    webview = folder.parent / "com.cyroz1.vidcord" / "EBWebView"
    webview.mkdir(parents=True, exist_ok=True)
    (webview / "legacy-cache").write_bytes(b"obsolete")
    before = digest(prefs)
    process = subprocess.Popen([installer])
    for _ in range(200):
        button = install_button(process.pid)
        if button:
            # BM_CLICK on the installer's own button only.
            assert ctypes.windll.user32.PostMessageW(wintypes.HWND(button), 0xF5, 0, 0)
            break
        time.sleep(0.15)
    else:
        raise RuntimeError("No Install button")
    assert process.wait(timeout=90) == 0
    assert digest(exe) == digest(payload)
    assert digest(prefs) == before
    assert not webview.exists()
    key = r"Software\Microsoft\Windows\CurrentVersion\Uninstall\vidcord"
    with winreg.OpenKey(winreg.HKEY_CURRENT_USER, key) as installed:
        assert winreg.QueryValueEx(installed, "DisplayVersion")[0] == json.loads(Path("package.json").read_text())["version"]
    print("Upgraded 7.9 in place with one click and preserved settings.")


if __name__ == "__main__":
    run(*(Path(p).resolve() for p in sys.argv[1:]))
