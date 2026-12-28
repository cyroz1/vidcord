"""Run the native editor with a CFR MP4 fixture. Only the resource sampler needs psutil."""
import csv
import hashlib
import json
import os
from pathlib import Path
import shutil
import statistics
import subprocess
import sys
import tempfile
import time


def flow(binary, fixture):
    """Measure a new process from CLI open to first presentation and saved video."""
    with tempfile.TemporaryDirectory(prefix="vidcord-flow-") as root:
        work = Path(root)
        env = dict(os.environ, VIDCORD_BENCH_DIR=root, VIDCORD_BENCH_FLOW="1")
        started = time.time_ns() // 1_000_000
        subprocess.run([binary, fixture], env=env, timeout=180, check=True)
        with (work / "events.csv").open() as events:
            times = {name: int(ts) - started for ts, name, _, _ in csv.reader(events)}
        output, = work.glob("*-vidcord.mp4")

        # Validate after timing. Use a CFR MP4 with audio for reproducible counts.
        def streams(path):
            return json.loads(subprocess.check_output([
                "ffprobe", "-v", "error", "-count_packets", "-show_entries",
                "stream=codec_type,codec_name,nb_read_packets,width,height,r_frame_rate",
                "-of", "json", path
            ]))["streams"]

        source = next(s for s in streams(fixture) if s["codec_type"] == "video")
        saved = streams(output)
        video = next(s for s in saved if s["codec_type"] == "video")
        assert any(s["codec_type"] == "audio" for s in saved)
        expected = int(source["nb_read_packets"])
        if trim := os.getenv("VIDCORD_BENCH_TRIM"):
            from fractions import Fraction
            start, end = map(Fraction, trim.split(","))
            fps = Fraction(source["r_frame_rate"])
            assert 0 <= start < end <= expected / fps
            # Use frame-aligned trim points on the CFR fixture.
            assert (start * fps).denominator == (end * fps).denominator == 1
            expected = int((end - start) * fps)
        assert int(video["nb_read_packets"]) == expected, video
        assert video["height"] == min(480, source["height"]), video
        assert 0 < output.stat().st_size <= 20 * 1024 * 1024
        print("window_ms", times["window"], "first_frame_ms", times["first_frame"],
              "launch_to_saved_ms", times["finished"], "output_bytes", output.stat().st_size)


