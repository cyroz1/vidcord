# Windows comparison with Tauri 8.0

**The persistent decoder reduced native playback CPU by 48% and cut median
latency for varied seeks from 75.8 to 53.0 ms.** The native median was 1.38 ms for cached targets
and 3.00 ms for short forward steps. Tauri still handled distant jumps
faster. Changing the frontend did not speed up the measured export.

## Repeated Windows measurements with the smaller AMF queue

This follow-up compares the previous local performance pass against the
current build. Both use the same release e2e instrumentation. Benchmark
playback decodes the audio and uses the device clock but sends silence to
the device. Normal desktop playback and exported audio are unaffected.

Each build had three full runs and three immediate-drag runs per input.
The 24-second H.264/AAC fixtures used 1920 × 1080 and 3840 × 2160 frames
at 30 fps. FFmpeg 9.1 used AMF hardware decoding, vpp_amf scaling and
H.264 AMF encoding on a Radeon RX 7900 GRE with a Ryzen 7 7800X3D.
All 36 exports contained audio and 720 frames at 854 × 480. The SHA-256
hash of the complete MP4 matched across builds for each input.

Each cell shows the previous and current median. Preview combines all six
imports per input. CPU is normalized across 16 logical processors. Peak
working set includes child processes and uses 25 ms sampling. Export
timing starts after import and includes the save. Small differences can
be within normal run-to-run variation.

| Measurement | 1080p before → after | 4K before → after |
| --- | ---: | ---: |
| Metadata ready (ms) | 40.37 → 41.78 | 57.67 → 50.7 |
| Import to preview (ms) | 103.2 → 103.74 | 137.51 → 132.69 |
| Play to first texture (ms) | 3.89 → 4.04 | 17.47 → 19.0 |
| Playback CPU (%) | 0.539 → 0.637 | 0.56 → 0.551 |
| Scrubbing CPU (%) | 0.261 → 0.241 | 0.458 → 0.405 |
| Post-import indexing CPU (%) | 2.144 → 2.592 | 1.899 → 1.152 |
| First load and export CPU (%) | 3.445 → 3.557 | 2.883 → 2.542 |
| Peak during pause and scrubbing (MiB) | 125.4 → 109.0 | 144.9 → 145.5 |
| Peak total working set (MiB) | 178.01 → 171.93 | 182.34 → 173.07 |
| Alternating seeks (ms) | 1.88 → 1.7 | 1.94 → 1.36 |
| Varied seeks (ms) | 1.15 → 1.13 | 1.82 → 1.71 |
| Varied seeks p95 (ms) | 1.48 → 1.46 | 82.28 → 98.8 |
| Forward seeks (ms) | 1.12 → 1.11 | 1.2 → 1.0 |
| Drag feedback after playback (ms) | 1.17 → 1.27 | 1.38 → 0.93 |
| Immediate drag to exact frame (ms) | 39.59 → 38.92 | 81.42 → 80.38 |
| Export request to saved MP4 (ms) | 1608.02 → 1613.45 | 2780.92 → 2700.29 |

The AMF H.264 device path queues four surfaces for encoding. It retains
the previous bitrate, scale algorithm, encoder preset and audio settings.
A trial delaying every index resume by 100 ms slowed 4K jumps. The final
build allows the initial 100 ms settle period and resumes after 12 ms on
subsequent seeks. Only the first jump in each immediate-drag run starts
with an empty history. Results are specific to this machine and driver.

To reproduce the full series, run the native harness below three times per
input with each binary. Repeat with `VIDCORD_BENCH_COLD=1` to measure the
first 20 jumps without playback. Compare the `sha256` lines from both
binaries for the same input. Hashing happens after timing.

## Native 8.0 performance pass against cfb4d56

The following Windows x64 medians compare a clean build of cfb4d56 with
the first optimized working tree on a Ryzen 7 7800X3D and Radeon RX 7900 GRE.
Both ran the release e2e harness with FFmpeg 9.1, D3D11 preview and
AMF decode, scaling and H.264 encode. The 24-second 1080p30 input had
720 frames and AAC audio. Each of four full runs per build played
eight seconds, sought to 80 positions and saved three 854 × 480 MP4s.
FFprobe found 720 frames and audio in all 24 files. Each file was
19,080,915 bytes. The player delivered 240 textures in every run.

