# 8.0 performance audit

> Historical WebView measurements. For the shipping Rust editor see
> [native benchmarks](../native/BENCHMARKS.md) and [architecture](ARCHITECTURE.md).

The baseline is [fb15845](https://github.com/cyroz1/vidcord/commit/fb158450959e36edcdf5428e66fc6404c9095a2d).
Measurements used Windows, Node 26.5.0, and a machine reporting 16 logical processors.
The Windows measurements below cover startup, CPU, memory, playback,
scrubbing and export on an instrumented Tauri release build.

## Desktop build and window

| Local measurement                     |  Baseline | 8.0 branch |
| ------------------------------------- | --------: | ---------: |
| Vite modules transformed for desktop  |        95 |         65 |
| Browser assets emitted then discarded |  62.4 MiB |          0 |
| Desktop JS, raw                       | 330.5 KiB |  323.9 KiB |
| Desktop JS, gzip                      | 107.5 KiB |  105.1 KiB |
| Startup route including CSS, gzip     | 110.9 KiB |  108.7 KiB |

Run `npm ci`, `npm run build`, and `npm run bundle:check` at each revision.
These totals include the Vite update. The previous installer already excluded
the browser assets. The 62.4 MiB saving is intermediate build output.

- [Build entry](https://github.com/cyroz1/vidcord/blob/9eb0f6b6bf33b86697f6b8bf7141071d941217f7/scripts/build-desktop.mjs) excludes the web editor before Vite
  traverses imports. The hosted build retains its dynamic encoder import. Keep the
  post-build guard and check both bundles when changing chunk boundaries.
- [Window fitting](https://github.com/cyroz1/vidcord/blob/9eb0f6b6bf33b86697f6b8bf7141071d941217f7/src/hooks/useDesktopWindowSizing.ts) reads three native
  values per normal pass, down from four. Inner size is a fallback. Twenty move
  events spaced 16 ms apart produce one fit after the last event in the hook test.
  Scale, content, and viewport changes still schedule immediately. A fit still
  clones the control tree for intrinsic width and height, with additional passes
  on short screens. Profile those passes with the queue and dialogs open before
  caching dimensions across layout changes.
- [Preview](https://github.com/cyroz1/vidcord/blob/9eb0f6b6bf33b86697f6b8bf7141071d941217f7/src/components/PreviewPane.tsx) uses native media events, queued
  seeks and a separate full-resolution snapshot path. Desktop playhead motion is
  already coalesced by animation frame. A zero-width track now skips the seek.
  [Loopback preview](https://github.com/cyroz1/vidcord/blob/9eb0f6b6bf33b86697f6b8bf7141071d941217f7/src-tauri/src/preview_source.rs) bounds active requests
  at eight and source registrations at sixteen.

## Native processing and services

| Path                                                                                                                                             | Findings and remaining measurements                                                                                                                                                                                                                                                                                  |
| ------------------------------------------------------------------------------------------------------------------------------------------------ | -------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| [Import and output](https://github.com/cyroz1/vidcord/blob/9eb0f6b6bf33b86697f6b8bf7141071d941217f7/src-tauri/src/commands/files.rs)                                                                                          | Folder traversal stops at 100,000 entries. Cross-volume publication can require a full copy. Measure that separately from encoding, retaining atomic publication and cancellation cleanup.                                                                                                                           |
| [FFprobe](https://github.com/cyroz1/vidcord/blob/9eb0f6b6bf33b86697f6b8bf7141071d941217f7/src-tauri/src/ffmpeg.rs) and [encoder discovery](https://github.com/cyroz1/vidcord/blob/9eb0f6b6bf33b86697f6b8bf7141071d941217f7/src-tauri/src/ffmpeg/encoders.rs)                                               | Concurrent probes share work. The metadata cache holds 32 entries. Four lossless entries share a 100,000-keyframe budget. Compare cold and warm opens separately.                                                                                                                                                    |
| [FFmpeg jobs](https://github.com/cyroz1/vidcord/blob/9eb0f6b6bf33b86697f6b8bf7141071d941217f7/src-tauri/src/commands/compression.rs)                                                                                          | Concurrent software jobs already split the CPU thread budget. Diagnostics retain at most 200 lines and 256 KiB. Normal progress events are spaced by 250 ms with a completion exception. Measure decoding, normalization, sample passes and size retries separately before changing encoding quality or concurrency. |
| [React progress](https://github.com/cyroz1/vidcord/blob/9eb0f6b6bf33b86697f6b8bf7141071d941217f7/src/hooks/useCompression.ts) and [settings](https://github.com/cyroz1/vidcord/blob/9eb0f6b6bf33b86697f6b8bf7141071d941217f7/src/hooks/useSettings.ts)                                                     | Progress uses frame batching with a hidden-window timeout. Saves are debounced. Preserve cancellation ownership and the final settings flush on exit.                                                                                                                                                                |
| [Updates](https://github.com/cyroz1/vidcord/blob/9eb0f6b6bf33b86697f6b8bf7141071d941217f7/src-tauri/src/commands/updates.rs), [reports](https://github.com/cyroz1/vidcord/blob/9eb0f6b6bf33b86697f6b8bf7141071d941217f7/src-tauri/src/commands/feedback.rs) and [Worker](https://github.com/cyroz1/vidcord/blob/9eb0f6b6bf33b86697f6b8bf7141071d941217f7/workers/feedback/src/index.js) | Installer downloads have a 512 MiB limit. Report retention is capped at three and the Worker limits bodies to 256 KiB. No changes to signing, notifications, publication or report delivery.                                                                                                                         |

## Browser playback and export

- [Timeline](https://github.com/cyroz1/vidcord/blob/9eb0f6b6bf33b86697f6b8bf7141071d941217f7/src/web/WebTrimTimeline.tsx) reads layout and seeks once per
  animation frame during motion. Release commits its own position immediately.
  [Paused previews](https://github.com/cyroz1/vidcord/blob/9eb0f6b6bf33b86697f6b8bf7141071d941217f7/src/previewFrame.ts) reuse a canvas up to 960 pixels
  on the long side, removing synchronous JPEG encoding and image decoding.
- The first Chromium compression stalled on the six-second fixture. With the
  [worker changes](https://github.com/cyroz1/vidcord/blob/9eb0f6b6bf33b86697f6b8bf7141071d941217f7/src/web/ffmpegEngine.ts) and updated build dependencies,
  the suite completed real MP4, lossless, GIF, WebP, audio and batch exports.
  Isolated pages cap decoder and filter threads at four each and x264 at eight,
  subject to hardware concurrency. These settings bound FFmpeg work within the
  prebuilt worker pool. They do not shrink the pool itself.
- A test sends 1,000 progress callbacks without scheduling another timeout.
  The existing timer checks the current silence deadline. The first complete
  speed sample bypasses both detail throttles so short trims can show progress.
- [Export retries](https://github.com/cyroz1/vidcord/blob/9eb0f6b6bf33b86697f6b8bf7141071d941217f7/src/web/webExporter.ts) may retain a successful candidate
  while encoding a better fit. Budget for the worker heap, candidate, new output
  and download Blob when measuring long clips. A mobile viewport with CPU
  throttling exercises the flow but cannot establish a physical phone's memory limit.

## Windows native measurements

This run used Windows 11 Pro build 26300 with a Ryzen 7 7800X3D (16 logical
processors), Radeon RX 7900 GRE, WebView2 155.0.4283.45, FFmpeg 9.0.2 and
Rust 1.101.0. The executable used the release profile, production frontend,
and the repository's embedded WebDriver feature for automation and isolated
settings. Each launch had a fresh WebView2 data directory. Automatic update
checks were deferred. The machine and filesystem caches stayed warm.

Build the instrumented executable from the repository root with
`npm run tauri -- build --no-bundle --config src-tauri/tauri.e2e.conf.json --features e2e`.
Use the [desktop runner](https://github.com/cyroz1/vidcord/blob/9eb0f6b6bf33b86697f6b8bf7141071d941217f7/scripts/e2e/run-desktop.mjs) for the driver
connection pattern. Set a unique `VIDCORD_E2E_DATA_DIR` and
`WEBVIEW2_USER_DATA_FOLDER` for each launch. Generate the fixture with

```sh
ffmpeg -f lavfi -i testsrc2=size=1920x1080:rate=30:duration=24 -f lavfi -i sine=frequency=440:duration=24 -c:v libx264 -threads 4 -crf 20 -preset veryfast -g 60 -pix_fmt yuv420p -c:a aac audit1080.mp4
```

The test sampled cumulative user and kernel CPU time, working set and private
commit for the app and its descendants roughly every 100 ms using psutil.
CPU percentages divide sampled process CPU seconds by elapsed seconds and
16 logical processors. Working set sums can count shared pages more than once.
Private commit includes pages that may be outside RAM. Short-lived processes and
peaks between samples can be missed. The WebDriver client and sampler ran
outside the measured tree. Some startup work, including encoder discovery,
runs after the frontend signals readiness.

### Startup, preview and scrubbing

The native log measured 1,106, 1,276, 1,484, 1,530 and 1,401 ms from Rust
startup to the frontend-ready command. The median was **1,401 ms**. This
excludes process creation and does not measure a cold boot. The two full
runs opened the fixture by launching a second instance. The existing window
had a decoded frame within 207 and 203 ms, including polling overhead.

Each run played for eight seconds. The first presented-frame callback arrived
90 and 81 ms after starting playback. The HTML player reported 239 frames
and zero drops in each interval. Each of the 40 synthetic playhead drags
sent 32 moves over eight animation frames, alternating between 28% and 72%
of the timeline. From release to the first animation frame with seeking
finished, current data available and time within 150 ms of the requested
fraction, the median was **52.0 ms**, the 95th percentile 54.2 ms and the
maximum 58.3 ms. The largest position difference was 65 ms, including
pointer-coordinate rounding. This measures seek settlement, not physical
input-to-display latency.

| Phase                                     | Mean CPU in each run | Median working set (MiB) | Median private commit (MiB) |
| ----------------------------------------- | -------------------: | -----------------------: | --------------------------: |
| Idle before import, 6.5 s                 |        0.06% / 0.08% |                387 / 388 |                   234 / 232 |
| Playing                                   |        0.37% / 0.21% |                508 / 507 |                   427 / 414 |
| Paused, 3 s                               |        0.07% / 0.07% |                506 / 506 |                   369 / 368 |
| Repeated scrubs                           |        1.47% / 1.56% |                514 / 513 |                   397 / 394 |
| Idle with clip after three exports, 6.5 s |        0.00% / 0.02% |                545 / 542 |                   435 / 429 |

The first column of each pair comes from the software session, the second
from the AMF session. The app process alone used about 28 MiB of working
set at idle. WebView2 accounted for 359–360 MiB before import. The loaded
preview retained memory after export. The post-export working set was
26–28 MiB above the settled pre-export preview. A longer open/close soak
would distinguish persistent growth from reusable buffers.

### Native export

The Advanced UI exported the full clip three times per encoder at source
resolution and frame rate, 7,265 kb/s video and 128 kb/s AAC. The destination
was a local folder with completion actions disabled. Times include the UI
click through return to the idle export button, polled about every 60 ms.

| Encoder        | Wall times (s)      | Median (s) | Median run CPU | Peak tree working set (MiB) | Peak private commit (MiB) |
| -------------- | ------------------- | ---------: | -------------: | --------------------------: | ------------------------: |
| libx264 fast   | 2.704, 2.509, 2.460 |      2.509 |         70.63% |                       1,451 |                     1,696 |
| h264_amf speed | 1.564, 1.560, 1.586 |      1.564 |         16.99% |                         790 |                       735 |

AMF reduced median elapsed time by 38% on this fixture. FFmpeg alone peaked
at 899 MiB with x264 and 247 MiB with AMF. FFprobe verified the encoder
tag, 720 H.264 frames at 1920×1080, 24 seconds and AAC in every MP4.
The files were 22,167,606 bytes each with x264 and 22,137,010 bytes each
with AMF. The logs confirmed no software fallback. No visual quality
equivalence or GPU utilization percentage was measured.

A separate FFmpeg-only comparison rotated three configurations over three
rounds at the same bitrate and preset. Automatic threading took a median
2.350 s and 898 MiB median peak working set. Four decoder threads took
2.372 s and 829 MiB. Adding a 12-thread encoder limit took 2.935 s and
598 MiB. The decoder-only limit saved 69 MiB here. Keep automatic sizing
until testing additional source codecs and higher resolutions. The combined
limit cost about 25% more time and changed the output size.

These are single-machine measurements for the 8.0 branch. They do not
establish a speedup over 7.9 or predict macOS, Linux, battery-powered or
4K performance. The executable includes WebDriver, so use a signed
distribution build for installer size comparisons.

## Import to finished video

Using the same 24-second source and Windows hardware, the following comparison
starts at an Open With invocation into an already running app. Each trial used
a different input path. The driver clicked Compress on the first animation
frame where the new filename was visible and export was enabled, then timed
through the return of the idle button and checked the saved file. This
includes FFprobe, path selection, any sample pass, encoding and publication.
Preview decoding runs in parallel. There was no wait for playback, manual
editing, clipboard copy or file picker. The previous build was b3df1f0.

| 20 MB target                      | Previous times (ms)   | Revised times (ms)    | Median reduction |
| --------------------------------- | --------------------- | --------------------- | ---------------: |
| Compress, 480p, automatic encoder | 1,282 / 1,206 / 1,191 | 1,059 / 993 / 1,014   |              16% |
| Advanced, 1080p, fixed h264_amf   | 1,880 / 1,855 / 1,859 | 1,544 / 1,500 / 1,499 |              19% |

The revised median time to the export click was 77 ms at 480p and 73 ms
at 1080p. Every revised result contained 720 H.264 frames and 24 seconds
of AAC audio. All six fixed-encoder 1080p files had the same SHA-256
digest and size of 20,054,557 bytes.

Two changes explain the difference. The RX 7900 GRE failed both H.264 and
HEVC initialization at 64×64 despite supporting normal video sizes. A
320×240 single-frame validation correctly enabled automatic H.264 AMF
selection. Previously the automatic test used libx264. Existing explicit
encoder choices still take precedence. With AMF manually selected on the
old build, the 480p median was 1,299 ms.

Desktop video exports below 30 seconds now skip the sample encode. Each
previous run encoded a three-second sample before the full output. The
revised runs needed one FFmpeg pass each. Size checks still trigger retries
on misses, which can cost more than a sample for some sources. The revised
480p files used 18,951,873 bytes versus about 20,875,000 before. FFmpeg
SSIM against the scaled input on the first 480p output went from 0.999916
to 0.999818. This synthetic clip does not establish perceptual quality on
gameplay, screen recordings or camera footage.

## CI and remaining verification

Each workflow now watches its own definition. Desktop build and end-to-end jobs
also watch the scripts they execute. Site parity checks include untracked output.
The release tag, signing, and publication paths are unchanged. The lockfile update
cleared the two npm audit findings. Run the [verification matrix](ARCHITECTURE.md#verification-and-workflow-scope)
before release. For native profiling, compare the same clips, presets, monitor
scale, FFmpeg build and power mode across revisions. Record cold launch, settled
idle, seek latency, peak memory, elapsed export time and output size separately.