def run(binary, fixture):
    import psutil

    with tempfile.TemporaryDirectory(prefix="vidcord-perf-") as root:
        work = Path(root)
        cold = "VIDCORD_BENCH_COLD" in os.environ
        preview_only = cold or "VIDCORD_BENCH_PREVIEW_ONLY" in os.environ
        if preview_only and "VIDCORD_BENCH_EXPORT_ONLY" in os.environ:
            raise ValueError("Choose either preview or export benchmarking")
        if not preview_only:
            frames = int(subprocess.check_output([
                "ffprobe", "-v", "error", "-select_streams", "V:0",
                "-show_entries", "stream=nb_frames", "-of", "csv=p=0", fixture
            ]))
        for index in range(1 if preview_only else 4):
            shutil.copyfile(fixture, work / f"clip-{index}.mp4")
        env = dict(os.environ, VIDCORD_BENCH_DIR=root)
        started = time.time_ns() // 1_000_000
        proc = subprocess.Popen([binary], env=env)
        samples = []
        graphs = {}
        decoder_threads = {}
        parent = psutil.Process(proc.pid)
        try:
            while proc.poll() is None:
                if time.time() - started / 1000 > 90:
                    raise TimeoutError("native harness stalled")
                processes = {}
                try:
                    for child in [parent, *parent.children(recursive=True)]:
                        try:
                            with child.oneshot():
                                if child.pid not in graphs and child.name().lower() in ("ffmpeg.exe", "ffmpeg"):
                                    args = child.cmdline()
                                    if "-b:v" in args:
                                        inputs = args[:args.index("-i")] if "-i" in args else []
                                        if "-threads:v" in inputs:
                                            decoder_threads[child.pid] = inputs[inputs.index("-threads:v") + 1]
                                        graphs[child.pid] = [args[args.index(k)+1] if k in args else "-" for k in ("-hwaccel", "-hwaccel_output_format", "-vf", "-c:v")]
                                cpu = child.cpu_times()
                                processes[child.pid] = (cpu.user + cpu.system, child.memory_info().rss)
                        except psutil.Error:
                            pass
                except psutil.Error:
                    pass
                if processes:
                    samples.append((time.time_ns() // 1_000_000, processes))
                time.sleep(0.025)
        finally:
            if proc.poll() is None:
                proc.kill()
                proc.wait()
        with (work / "events.csv").open() as events:
            rows = list(csv.reader(events))
        if proc.returncode or not rows or rows[-1][1] != "finished":
            raise RuntimeError(rows[-4:])
        for output in work.glob("*-vidcord.mp4"):
            # Hash after timing. Read in chunks so large exports do not
            # need a second full-file allocation in the benchmark driver.
            digest = hashlib.sha256()
            with output.open("rb") as src:
                for chunk in iter(lambda: src.read(1024 * 1024), b""):
                    digest.update(chunk)
            print("sha256", digest.hexdigest())
            streams = json.loads(subprocess.check_output([
                "ffprobe", "-v", "error", "-show_streams", "-of", "json", output
            ]))["streams"]
            assert any(s["codec_type"] == "audio" for s in streams)
            video = next(s for s in streams if s["codec_type"] == "video")
            expected = 480
            if env.get("VIDCORD_BENCH_ORIGINAL"):
                expected = int(subprocess.check_output(["ffprobe", "-v", "error", "-select_streams", "v:0", "-show_entries", "stream=height", "-of", "csv=p=0", fixture]))
            assert video["height"] == expected and int(video["nb_frames"]) == frames, video
            print(output.name, output.stat().st_size, video["tags"].get("encoder"))
        assert len(list(work.glob("*-vidcord.mp4"))) == (0 if preview_only else 3)
        # Report the largest simultaneous working set, not the sum of
        # independent per-process peaks, which can occur at different times.
        print("peak_MiB", max(sum(rss for _, rss in group.values())
                              for _, group in samples) / 2**20)
        print("parent_peak_MiB", max(group.get(parent.pid, (0, 0))[1]
                                     for _, group in samples) / 2**20)
        if not preview_only:
            # Both events share the clock started at load. Subtract the
            # import time so an improvement in probing cannot masquerade
            # as faster encoding.
            starts = {r[3]: float(r[2]) for r in rows if r[1] == "export"}
            durations = [round(float(r[2]) - starts[r[3]], 3)
                         for r in rows if r[1] == "finished"]
            assert len(starts) == len(durations) == 3 and min(durations) > 0
            print("export_ms", durations)
            # Last observed cumulative child CPU before exit. The 25 ms sample
            # period can miss the final interval of each process.
            print("encoder_cpu_seconds", [
                max((group[pid][0] for _, group in samples if pid in group), default=0)
                for pid in graphs
            ])
            print("decoder_threads", list(decoder_threads.values()))
        print("export graphs", list(graphs.values()))
        print("finished_ms", [float(r[2]) for r in rows if r[1] == "finished"])
        if env.get("VIDCORD_BENCH_EXPORT_ONLY"):
            return
        print("startup_ms", int(rows[0][0]) - started)
        print("D3D11 preview/play", [r[3] for r in rows if r[1] in ("preview", "hardware_play")])
        if cold:
            for phase in ("preview", "feedback", "nearby", "exact"):
                values = [float(row[2]) for row in rows if row[1] == phase]
                assert len(values) == (1 if phase == "preview" else 20)
                print(phase, "first_ms", values[0], "median_ms", statistics.median(values),
                      "p95_ms", sorted(values)[int(0.95 * (len(values) - 1))], "samples", values)
            return
        print("frames", next(r[3] for r in rows if r[1] == "pause"))
        for phase in ("preview", "first_frame", "repeat_seek", "fresh_seek", "forward_seek", "drag_feedback", "export", "finished"):
            if preview_only and phase in ("export", "finished"):
                continue
            values = [float(row[2]) for row in rows if row[1] == phase]
            print(phase, "median_ms", statistics.median(values), "samples", values)
        def stamp(name):
            return int(next(r[0] for r in rows if r[1] == name))
        for a, b, settle in [("ready", "import", 2200), ("preview", "play", 200),
                             ("play", "pause", 0), ("pause", "load", 0),
                             ("pause", "load", 200),
                             ("load", "finished", 0)]:
            if preview_only and a == "load":
                continue
            if preview_only and b == "load":
                b = "finished"
            window = [(t, p) for t, p in samples if stamp(a) + settle <= t < stamp(b)]
            memory = [sum(rss for _, rss in p.values()) / 2**20 for _, p in window]
            cpu = sum(max(0, v[0] - before.get(pid, v)[0])
                      for (_, before), (_, after) in zip(window, window[1:])
                      for pid, v in after.items())
            elapsed = (window[-1][0] - window[0][0]) / 1000
            # Keep the instantaneous pause peak and distinguish it from
            # sustained memory after the audio decoder has exited.
            label = "settled" if a == "pause" and settle else a
            print(label, "median_peak_MiB", round(statistics.median(memory), 1), round(max(memory), 1),
                  "CPU_pct", round(100 * cpu / elapsed / psutil.cpu_count(), 3))


if __name__ == "__main__":
    if sys.argv[1] == "--flow":
        flow(Path(sys.argv[2]).resolve(), Path(sys.argv[3]).resolve())
    else:
        run(Path(sys.argv[1]).resolve(), Path(sys.argv[2]).resolve())