| Measurement | Clean | Optimized |
| --- | ---: | ---: |
| Warm launch to first UI callback, 10 alternating launches per build | 32.5 ms | 31.0 ms |
| Import to export-ready metadata | 46.52 ms | 41.20 ms |
| Import to preview texture | 105.82 ms | 101.01 ms |
| Play to first texture | 9.14 ms | 5.63 ms |
| Playback CPU | 0.691% | 0.600% |
| Scrubbing CPU | 0.332% | 0.251% |
| Alternating seeks after playback | 1.78 ms | 1.70 ms |
| Varied seeks after playback | 1.28 ms | 1.08 ms |
| Forward steps | 1.22 ms | 1.07 ms |
| Drag feedback after playback | 1.18 ms | 1.04 ms |
| Peak app working set | 112.35 MiB | 109.67 MiB |
| Peak working set with children | 179.42 MiB | 177.71 MiB |
| Export request to saved file | 1.637 s | 1.613 s |
| Import to saved file | 1.684 s | 1.655 s |

In three additional runs per build, each with 20 jumps immediately
after import, median drag feedback fell from 5.49 to 4.96 ms. Median
exact-frame delivery went from 39.49 to 38.82 ms, with p95 moving from
80.06 to 70.29 ms. Median initial preview in those runs went from
94.08 to 98.12 ms. Only the first jump starts with empty scrub history.

The comparison pools observations within a workload. CPU is the share of
16 logical processors. Working set is sampled about every 25 ms and
reported as the median of per-run peaks. It can double-count shared
pages and miss short peaks. First UI callback and texture delivery
precede display scanout. The first frame can be the initial texture.
The e2e build skips production instance forwarding and update checks.

Results varied across launches. CPU during the short post-import indexing
window rose from 2.38% to 2.98%, and CPU during the first load through
export rose from 3.33% to 3.97%. Peak working set in the interval from
pause through scrubbing rose from 112.35 to 136.40 MiB. The overall peaks
were lower. Export times overlapped across builds, so the small difference
does not establish a repeatable encoding speedup.

## Windows hardware seek regression check

For short clips (up to 30 seconds), the Media Foundation worker uses a bounded
FFprobe packet scan to estimate when continuing a previous decoder position
costs less than seeking from the last keyframe. The packet times only guide
reuse. The requested image still comes from decoded presentation timestamps
or a pair of timestamps observed during continuous decoding. A miss in a
previously untouched region still requires decoding from a random access point.

Only one decoder runs at a time. Up to five additional positions can be held
during scrubbing, with fewer for larger frames. Playback, input replacement
or an idle worker releases the extra positions. A single D3D11 staging
texture is reused across positions. On drivers that require the older CPU
mapping fallback, the worker skips creating additional positions.

Set VIDCORD_GPU_FIXTURE to the local clip and run the following on Windows
to compare the initial frame and the 20 cold seek targets against a
continuous forward decode, pixel for pixel.

```powershell
cargo test --manifest-path native/Cargo.toml --release --locked --features e2e cold_seeks_match_continuous_decode -- --ignored
```

## Earlier random scrubbing measurements after import

Measured on Windows x64 with a Ryzen 7 7800X3D and Radeon RX 7900 GRE.
The local OBS replay was 26.03 seconds of 2560 × 1440 AV1 at 60 fps with
1,562 frames, three AAC streams and keyframes every 250 frames. Each of three
fresh processes made 20 deterministic jumps without playing first, waiting
for the exact image between jumps. Each number is the median across runs
of that run's median, except the first jump and p95 rows. The baseline was
f7de754 with the same drag harness. Its first feedback was already within
750 ms of the target. Timings end at UI receipt, before display scanout.

| Time in ms | Before | After | After 3.2 s idle |
| --- | ---: | ---: | ---: |
| Import to preview | 126.8 | 120.5 | 122.4 |
| First jump, first image | 135.0 | 7.5 | 6.4 |
| First jump, within 750 ms | 135.0 | 132.9 | 6.5 |
| First jump, exact | 211.5 | 214.3 | 278.0 |
| First image across jumps | 156.9 | 5.9 | 6.8 |
| Within 750 ms across jumps | 156.9 | 6.8 | 6.9 |
| Within 750 ms, p95 | 343.0 | 259.5 | 7.9 |
| Exact across jumps | 233.7 | 231.0 | 237.8 |
| Exact, p95 | 416.0 | 413.5 | 396.9 |

Only the first jump begins with an empty scrub cache. Subsequent targets
are distinct but can reuse thumbnails from previous jumps. The first
image can be up to 4.25 seconds early. The speedup is in feedback while
dragging. Exact frame latency remains dominated by decoding from a keyframe
and the first exact jump after idle was slower here. The optional idle
run allows a bounded thumbnail scan on the same hardware decoder.

From the native directory with psutil installed, run each command three
times with the same local recording.

