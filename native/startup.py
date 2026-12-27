"""Measure process start to the first native UI callback and settled RSS on Windows.
Pass the native --features e2e binary. Close each test instance before import.
"""
import ctypes
from ctypes import wintypes
import os
from pathlib import Path
import subprocess
import sys
import tempfile
import time
import statistics

import psutil

user = ctypes.windll.user32


def close(pid):
    @ctypes.WINFUNCTYPE(wintypes.BOOL, wintypes.HWND, wintypes.LPARAM)
    def check(hwnd, _):
        owner = wintypes.DWORD()
        user.GetWindowThreadProcessId(hwnd, ctypes.byref(owner))
        if owner.value == pid and user.IsWindowVisible(hwnd) and user.GetWindowTextLengthW(hwnd):
            user.PostMessageW(hwnd, 16, 0, 0)
        return True

    user.EnumWindows(check, 0)


def trial(exe):
    with tempfile.TemporaryDirectory(prefix="vidcord-launch-") as tmp:
        env = dict(os.environ, VIDCORD_BENCH_DIR=tmp)
        events = Path(tmp) / "events.csv"
        start = time.time_ns() // 1_000_000
        proc = subprocess.Popen([exe], env=env)
        try:
            time.sleep(2.2)
            ready = int(events.read_text().split(",")[0]) - start
            parent = psutil.Process(proc.pid)
            samples = []
            for _ in range(14):
                total = 0
                for child in [parent, *parent.children(recursive=True)]:
                    try:
                        total += child.memory_info().rss
                    except psutil.Error:
                        pass
                samples.append(total / 2**20)
                time.sleep(.1)
            print("ready_ms", ready, "idle_MiB", round(statistics.median(samples), 1), flush=True)
        finally:
            close(proc.pid)
            try:
                proc.wait(timeout=3)
            except subprocess.TimeoutExpired:
                proc.kill()
                proc.wait()


if __name__ == "__main__":
    for _ in range(5):
        trial(sys.argv[1])
