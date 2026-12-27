# Desktop performance audit

> Historical WebView measurements. For the shipping Rust editor see
> [native benchmarks](../native/BENCHMARKS.md) and [architecture](ARCHITECTURE.md).

This audit covers the Tauri desktop app on branch `7.9`, starting from commit
`4abff9a`. It traces application startup and file opening, frontend layout and gestures,
HTML video preview, FFprobe, encoding and publication, and memory retained between jobs.

## Fixes

| Area | Finding and fix |
| --- | --- |
| Encoding | FFmpeg converted every HDR or deep-color frame before dropping frames for a lower output rate. Single and Batch exports now pass the probed frame rate, and the filter graph drops frames first when downsampling. Upsampling and inputs without a known rate keep their original filter order. [Compression](https://github.com/cyroz1/vidcord/blob/9df00aa15ac0ab48fbeb83250b56ae8a7f6cd9c5/src-tauri/src/commands/compression.rs) |
| Preview and scrubbing | The drag handler, preview props, and imperative preview handle could repeat the same seek and update app state for every drag point. The timeline now sends one request path and updates the playhead without storing the scrub position in React state. While the decoder is seeking, the preview holds only the latest request across drags, releases, and keyboard steps. Supported WebViews can seek approximately while dragging. Release replaces the pending request with the exact position. Snapshot capture waits for that exact seek and its decoded frame. [Timeline and preview](https://github.com/cyroz1/vidcord/blob/9df00aa15ac0ab48fbeb83250b56ae8a7f6cd9c5/src/App.tsx) · [Preview player](https://github.com/cyroz1/vidcord/blob/9df00aa15ac0ab48fbeb83250b56ae8a7f6cd9c5/src/components/PreviewPane.tsx) |
| Linux preview | The WebView can close a range request when a newer seek supersedes it. Normal connection closure no longer takes the shared log lock or adds request errors to the log. Source validation and range delivery still run through the existing preview server. [Loopback server](https://github.com/cyroz1/vidcord/blob/9df00aa15ac0ab48fbeb83250b56ae8a7f6cd9c5/src-tauri/src/preview_source.rs) |
| Window sizing | Trim slider input and numeric readouts could trigger repeated native geometry queries and hidden DOM layouts. Actual height changes still trigger fitting through the resize observer. On displays where the regular layout fits, the sizing pass skips both compact-layout measurements. [Window sizing](https://github.com/cyroz1/vidcord/blob/9df00aa15ac0ab48fbeb83250b56ae8a7f6cd9c5/src/hooks/useDesktopWindowSizing.ts) |
| UI polish | One preview button switches between Play and Stop, retaining focus during the transition. The focused control remains visible and no longer requests a permanent opacity compositing layer. [Preview player](https://github.com/cyroz1/vidcord/blob/9df00aa15ac0ab48fbeb83250b56ae8a7f6cd9c5/src/components/PreviewPane.tsx) · [Styles](https://github.com/cyroz1/vidcord/blob/9df00aa15ac0ab48fbeb83250b56ae8a7f6cd9c5/src/App.css) |
| Startup | The desktop document starts loading the native route and stylesheet during HTML parsing. The encoder refresh waits for the first quiet period, including folder scanning, and later imports no longer schedule it again. The install action can still explicitly refresh FFmpeg capabilities. [Desktop build](https://github.com/cyroz1/vidcord/blob/9df00aa15ac0ab48fbeb83250b56ae8a7f6cd9c5/scripts/prune-desktop-dist.mjs) · [Encoder discovery](https://github.com/cyroz1/vidcord/blob/9df00aa15ac0ab48fbeb83250b56ae8a7f6cd9c5/src/hooks/useEncoders.ts) |
| Idle memory | The frontend used to keep up to eight lossless keyframe arrays keyed by selection generation. It now keeps one normalized array for the active selection and drops it on a new selection. The backend hardware-decode verdict cache now holds up to 32 entries and uses canonical path, size, and modification time so a replaced file can be retested. [Lossless state](https://github.com/cyroz1/vidcord/blob/9df00aa15ac0ab48fbeb83250b56ae8a7f6cd9c5/src/App.tsx) · [Decode cache](https://github.com/cyroz1/vidcord/blob/9df00aa15ac0ab48fbeb83250b56ae8a7f6cd9c5/src-tauri/src/commands/compression.rs) |

## Measurements

### HDR downsampling

On Linux ARM64 with FFmpeg 7.0.2, an eight-second 1280×720, 60 fps, 10-bit PQ HEVC
fixture was converted to SDR BT.709 at 30 fps. Each run decoded the source, ran the color and
FPS filters, and hashed the resulting frames using FFmpeg's `framemd5` muxer. The benchmark
covers the filter stage and decoding.

| Filter order | Three wall times | Median |
| --- | --- | --- |
| Color conversion, then FPS | 12.42 s, 12.69 s, 11.75 s | 12.42 s |
| FPS, then color conversion | 6.89 s, 7.24 s, 6.64 s | 6.89 s |

Median time fell 44.5%. All 240 output frames matched by timestamp and hash in all six runs.
The cost reduction depends on source frame rate, output frame rate, and the conversion required.

A separate test passed the same fixture through the native Tauri compression command using
software H.264. The command probed, transcoded, and published the MP4. Two runs per build
had medians of 9.28 s before and 6.69 s after, a 27.9% reduction. All four MP4 outputs had the
same SHA-256 digest. FFprobe verified 240 frames at 30 fps, 1280×720, `yuv420p`, and BT.709.

An exploratory two-job H.264 Batch test used the existing two-thread encoder budget with a 45-second
960×540 source scaled to 640×360. Reducing the filter or decoder thread limits produced overlapping
wall times with the default, so the tested thread settings were left out of the patch.

### Startup and idle memory

A cold-cache Chromium test served the same production desktop bundle with and without
the two desktop preload links, using mocked Tauri IPC. Across four runs per variant, the
median desktop module fetch started at 98.4 ms without the links and 19.6 ms with them.
Median time to the frontend-ready call moved from 348.3 ms to 310.7 ms. The four ready
times overlapped, and this test measures a localhost browser run rather than native launch.

An isolated Linux ARM64 Wayland run also compared native debug builds of the
baseline and the startup patch. Each launch used a fresh app profile, with the
builds alternated across six launches. The backend's median frontend-ready time
was 775 ms on the baseline and 753 ms with the patch. The three observations
were 920, 775, and 767 ms before, and 757, 753, and 748 ms after. Median idle
process-tree proportional set size was 288.3 MiB before and 285.8 MiB after,
with overlapping observations. This sample measures an empty app after startup.
It is separate from the retained heap after importing files.

In a separate Chromium test, each build loaded eight synthetic Lossless Trim selections
with 100,000 keyframes each through mocked Tauri IPC. Chromium's DevTools protocol
forced garbage collection before and after each run. Across three runs per build, the median
JavaScript heap increase fell from 8.73 MiB to 1.72 MiB. The reduction was 7.00 MiB across
this workload. The measurement covers retained frontend JavaScript heap.

### Repeated scrubbing on macOS

A release could previously schedule a new exact seek even if the decoder was busy. Repeated
releases could keep interrupting pending work. Releases now follow the same backpressure as
drag updates, and each release replaces the pending approximation with an exact seek. The UI
playhead still updates with the pointer. WebViews with `fastSeek` can choose a nearby position
during the drag to reduce decoding work, so the exact frame is guaranteed only after the final
seek settles. Frame-step shortcuts use the newest requested position, including when it is queued.

A 45-second H.264 clip was loaded into the desktop frontend with real browser media decoding
and mocked Tauri IPC. A scripted sequence sent 12 drags with two movements each and released
at 72% of the timeline. Each browser ran twice per build.

| Browser | Baseline decoder submissions | Patched decoder submissions | Final position |
| --- | --- | --- | --- |
| Chromium | 36 exact in both runs | 9 and 10 exact | 32.376 s in all runs |
| Playwright WebKit on Linux | 36 exact in both runs | 9 and 10 approximate, followed by 1 exact | 32.376 s in all runs |

In WebKit the final frame settled in 38–70 ms with backpressure and 18–32 ms in the baseline
on this short input. The change reduces work during repeated drags and allows the in-flight
seek to finish before submitting the final one. macOS WKWebView timing needs a native run.

### Resource bounds

A scrub now retains one pending decoder target. A regular layout pass that fits the work area
uses two hidden measurements instead of the previous four, with one additional height measurement
if a previously expanded window width needs it. In a session with eight maximum-sized Lossless
Trim scans, the frontend keyframe retention limit falls from 800,000 numeric entries to 100,000.
The backend keyframe cache has a separate 100,000-entry limit across its files.

## Verification

| Check | Result |
| --- | --- |
| Frontend lint, TypeScript, Vitest | Passed. 287 tests in 43 files. |
| Rust formatting, Clippy with warnings denied, Cargo tests | Passed. 205 tests. |
| Desktop production build and bundle budgets | Passed. Desktop route 108.9 KiB gzip. |
| Browser build, generated asset parity, site validation, version and extension checks | Passed. |
| Browser end-to-end tests | Three Chromium scenarios passed. |
| Native Linux ARM64 scaled Wayland | The short-display layout scenario passed. |
| Native Linux ARM64 end-to-end | Startup, import errors, mode and settings controls, snapshot, and standard MP4 export passed during the audit. Full Wayland and X11-backed runs were interrupted by SIGSEGV in the host's WebKitGTK 2.47.3 Web process. Focused native runs reproduced the Web process failure on both builds with H.264 and, independently, with a video-only VP8 WebM using the host GStreamer plugins. |
| Native Linux ARM64 export commands | Passed. Single HDR conversion and a Batch containing HDR and SDR inputs produced the requested frame rates. Lossless Trim, GIF, and animated WebP outputs passed container or stream inspection. |
| Native CI on `2530950` | All macOS, Windows, Linux, and scaled Wayland UI jobs passed. The macOS log confirmed that repeated scrubs settled at the final drag position. All five installer builds passed. [UI tests](https://github.com/cyroz1/vidcord/actions/runs/46288548942) · [Builds](https://github.com/cyroz1/vidcord/actions/runs/46288548922) |

The first CI run flagged two Rust dependencies in the existing lockfile.
The follow-up updates `cookie` from 0.18.1 to 0.18.3 and `url` from 2.5.8
to 2.5.9. Cargo also resolved `form_urlencoded` to the version required by
`url` 2.5.9. The local Rust audit passed after those updates.
[Cookie advisory](https://rustsec.org/advisories/RUSTSEC-2026-0594.html) ·
[URL advisory](https://rustsec.org/advisories/RUSTSEC-2026-0592.html)

The Linux test host gained Oracle Linux GStreamer and desktop test packages. A libav decoder
from Ubuntu was loaded from a temporary directory for media testing because the host originally
lacked H.264 playback.
[Oracle Linux AppStream](https://yum.oracle.com/repo/OracleLinux/OL10/appstream/aarch64/index_src.html)
· [Ubuntu libav plugin archive](https://ports.ubuntu.com/ubuntu-ports/pool/universe/g/gst-libav1.0/)

The desktop E2E suite runs the 12-drag regression through the platform WebView
with `npm run e2e:desktop`. For a manual WKWebView check, open a long-GOP
H.264 or HEVC clip, alternate rapid drags between distant parts of the timeline,
and release several times in quick succession. Check that the playhead tracks
the pointer, that the last release settles on the intended frame, and that
comma and period advance from that final position.

## Review scope

The adjacent paths reviewed include settings hydration and save coalescing, Open With delivery,
folder scan cancellation, export progress and cancellation, adaptive retry and output reservation,
clipboard and staged output, and updater and feedback startup behavior. The audit covers the
desktop runtime and the shared build outputs required by CI.