```powershell
cargo build --locked --release --features e2e
$env:VIDCORD_BENCH_COLD = "1"
python bench.py target/release/vidcord-native.exe path/to/replay.mp4
$env:VIDCORD_BENCH_IDLE = "1"
python bench.py target/release/vidcord-native.exe path/to/replay.mp4
Remove-Item Env:VIDCORD_BENCH_COLD, Env:VIDCORD_BENCH_IDLE
```

## Earlier 8.0 playback benchmark on a 1440p60 AV1 recording

Windows x64, Ryzen 7 7800X3D (16 logical CPUs), Media Foundation D3D11
playback, 9.28 s MP4 with three audio streams and keyframes 4.17 s apart.
Compared release builds with the e2e feature against 213f37c. Each column
reports the median of three runs. Each run played eight seconds and
measured 20 requests per seek pattern. CPU includes the app and sampled
children as a percentage of total machine capacity.

| Measurement | Before | After |
| --- | ---: | ---: |
| Playback CPU | 3.043% | 1.140% |
| Frames presented to the UI | 479 | 479 |
| Median playback working set | 219.5 MiB | 215.7 MiB |
| Repeated seeks | 5.74 ms | 1.74 ms |
| Short forward seeks | 2.90 ms | 2.50 ms |
| Varied exact seeks | 221.97 ms | 62.44 ms |
| First drag feedback | 140.97 ms | 5.58 ms |

Times end when the UI receives an image, before display scanout. Dragging
after playback can show a thumbnail within 140 ms of the target. The
decoder resolves the precise frame on release or after 55 ms at rest.
Unvisited regions still require decoding. Varied exact seek medians ranged
from 45 to 225 ms after the change, with individual waits approaching
400 ms. The drag figure should not be used to estimate exact seek time.

To repeat the workload with a local MP4 at least nine seconds long, install
psutil and run from the native directory in PowerShell. The comparison
sampled processes every 35 ms and stopped after the last drag. The standard
runner samples every 80 ms and closes the editor after the final settle delay.

```powershell
cargo build --locked --release --features e2e
$env:VIDCORD_BENCH_PREVIEW_ONLY = "1"
python bench.py target/release/vidcord-native.exe path/to/input.mp4
Remove-Item Env:VIDCORD_BENCH_PREVIEW_ONLY
```

## GPU export and drag feedback

On the Windows system below, these are median seconds from starting a fresh
file import in the running app to a saved MP4. Three trials per cell used
the same H.264 AMF encoder and source files on both paths. FFprobe verified
720 video frames, output height and audio in each file. The warm application
excludes startup, user interaction, file picker time and clipboard actions.

| Source → output | CPU decode and resize | AMF surfaces | Time saved |
| --- | ---: | ---: | ---: |
| 1080p → 480p | 1.068 | 1.035 | 3% |
| 4K → 480p | 4.881 | 2.395 | 51% |
| 1080p → 1080p | 1.567 | 1.468 | 6% |
| 4K → 4K | 4.440 | 4.164 | 6% |

The 20 MB preset scales to 854×480. The CPU path needed three attempts
per 4K file to fit, while the GPU path needed one. This is an end-to-end
gain including retries. Original-size runs used the 500 MB preset without
scaling. Sampled FFmpeg commands showed AMF hardware input and output
surfaces and vpp_amf only on scaled exports. No driver-level copy trace was
taken. The scaling algorithms differ and these timings do not measure quality.

A separate run measured Windows D3D11 interactions. Each seek metric is
the median of 20 requests. Drag feedback uses another set of varied positions
and counts the first interim or final image. Only exact seeks count toward
the other timings. Timings end at the UI texture update, before display scanout.

| Measurement | 1080p | 4K |
| --- | ---: | ---: |
| First preview | 145 ms | 154 ms |
| Cached seek | 1.05 ms | 1.09 ms |
| Forward seek | 2.67 ms | 5.84 ms |
| Varied exact seek | 49.6 ms | 100.7 ms |
| Varied drag feedback | 15.2 ms | 40.7 ms |
| Playback CPU, whole machine capacity | 0.74% | 0.78% |
| Playback working set, process tree | 174 MiB | 285 MiB |

For the 4K fixture change the generation command below to 3840x2160,
8 threads and CRF 22. Run bench.py once per file with VIDCORD_BENCH_EXPORT_ONLY=1
to reproduce the export table. Add VIDCORD_BENCH_ORIGINAL=1 for the original
size and VIDCORD_SOFTWARE_EXPORT=1 for the CPU control. Unset both variables
to return to default scaling and GPU processing.

## Earlier measurements before GPU export

