# vidcord native desktop 8.1

The entire desktop frontend runs in Rust. winit handles the window and input,
egui draws the controls, and a software renderer presents the interface.
System FFmpeg and FFprobe handle media work alongside platform decoders.
The independent React browser editor lives in `src/web`. Settings live in
`vidcord-native/settings.json` under the OS configuration directory.

See the [upgrade guide](../docs/UPGRADING.md) for 7.9 settings and the
[benchmark notes](BENCHMARKS.md) for measurements by build and hardware.

## Run

Use stable Rust and put system FFmpeg and FFprobe on PATH. WebP needs an FFmpeg build with `libwebp_anim`. The macOS CI job uses
Homebrew's `ffmpeg-full`. On Ubuntu use the native dependencies from
[the workflow](../.github/workflows/native.yml), including libxkbcommon-x11 on X11 and the Fontconfig and FreeType development packages for Wayland title bars.

From the repository root, run

```sh
cargo run --release --locked --manifest-path native/Cargo.toml
cargo run --release --locked --manifest-path native/Cargo.toml -- "/path/to/clip.mp4"
```

The [multi-platform workflow](https://github.com/cyroz1/vidcord/actions/workflows/build.yml?query=branch%3A8.1)
runs native checks and builds the release packages on app changes to
`8.1`. Download the file for your platform directly from the run.
Artifacts are retained for seven days.

- Windows x64 and ARM64 use the per-user one-click setup executable.
- Linux x86-64 and ARM64 each have an AppImage, DEB, RPM and Arch
  `.pkg.tar.zst`. The `.AppImage.zsync` file is update metadata. Make the
  AppImage executable before running it.
- macOS uses one universal DMG. Open it and drag vidcord to Applications.
  CI mounts the image and checks both architectures, the ad-hoc signature
  and the Applications link. The build is not notarized.

Branch builds do not sign updater artifacts, publish releases or update
package repositories.

## What works

- Drop files or folders, browse, paste file paths, choose the latest recording in
  Videos, or pass paths on the command line. Another launch forwards files
  to the running editor. A local-only socket authenticates requests using a
  random key from the per-user configuration directory. Folder imports show
  scan counts and incomplete results. Up to three probes run concurrently.
- Compress to one of five size targets. Advanced accepts custom bitrate targets
  through size and duration, resolution, crop, frame rate, encoder, audio track
  selection, merge and normalization.
- Trim without re-encoding, including keyframe discovery, outward snapping, a
  fit-to-target offer and the existing container fallback. Export GIF or WebP.
- Reorder a batch by dragging rows or using arrows. Start and end trims apply
  across the queue, scaling proportionally to retain at least one second on
  clips that long. Retry one failed or cancelled item, retry all unsuccessful
  items, or run the whole queue again. Hover over an item to see its path and
  result. Ask when done uses one folder prompt and preserves existing files.
- Preview audio uses the first selected track. For BT.2020 non-constant
  luminance sources tagged PQ or HLG, preview and PNG snapshots use the
  export tone mapper when FFmpeg provides both zscale and tonemap.
- Use About > FFmpeg setup to check both tools again after installation.
  On Windows, select a trusted installation folder to recover missing tools.
- Click the preview to play or pause. Drag the preview or timeline to seek. Use
  **I** and **O** for cut points, **Space** for playback, **,** and **.** for
  previous and next frame steps. **J** and **K** go to In and Out. **[** and **]** extend
  the range, **Shift + Left/Right** adjusts the active handle, and **R** or
  **U** resets the trim. Right-click to copy or save a full-resolution PNG. The timeline
  menu includes snapping, clock labels and zoom up to 100×. Use the wheel
  to pan and Ctrl/Cmd + wheel to zoom around the selection. Advanced and
  Lossless Trim accept seconds, minutes:seconds or hours:minutes:seconds.
  Use the loop button for repeats.
- Choose Downloads, the source folder, a custom directory or a save dialog after
  encoding. Copy outputs, show the folder or do nothing. Enable close after
  success, save named presets and restore settings across launches.
- On the first run without a native preferences file the editor reads compatible
  7.9 settings and presets. Native changes are debounced and flushed on exit.
- Click the version to check official releases, run system FFmpeg setup, list
  encoders or register the current executable with Open With on Windows and
  Linux. Registration is optional and leaves the default player unchanged.
  The envelope opens the feedback form. Reports include recent log lines,
  and submission requires an explicit click.
- The editor sends background notifications and shows progress on the Windows
  taskbar, macOS Dock and compatible Linux launchers. Binary video paste accepts up to 512 MiB. On Linux, install
  wl-paste for Wayland or xclip for X11. Reveal selects batch outputs together. Linux file copies use a separate clipboard-owner process.

## GPU export

The native editor requests matching hardware surfaces for 8-bit NV12 or
YUV 4:2:0 input with even dimensions and a compatible hardware encoder.
FFmpeg uses AMF with vpp_amf, CUDA with scale_cuda, QSV with scale_qsv or
VAAPI with scale_vaapi. Original-size exports omit the scaler. Cropping,
frame-rate conversion, color normalization and animation keep their existing
filter paths. A failed device graph retries with software decoding and the
same encoder before normal fallback. Set VIDCORD_SOFTWARE_EXPORT=1 to disable
these new graphs. Audio, muxing and the preview UI still use the CPU.
Windows enumerates physical adapters through DXGI and falls back to WMI
when that list is incomplete. On Macs with hardware AV1 decoding, compatible
8-bit AV1 exports to VideoToolbox use the hardware decoder and the existing
software scaler. Scaled SDR AV1 clips of at least 1080p, 8 Mbps and one second
can also use VideoToolbox decoding with libx264. The CPU encoder and rate
control remain unchanged. AMF and VideoToolbox have been tested on physical hardware.

## Preview

A pause retains the playback session for up to 30 seconds. Audio callbacks
output silence without consuming samples, and the video clock excludes paused
time. Seeking, switching clips or exporting retires the session. Resume after
a track or trim-end change starts a new session.

Playback follows source timestamps. Up to 60 fps, millisecond rounding
does not discard frames. Above 60 fps, the decoder selects one sample per
60 Hz interval before conversion. If painting falls behind, the next paint
takes the newest frame due on the playback clock. Exact seeks, trim releases
and frame steps bypass this playback queue.

During an uncached drag, the active seek can finish while the editor keeps
only the latest pending pointer position. A cached hit can preempt the seek.
When a decoder supplies an interim frame, a pending drag at least 750 ms
away in the clip can take over before the old seek finishes.
Releasing the pointer supersedes queued movement and resolves the final frame.

The [Windows worker](src/preview/mf.rs) opens a Media Foundation source reader
with a D3D11 device manager. For eligible single-file imports, device creation
overlaps probing. It verifies DXGI surfaces, handles padded NV12 rows, uses
sample timestamps for playback and keeps the reader alive across seeks. Short
forward movements continue decoding the current group of pictures. The editor
reads back pixels and converts them at preview resolution on the CPU.
On Radeon adapters it keeps at most one spare decoder and only parks
positions with useful decoding work on both sides.

On Windows, launching with one local MP4, MOV or M4V can also start a
one-frame FFmpeg decode alongside Media Foundation when at least 2 GiB
of RAM is available. The editor can show this interim image for a
zero-start, limited-range 8-bit H.264 clip up to 3840 × 2160 with matching
display geometry. Tagged clips wait for the reader's color matrix.
The hardware frame replaces the hint and owns the exact cache entry.
To check opening pixels, set `VIDCORD_GPU_FIXTURE` to an eligible clip
and run the ignored `startup_hint_matches_hardware_pixels` test.

The [portable path](src/preview.rs) handles unavailable devices and unsupported
sources. macOS and Linux ask FFmpeg to select hardware automatically for
playback and forward scrubs. A forward drag can reuse its rawvideo pipe until
750 ms of inactivity. On an out-point release or fine backward movement,
FFmpeg can retain up to 20 earlier frames from the same seek in the existing
24-frame history. This requires a constant-rate, zero-start SDR recording
with unambiguous frame keys. The decoder checks consecutive presentation
timestamps and the target frame before publishing any pixels. A mismatch
retries with a single accurate seek.
Set `VIDCORD_SOFTWARE_PREVIEW=1` before launch to disable accelerated preview.
This leaves export encoder selection unchanged.

For uncached random jumps in SDR H.264, HEVC, VP9 and AV1 clips, the
[standby worker](src/preview/standby.rs) can start one FFmpeg process
before the next target is known. It waits up to 15 seconds for a timestamp
through standard input. It opens the video only after receiving the time.
The worker uses the same input seek, stream selection and scaling as an
ordinary single-frame request. If it is unavailable, the regular path
runs immediately. A failed standby request retries with ordinary `-ss`
and disables standby for that clip. High-resolution HEVC seeks now use
automatic thread selection, as H.264 seeks already do.

On systems with at least six available CPU threads, AV1 random seeks can
use a deeper dav1d decode queue. The cap is 24 frames for 8-bit 4:2:0 up
to 1080p, 12 for other inputs up to 1440p and eight above that. The queue
applies to the standby worker only. FFmpeg builds without this option
fall back to the ordinary seek path.

For constant-rate VP9 at up to 60 fps, the portable worker accepts a zero
start time or up to 10 ms of audio pre-roll. It can retain up to two
decoder positions for ten seconds on 8-bit
4:2:0 inputs up to 1080p, or one on other inputs up to 1440p. Above that
size it retains none. A bounded FFprobe packet scan estimates whether
continuing from an earlier position in the same GOP will save work.
FFmpeg reports the presentation timestamp of every candidate frame.
The worker advances until it reaches the requested stream tick, without
estimating frame counts from nominal fps. Playback, changing sources or
finishing the preview cache releases the retained positions.

The [portable preview cache](src/preview/proxy.rs) builds independent JPEG
frames in RAM on macOS and Linux, and on Windows when Media Foundation
is unavailable or fails. It accepts H.264, HEVC, VP9 and AV1 clips with at
least 1920 × 1080 pixels, constant rates from 1 to 60 fps and up to 2,400
frames. Clips needing HDR tone mapping use the direct decoder. The cache
stops at 96 MiB and serves only verified timestamps. Missing frames and
older FFmpeg versions without mux statistics use direct seeks. A failed
hardware start gets one CPU retry. Software preview mode skips the hardware
attempt. Snapshots and exports always use the original file.

Both paths cache up to 24 preview frames, including samples from playback,
with at most one queued frame per request. Replacing a clip clears the cache.
Windows hardware preview can show a coarse frame up to 4.25 seconds
before a distant target and refine it as the decoder advances. The overlay
shows the interim frame's time. Only final images enter the exact frame cache.
For clips up to 30 seconds the same Windows reader can index exact preview
frames and up to 128 thumbnails. It starts after 100 ms idle, yields to
foreground requests and has a four-second total scan budget between sample
reads. It can also reuse samples decoded on the way to a requested frame.
The index uses consecutive presentation timestamps and stores the same
display-sized YUV samples as direct decoding. A gap triggers a real seek.
The cache uses a delete-on-close temporary file capped at 768 MiB per active
reader. Below 3 GiB free on the temp volume it falls back to thumbnails.
Longer clips collect thumbnails during playback and scrubbing without an
import scan. Windows keeps up to 32 recent preroll frames for backward steps.
The hardware reader uses the decoded video range for live frames, cached
frames and thumbnails. If full-range input would be treated as limited,
the editor falls back to FFmpeg.
Release preserves a matching in-flight seek or requests the final position.
Full-resolution PNG capture and exports always read the source video.
For ordinary cuts, the start is inclusive and the end is exclusive. FFmpeg
seeks use the video stream time base so coarse timestamps in OBS recordings
do not select the preceding frame. Lossless Trim still uses keyframe boundaries.

## Launch to saved video benchmark

Use a local, constant-frame-rate MP4 with one landscape video stream and audio.
The benchmark opens a new process, waits for the first successfully presented
preview and starts a 20 MB compression immediately. It bypasses the optional
lossless offer and disables clipboard and reveal actions. Each run checks the
saved file with FFprobe, then deletes the temporary output.

```sh
cargo build --manifest-path native/Cargo.toml --release --locked --features e2e
VIDCORD_BENCH_ENCODER=libx264 python3 native/bench.py --flow native/target/release/vidcord-native /path/to/clip.mp4
```

Times start just before process creation. A new process can still use the OS
file cache. Compare repeated runs on the same machine with the same encoder.
Set `VIDCORD_BENCH_TRIM=15.5,19.6` for a frame-aligned selection in seconds
and `VIDCORD_BENCH_NORMALIZE=1` for peak normalization.
Omit `VIDCORD_BENCH_ENCODER` to test automatic encoder selection. For renderer
timings independent of decoding, see the [software renderer benchmark](renderer/README.md).

## Desktop screenshots

The macOS native CI job uploads `macos-window-captures` for seven days.
It checks a PNG for each mode and the empty window in both themes.
The capture driver runs only in the macOS e2e build. To reproduce on macOS,
run `cargo build --release --locked --features e2e` and then
`bash capture/windows.sh` from `native/`. Images go to `target/captures/`.
The helper brings the windows forward and moves the pointer.


These macOS captures show the five modes in the native 8.0 editor.

| Compress | Advanced |
| :---: | :---: |
| <picture><source media="(prefers-color-scheme: light)" srcset="../site/marketing-assets/window-light-574.webp"><img src="../site/marketing-assets/window.png" alt="vidcord 8.0 Compress with a 20 MB target, video preview and trim handles"></picture> | <picture><source media="(prefers-color-scheme: light)" srcset="../site/marketing-assets/advancedmode-light-574.webp"><img src="../site/marketing-assets/advancedmode.png" alt="vidcord 8.0 Advanced with custom size, resolution and encoder settings"></picture> |

| Lossless Trim | GIF | Batch |
| :---: | :---: | :---: |
| <picture><source media="(prefers-color-scheme: light)" srcset="../site/marketing-assets/losslesstrim-light-574.webp"><img src="../site/marketing-assets/losslesstrim.png" alt="vidcord 8.0 Lossless Trim with a keyframe-aligned selection and the Keep audio control"></picture> | <picture><source media="(prefers-color-scheme: light)" srcset="../site/marketing-assets/gifmode-light-574.webp"><img src="../site/marketing-assets/gifmode.png" alt="vidcord 8.0 GIF export with a 5 MB target and 15 fps selected"></picture> | <picture><source media="(prefers-color-scheme: light)" srcset="../site/marketing-assets/batchmode-light-574.webp"><img src="../site/marketing-assets/batchmode.png" alt="vidcord 8.0 Batch with three queued videos, ordering controls and shared trim offsets"></picture> |

<details>
<summary>Historical Windows layout references for regression tests</summary>


The layout regression test uses the earlier WebView prototype as a reference. The native column shows the running
Rust window. Both use Windows dark mode at 125% scaling with a generated FFmpeg
test clip. Captures exclude OS decorations. Open an image to compare at full
size. The Compress clients are both 578 × 869 physical pixels. The native
single-file modes share a fixed height so switching tabs keeps the preview
and timeline still. The native batch client is five pixels shorter than the
reference. The empty window differs by one pixel. Fields have a common height
and horizontal inset, with eight design units between adjacent controls.
The software layout tests cover 100%, 125%, 150% and 200% scale factors.

| Tauri 8.0                                                    | Rust                                                         |
| ------------------------------------------------------------ | ------------------------------------------------------------ |
| ![Compress in Tauri](screenshots/tauri-compress.png)         | ![Compress in Rust](screenshots/native-compress.png)         |
| ![Advanced in Tauri](screenshots/tauri-advanced.png)         | ![Advanced in Rust](screenshots/native-advanced.png)         |
| ![LosslessTrim in Tauri](screenshots/tauri-losslesstrim.png) | ![LosslessTrim in Rust](screenshots/native-losslesstrim.png) |
| ![GIF in Tauri](screenshots/tauri-gif.png)                   | ![GIF in Rust](screenshots/native-gif.png)                   |
| ![Batch in Tauri](screenshots/tauri-batch.png)               | ![Batch in Rust](screenshots/native-batch.png)               |
| ![Empty in Tauri](screenshots/tauri-empty.png)               | ![Empty in Rust](screenshots/native-empty.png)               |

</details>

## Runtime behavior and hardware checks

- The flat controls retain native styling. The software window uses AccessKit
  for assistive technology. Short monitors shrink the preview before reducing
  the overall scale. Windows uses the current monitor's work area.
- The audio callback supplies a latency-adjusted clock for both D3D11 and
  software playback. Silent clips and systems without audio output use a
  monotonic clock. FFmpeg supplies PCM to the default device through CPAL.
  Linux builds require the ALSA development package.
- Frame stepping reads a bounded window of packet presentation timestamps
  with FFprobe and sorts them into presentation order. When timestamps are
  unavailable, stepping falls back to the source frame rate. Playback caps
  display updates at 60 fps. Persistent D3D11 decoding targets eligible
  Windows 8-bit 4:2:0 clips.
- Device latency, assistive technology, mixed-DPI monitor transitions and
  display-specific HDR behavior still need hardware-specific verification.
- The editor checks for official releases after eight seconds at startup, with a six-hour cooldown and per-version dismissal. The 7.9 update channel and signature checks are retained. On first launch the editor imports compatible settings and presets into its own file, leaving the original intact.
- The queue and dialogs use native widgets and differ visually from the React
  controls. OS permission prompts,
  notification activation, clipboard retention, Finder and Open With behavior
  require interactive verification on each desktop.

## Verify

```sh
cd native
cargo fmt --check
cargo clippy --release --locked --features e2e --all-targets -- -D warnings
cargo test --release --locked --features e2e
cargo test --release --locked --features e2e native_round_trip -- --ignored --nocapture
```

The last test generates real media, drives the egui controls with pointer events,
checks playback, superseded seeks and PNG dimensions, and probes outputs for
all five modes including animated WebP. The Linux workflow also launches a
real window under Xvfb. The e2e build bypasses user profiles. Use a normal
release build to evaluate settings persistence.

The layout test compares rendered foreground placement with 8.0 and colors
with the native flat-theme captures. It excludes video and checks the export
button separately. Windows also checks visible text centers at four DPI settings.
