# Windows comparison with Tauri 8.0

**Switching frontends saved about 360 MiB at idle on this PC. It did not
shorten the measured export workflow.** For an app already running, the
three-trial median was 1.009 s for Tauri and 1.041 s for Rust. The native
frontend reached the export request sooner. Most elapsed time went to the
same external encoder.

## Measurements

Windows 11 Pro, Ryzen 7 7800X3D, 16 logical processors, Radeon RX 7900 GRE,
125% display scaling, FFmpeg 9.0.2. The comparison uses instrumented release
builds from Tauri `9eb0f6b` and native `aaeff6b`. The source is a generated
24-second 1920 × 1080 H.264 clip at 30 fps with a two-second GOP and AAC.
All results are local observations. The numbers do not predict other GPUs,
4K recordings, battery use or other operating systems.

| Observation                               |                    Tauri 8.0 |     Rust software renderer |
| ----------------------------------------- | ---------------------------: | -------------------------: |
| Launch to frontend readiness, median of 5 |                       309 ms |                      35 ms |
| Settled idle working set                  |                    391.5 MiB |                   30.7 MiB |
| Idle CPU, sampled                         |                        0.00% |                      0.00% |
| Import to first preview frame available   |                       161 ms |                      97 ms |
| Paused after first preview                |                    512.1 MiB |                   33.8 MiB |
| Play to first frame                       |                        91 ms |                      53 ms |
| Playback working set                      |                      504 MiB |                  156.5 MiB |
| Playback CPU, share of all cores          |                        0.17% |                      1.18% |
| 8 seconds of playback                     | 239 frames, 0 reported drops | 240 frames delivered to UI |
| Repeated seek, 20 alternating positions   |                      12.7 ms |                     1.3 ms |
| Fresh seek, 20 distinct positions         |                       8.0 ms |                    76.9 ms |
| Import to encode request, median of 3     |                        71 ms |                      51 ms |
| First export peak sampled working set     |                    737.9 MiB |                  249.8 MiB |
| First export CPU, share of all cores      |                        42.2% |                      48.1% |
| Import to finished video, median of 3     |                     1,009 ms |                   1,041 ms |

### What the timers count

- Startup uses fresh test profiles on a running OS. Tauri times from launch
  to an external driver finding the export button (334, 344, 307, 308, 309 ms).
  Rust times from launch to the first egui callback (36, 35, 30, 29, 35 ms).
  These are readiness proxies with different instrumentation and polling costs.
  Neither measures the exact moment pixels reached the display. Other Tauri
  launches during screenshot collection exceeded 1.4 seconds.
- Working set includes child processes, including WebView2, FFmpeg, FFprobe
  and FFplay when active. Shared pages can be counted more than once. CPU uses
  process CPU-time deltas divided by elapsed time and 16 processors. Sampling
  every 80–100 ms misses some short-lived processes and peaks. Idle values can
  round to zero. The Tauri idle window began 6.5 seconds after readiness to
  exclude encoder discovery. Native used the interval from 2.2 to 4 seconds.
- Tauri measures HTML video readiness and the first video frame callback.
  Native measures a decoded frame arriving at the UI texture. The native count
  cannot establish compositor drops. FFplay ran with an SDL dummy audio sink
  during the timed native run. This comparison does not establish A/V sync.
- The seek test requests single positions, alternating 28% and 72%, then 20
  varied positions. It excludes pointer travel. Tauri waits for a non-seeking
  video with current data within 150 ms of the requested media time on an
  animation frame. Native waits for the requested texture update. These differ
  from the continuous drag procedure in [the 8.0 audit](../docs/PERFORMANCE-8.0.md).
  Native keeps up to 16 frames per selected clip. Its first two requests took
  71 and 84 ms. Uncached requests launch a decoder and seek from an earlier
  keyframe. Six decoder threads on fresh seeks reduced the earlier three-thread
  median of 89 ms. Playback still uses three threads.
- The workflow starts at an Open With launch into the running Tauri app, or
  direct import dispatch in the running native process. Native does not have
  second-instance forwarding. Both begin exporting as soon as the new file can
  be exported and stop at UI completion. No manual editing, file picker,
  clipboard action or explicit wait for playback is included. Launch time is
  excluded. Each trial uses a new local input path.
- Compress used the 20 MB / 480p preset, automatic H.264 AMF, no crop, source
  FPS and no normalization. Tauri took 1,021 / 1,009 / 996 ms. Native took
  1,041 / 1,029 / 1,052 ms. All six files were 18,951,873 bytes and FFprobe
  found 720 video frames at 854 × 480 and AAC audio. Matching size and stream
  properties do not establish byte identity. Three runs are insufficient to
  attribute a 32 ms difference to either UI.

## Renderer decision

An earlier controlled run compared the same egui code with two window and
rendering backends. Both had preview audio disabled. The default software
backend had lower startup, RAM and playback CPU in that run. The comparison
covers these two implementations only.

| Renderer                   | Startup | Idle working set | Playback working set | Playback CPU | Repeated seek |
| -------------------------- | ------: | ---------------: | -------------------: | -----------: | ------------: |
| egui software + softbuffer |   43 ms |         31.5 MiB |            122.3 MiB |        1.18% |       1.35 ms |
| eframe + OpenGL            |  164 ms |        143.7 MiB |            254.4 MiB |        1.41% |       0.77 ms |

The uninstrumented Windows native executable is 7,753,728 bytes. The earlier
Tauri 8.0 executable was 5,948,928 bytes and uses a separately installed
WebView2 runtime. Neither binary includes FFmpeg.

## Reproduce from the repository root

Close other vidcord instances before measuring. Install the regular repository
toolchains, system FFmpeg, FFprobe, FFplay and Python with psutil. On Windows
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
cargo build --manifest-path native/Cargo.toml --release --locked --features e2e,glow
python native/bench.py native/target/release/vidcord-native.exe audit1080.mp4
```

The Tauri harness prints its temporary profile path and leaves samples and
outputs there for inspection. The native runner checks its generated files and
removes its temporary directory on exit. Use a fresh terminal or restore the
audio driver environment after benchmarking. Build again without features for
an ordinary desktop binary.