Windows 11 Pro, Ryzen 7 7800X3D, 16 logical processors, Radeon RX 7900 GRE,
125% scaling, FFmpeg 9.0.2. All three runs used instrumented release builds
on the same PC. The Tauri client is the 8.0 app on this branch. The two Rust
runs used the same executable with D3D11 enabled or disabled. Both used egui
software rendering. The source was a synthetic 24-second 1080p30 H.264 clip
with a two-second GOP and AAC. Other codecs, frame rates, hardware and OSes
can behave differently.

| Measurement | Tauri 8.0 | Native software decode | Native D3D11 |
| --- | ---: | ---: | ---: |
| Startup readiness, median of five | 346 ms | Same executable | 37 ms |
| Idle working set | 391.4 MiB | 33.1 MiB | 33.0 MiB |
| Idle CPU, sampled | 0.00% | 0.00% | 0.00% |
| Import to first preview | 282 ms | 96.4 ms | 98.0 ms |
| Paused after import | 507.9 MiB | 35.5 MiB | 83.2 MiB |
| Play to first frame | 80.9 ms | 54.7 ms | 8.5 ms |
| Playback working set | 503.6 MiB | 172.1 MiB | 163.6 MiB |
| Playback CPU, share of all cores | 0.529% | 1.354% | 0.702% |
| Eight seconds of playback | 239 frames, 0 reported drops | 240 delivered | 241 delivered |
| Repeated seeks, median of 20 | 14.45 ms | 1.34 ms | 1.38 ms |
| Varied positions, median of 20 | 8.5 ms | 75.8 ms | 53.0 ms |
| Forward steps, median of 20 | Unmeasured | 1.47 ms | 3.00 ms |
| Import to encode request, median of three | 73 ms | 51.5 ms | 47.3 ms |
| Import to saved file, median of three | 1.002 s | 1.040 s | 1.046 s |

A final D3D11 confirmation after the timeline changes measured 33.6 MiB idle,
117 ms to first preview, 7.8 ms to start playback, 172 MiB and 0.629% CPU during
playback. The repeated, varied and forward medians were 1.36, 60.72 and 2.71 ms.
The encode request took 47.5 ms and the three exports finished in a median
1.034 s. This extra run used the same fixture and verified DXGI surfaces again.

### Workflow and output verification

With the app already running, the harness imported a new local path and
requested the 20 MB / 480p preset as soon as the editor allowed export. Tauri
used a second Open With launch. The native harness dispatched import directly.
The timer ended at UI completion. Picker interaction, manual editing, clipboard
actions and startup are excluded. All runs used automatic H.264 AMF, original
frame rate, no crop and no normalization.

| Import to finished, ms | Run 1 | Run 2 | Run 3 |
| --- | ---: | ---: | ---: |
| Tauri | 1086 | 981 | 1002 |
| Native software decode | 1040 | 1046 | 1036 |
| Native D3D11 | 1049 | 1032 | 1046 |

All nine files were 18,951,873 bytes. FFprobe reported 720 frames at 854 × 480
and AAC audio. This verifies stream properties and size. Three trials are too
few to attribute a 44 ms gap to either UI. The same external encoder accounts
for most elapsed time.

### Interpretation

- Startup uses fresh profiles on a running OS. Tauri times until Selenium finds
  the export control (346, 346, 347, 347, 310 ms). Native times until the
  initial UI callback (40, 37, 37, 37, 32 ms). Neither is a display paint timer.
- Working set includes child processes and can count shared pages twice.
  CPU sampling divides process CPU-time deltas by elapsed time and 16 processors.
  Sampling at roughly 80–100 ms can miss peaks and short-lived processes.
  Tauri idle sampling starts after discovery at 6.5 seconds. Native uses 2.2–4 s.
