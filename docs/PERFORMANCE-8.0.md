# 8.0 performance audit

The baseline is [fb15845](https://github.com/cyroz1/vidcord/commit/fb158450959e36edcdf5428e66fc6404c9095a2d).
Measurements used Windows, Node 26.5.0, and a machine reporting 16 logical processors.
The native review covered source and mocked WebView behavior. Cargo was unavailable
locally. Installer size, desktop launch latency, GPU throughput, idle CPU, and peak
resident memory still need native measurements.

## Desktop build and window

| Local measurement | Baseline | 8.0 branch |
| --- | ---: | ---: |
| Vite modules transformed for desktop | 95 | 65 |
| Browser assets emitted then discarded | 62.4 MiB | 0 |
| Desktop JS, raw | 330.5 KiB | 323.9 KiB |
| Desktop JS, gzip | 107.5 KiB | 105.1 KiB |
| Startup route including CSS, gzip | 110.9 KiB | 108.7 KiB |

Run `npm ci`, `npm run build`, and `npm run bundle:check` at each revision.
These totals include the Vite update. The previous installer already excluded
the browser assets. The 62.4 MiB saving is intermediate build output.

- [Build entry](../scripts/build-desktop.mjs) excludes the web editor before Vite
  traverses imports. The hosted build retains its dynamic encoder import. Keep the
  post-build guard and check both bundles when changing chunk boundaries.
- [Window fitting](../src/hooks/useDesktopWindowSizing.ts) reads three native
  values per normal pass, down from four. Inner size is a fallback. Twenty move
  events spaced 16 ms apart produce one fit after the last event in the hook test.
  Scale, content, and viewport changes still schedule immediately. A fit still
  clones the control tree for intrinsic width and height, with additional passes
  on short screens. Profile those passes with the queue and dialogs open before
  caching dimensions across layout changes.
- [Preview](../src/components/PreviewPane.tsx) uses native media events, queued
  seeks and a separate full-resolution snapshot path. Desktop playhead motion is
  already coalesced by animation frame. A zero-width track now skips the seek.
  [Loopback preview](../src-tauri/src/preview_source.rs) bounds active requests
  at eight and source registrations at sixteen.

## Native processing and services

| Path | Findings and remaining measurements |
| --- | --- |
| [Import and output](../src-tauri/src/commands/files.rs) | Folder traversal stops at 100,000 entries. Cross-volume publication can require a full copy. Measure that separately from encoding, retaining atomic publication and cancellation cleanup. |
| [FFprobe](../src-tauri/src/ffmpeg.rs) and [encoder discovery](../src-tauri/src/ffmpeg/encoders.rs) | Concurrent probes share work. The metadata cache holds 32 entries. Four lossless entries share a 100,000-keyframe budget. Compare cold and warm opens separately. |
| [FFmpeg jobs](../src-tauri/src/commands/compression.rs) | Concurrent software jobs already split the CPU thread budget. Diagnostics retain at most 200 lines and 256 KiB. Normal progress events are spaced by 250 ms with a completion exception. Measure decoding, normalization, sample passes and size retries separately before changing encoding quality or concurrency. |
| [React progress](../src/hooks/useCompression.ts) and [settings](../src/hooks/useSettings.ts) | Progress uses frame batching with a hidden-window timeout. Saves are debounced. Preserve cancellation ownership and the final settings flush on exit. |
| [Updates](../src-tauri/src/commands/updates.rs), [reports](../src-tauri/src/commands/feedback.rs) and [Worker](../workers/feedback/src/index.js) | Installer downloads have a 512 MiB limit. Report retention is capped at three and the Worker limits bodies to 256 KiB. No changes to signing, notifications, publication or report delivery. |

## Browser playback and export

- [Timeline](../src/web/WebTrimTimeline.tsx) reads layout and seeks once per
  animation frame during motion. Release commits its own position immediately.
  [Paused previews](../src/previewFrame.ts) reuse a canvas up to 960 pixels
  on the long side, removing synchronous JPEG encoding and image decoding.
- The first Chromium compression stalled on the six-second fixture. With the
  [worker changes](../src/web/ffmpegEngine.ts) and updated build dependencies,
  the suite completed real MP4, lossless, GIF, WebP, audio and batch exports.
  Isolated pages cap decoder and filter threads at four each and x264 at eight,
  subject to hardware concurrency. These settings bound FFmpeg work within the
  prebuilt worker pool. They do not shrink the pool itself.
- A test sends 1,000 progress callbacks without scheduling another timeout.
  The existing timer checks the current silence deadline. The first complete
  speed sample bypasses both detail throttles so short trims can show progress.
- [Export retries](../src/web/webExporter.ts) may retain a successful candidate
  while encoding a better fit. Budget for the worker heap, candidate, new output
  and download Blob when measuring long clips. A mobile viewport with CPU
  throttling exercises the flow but cannot establish a physical phone's memory limit.

## CI and remaining verification

Each workflow now watches its own definition. Desktop build and end-to-end jobs
also watch the scripts they execute. Site parity checks include untracked output.
The release tag, signing, and publication paths are unchanged. The lockfile update
cleared the two npm audit findings. Run the [verification matrix](ARCHITECTURE.md#verification-and-workflow-scope)
before release. For native profiling, compare the same clips, presets, monitor
scale, FFmpeg build and power mode across revisions. Record cold launch, settled
idle, seek latency, peak memory, elapsed export time and output size separately.
