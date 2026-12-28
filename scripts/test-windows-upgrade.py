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
from upgrade_fixture import fixture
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
    arch = "arm64" if installer.name.endswith("_arm64-setup.exe") else "x64"
    old = fixture(f"vidcord_7.9.0_{arch}-setup.exe")
    classes = r"Software\Classes"
    winreg.SetValue(winreg.HKEY_CURRENT_USER, classes + r"\.mp4", winreg.REG_SZ, "Previous.Player")
    subprocess.run([old, "/S"], check=True, timeout=90)
    winreg.SetValue(winreg.HKEY_CURRENT_USER, classes + r"\.mkv", winreg.REG_SZ, "New.Player")
    exe = folder / "vidcord.exe"
    assert exe.is_file() and digest(exe) != digest(payload)
    prefs = folder / "settings.json"
    prefs.write_text('{"quality_index":3,"completion_action":"none","remove_audio":true}')
    webview = folder.parent / "com.cyroz1.vidcord" / "EBWebView"
    webview.mkdir(parents=True, exist_ok=True)
    (webview / "legacy-cache").write_bytes(b"obsolete")
    prototype = folder.parent / "Programs" / "Vidcord Rust"
    prototype.mkdir(parents=True, exist_ok=True)
    (prototype / "vidcord-native.exe").write_bytes(b"prototype")
    (prototype / "keep.txt").write_bytes(b"personal")
    programs = Path(os.environ["APPDATA"]) / "Microsoft/Windows/Start Menu/Programs"
    shortcut = programs / "Vidcord Rust.lnk"
    shortcut.write_bytes(b"legacy")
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
    assert not (folder / "WebView2Loader.dll").exists()
    assert not (folder / "vidcord-native.exe").exists()
    command = classes + r"\vidcord.Native.Video\shell\open\command"
    assert winreg.QueryValue(winreg.HKEY_CURRENT_USER, command) == f'"{exe}" "%1"'
    for ext, expected in [("mp4", "Previous.Player"), ("mkv", "New.Player")]:
        path = classes + "\\." + ext
        assert winreg.QueryValue(winreg.HKEY_CURRENT_USER, path) == expected
    config = json.loads(Path("native/tauri.conf.json").read_text())
    formats = next(a["ext"] for a in config["bundle"]["fileAssociations"] if a["name"] == "Video")
    for ext in formats:
        path = classes + "\\." + ext
        with winreg.OpenKey(winreg.HKEY_CURRENT_USER, path + r"\OpenWithProgids") as key:
            assert winreg.QueryValueEx(key, "vidcord.Native.Video")[0] == ""
    assert digest(prefs) == before
    assert not webview.exists()
    assert not shortcut.exists()
    link = programs / "vidcord.lnk"
    assert link.is_file()
    target = subprocess.check_output([
        "powershell.exe", "-NoProfile", "-NonInteractive", "-Command",
        "(New-Object -ComObject WScript.Shell).CreateShortcut($env:VIDCORD_TEST_LINK).TargetPath"
    ], env={**os.environ, "VIDCORD_TEST_LINK": str(link)}, text=True)
    assert Path(target.strip()) == exe, target
    assert not (prototype / "vidcord-native.exe").exists()
    assert (prototype / "keep.txt").read_bytes() == b"personal"
    key = r"Software\Microsoft\Windows\CurrentVersion\Uninstall\vidcord"
    with winreg.OpenKey(winreg.HKEY_CURRENT_USER, key) as installed:
        assert winreg.QueryValueEx(installed, "DisplayVersion")[0] == json.loads(Path("package.json").read_text())["version"]
    with winreg.OpenKey(winreg.HKEY_CURRENT_USER, r"Software\Classes\Directory\shell\vidcord\command") as key:
        assert winreg.QueryValueEx(key, "")[0] == f'"{exe}" "%1"'
    print(f"Upgraded 7.9 {arch} in place with one click and preserved settings.")


if __name__ == "__main__":
    run(*(Path(p).resolve() for p in sys.argv[1:]))