- Preview, playback and resource figures use one timed sequence per configuration.
  The previous [pre-decoder comparison](https://github.com/cyroz1/vidcord/blob/1119d73/native/BENCHMARKS.md)
  measured Tauri preview at 161 ms and playback CPU at 0.17%. Individual runs
  vary. The native timing uses texture delivery, which can include the initial
  frame at time zero. Tauri uses HTML readiness and the first frame callback.
  Delivery counts cannot detect compositor drops. FFplay used an SDL dummy sink.
  These tests do not measure audible synchronization.
- The repeated series alternates 28% and 72% of the clip. The varied series uses
  20 distinct positions, including a possible cached playback sample. These
  are discrete seeks spaced by 120 ms, excluding pointer travel. Tauri waits
  for non-seeking current data within 150 ms of target on an animation frame.
  Native waits for the requested texture. Individual D3D11 jumps reached 119 ms.
  A third series advances 100 ms per request. The portable path can read ahead
  in the rawvideo pipe. The earlier per-request FFmpeg implementation took
  77.2 ms on the same forward sequence.
- The D3D11 run verified DXGI surfaces for preview and playback. A separate
  hardware test compared frames at 0, 6.72, 17.28 and 0.5 seconds with FFmpeg
  RGB samples. Mean absolute channel differences ranged from 2.22 to 2.39
  out of 255. The GPU reader holds extra memory while paused to support reuse.

## 4K stress test

On the same Windows PC, the two native paths also processed a 24-second
3840 × 2160 test pattern. Use the fixture command below with 3840x2160,
8 threads and CRF 22. The export preset and test sequence stayed the same.
This extra test compares native decoder choices only.

| Measurement | Native software decode | Native D3D11 |
| --- | ---: | ---: |
| First preview | 151 ms | 133 ms |
| Play to first frame | 86.7 ms | 11.4 ms |
| Playback working set | 295.6 MiB | 285.6 MiB |
| Playback CPU | 2.864% | 0.750% |
| Repeated seeks | 1.33 ms | 1.39 ms |
| Varied positions | 183.9 ms | 99.2 ms |
| Forward steps | 1.54 ms | 4.03 ms |
| Import to encode request | 62.0 ms | 57.3 ms |
| Import to saved file | 4.760 s | 4.755 s |

The hardware run used DXGI surfaces. The longest measured jump took 269 ms.
Each of the six 480p exports had 720 frames and audio, with 16,357,348 bytes
per file. The preview decoder does not control FFmpeg's export-time decoding,
scaling or encoding. Measurements were taken before the final timeline input
changes.

## Renderer decision

An earlier controlled run compared the same egui code with two window and
rendering backends. Both had preview audio disabled. The default software
backend had lower startup, RAM and playback CPU in that run. The comparison
covers these two implementations only.

| Renderer                   | Startup | Idle working set | Playback working set | Playback CPU | Repeated seek |
| -------------------------- | ------: | ---------------: | -------------------: | -----------: | ------------: |
| egui software + softbuffer |   43 ms |         31.5 MiB |            122.3 MiB |        1.18% |       1.35 ms |
| eframe + OpenGL            |  164 ms |        143.7 MiB |            254.4 MiB |        1.41% |       0.77 ms |

The uninstrumented Windows native executable is about 11.3 MiB. The earlier
Tauri 8.0 executable was 5,948,928 bytes and uses a separately installed
WebView2 runtime. Neither binary includes FFmpeg.

## Reproduce from the repository root

Close other vidcord instances before measuring. Install the regular repository
toolchains, system FFmpeg, FFprobe and Python with psutil. On Windows
PowerShell, use a new path for the fixture.

```powershell
ffmpeg -f lavfi -i testsrc2=size=1920x1080:rate=30:duration=24 -f lavfi -i sine=frequency=440:duration=24 -c:v libx264 -threads 4 -crf 20 -preset veryfast -g 60 -pix_fmt yuv420p -c:a aac audit1080.mp4
npm ci
npm run tauri -- build --no-bundle --config src-tauri/tauri.e2e.conf.json --features e2e
node native/bench-tauri.cjs audit1080.mp4
# Repeat with the startup argument for startup-only trials.
node native/bench-tauri.cjs audit1080.mp4 startup
# Use the directory printed by the full baseline run.
python native/sample.py "<baseline-directory>"

cargo build --manifest-path native/Cargo.toml --release --locked --features e2e
python native/startup.py native/target/release/vidcord-native.exe
$env:SDL_AUDIODRIVER = "dummy"
python native/bench.py native/target/release/vidcord-native.exe audit1080.mp4
$env:VIDCORD_SOFTWARE_PREVIEW = "1"
python native/bench.py native/target/release/vidcord-native.exe audit1080.mp4
Remove-Item Env:VIDCORD_SOFTWARE_PREVIEW
$env:VIDCORD_GPU_FIXTURE = (Resolve-Path audit1080.mp4).Path
cargo test --manifest-path native/Cargo.toml --release --locked --features e2e hardware_fixture -- --ignored --nocapture
# Optional OpenGL renderer comparison
cargo build --manifest-path native/Cargo.toml --release --locked --features e2e,glow
python native/bench.py native/target/release/vidcord-native.exe audit1080.mp4
```

The Tauri harness prints its temporary profile path and leaves samples and
outputs there for inspection. The native runner checks its generated files and
removes its temporary directory on exit. Use a fresh terminal or restore the
audio driver environment after benchmarking. Build again without features for
an ordinary desktop binary.
