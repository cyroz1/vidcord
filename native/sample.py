"""Sample the Windows Tauri process tree, or summarize a completed sample directory."""
import json
from pathlib import Path
import statistics
import sys
import time

import psutil


def record(pid):
    parent = psutil.Process(pid)
    while parent.is_running():
        processes = {}
        try:
            children = parent.children(recursive=True)
        except psutil.NoSuchProcess:
            break
        for child in [parent, *children]:
            try:
                with child.oneshot():
                    memory = child.memory_info()
                    cpu = child.cpu_times()
                    processes[child.pid] = [child.name(), cpu.user + cpu.system, memory.rss]
            except psutil.Error:
                pass
        print(json.dumps([time.time_ns() // 1_000_000, processes]), flush=True)
        time.sleep(0.1)


def summarize(directory):
    phases = json.loads((directory / "phases").read_text())
    samples = [json.loads(row) for row in (directory / "samples").read_text().splitlines()]
    for (phase, start), end in zip(phases.items(), list(phases.values())[1:]):
        rows = [(t, p) for t, p in samples if start <= t < end]
        if len(rows) < 2:
            continue
        rss = [sum(v[2] for v in p.values()) / 2**20 for _, p in rows]
        seconds = (rows[-1][0] - rows[0][0]) / 1000
        cpu = sum(max(0, v[1] - before.get(pid, v)[1])
                  for (_, before), (_, after) in zip(rows, rows[1:])
                  for pid, v in after.items())
        print(phase, "median_peak_MiB", round(statistics.median(rss), 1), round(max(rss), 1),
              "CPU_pct", round(100 * cpu / seconds / psutil.cpu_count(), 3))


if __name__ == "__main__":
    if sys.argv[1].isdigit():
        record(int(sys.argv[1]))
    else:
        summarize(Path(sys.argv[1]))
