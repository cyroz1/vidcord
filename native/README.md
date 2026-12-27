# vidcord native desktop prototype

This branch keeps the 8.0 Tauri app and hosted editor intact. The standalone Rust
editor uses egui, winit and software rendering. It has no WebView, Node or browser
runtime. Both desktop apps compile the same [probe and encoder discovery](../src-tauri/src/ffmpeg.rs),
[compression jobs](../src-tauri/src/commands/compression.rs) and GPU detection code.
The native shell replaces Tauri command dispatch, asset scopes and progress events
with [local calls and a channel](src/events.rs). Settings live separately in
`vidcord-native/settings.json` under the OS configuration directory.

**The prototype is substantially lighter at idle.** The 24-second sample finished
in about one second on both frontends. Tauri still had lower playback CPU and
faster seeks to new positions. See [the measurements and reproduction steps](BENCHMARKS.md).

## Run

Use stable Rust and put system FFmpeg and FFprobe on PATH. Install FFplay for
preview sound. WebP needs an FFmpeg build with `libwebp_anim`. The macOS CI job uses
Homebrew's `ffmpeg-full`. On Ubuntu use the native dependencies from
[the workflow](../.github/workflows/native.yml), including libxkbcommon-x11 on X11.

From the repository root, run

```sh
cargo run --release --locked --manifest-path native/Cargo.toml
cargo run --release --locked --manifest-path native/Cargo.toml -- "/path/to/clip.mp4"
```

The [native workflow](https://github.com/cyroz1/vidcord/actions/workflows/native.yml?query=branch%3Anative-rust)
builds standalone executables for the three runner operating systems.
These are unsigned evaluation binaries. The regular installer and update channel
continue to use Tauri.

## What works

- Drop files or folders, browse, paste file paths, choose the latest recording in
  Videos, or pass paths on the command line.
- Compress to one of five size targets. Advanced accepts custom bitrate targets
  through size and duration, resolution, crop, frame rate, encoder, audio track
  selection, merge and normalization.
- Trim without re-encoding, including keyframe discovery, outward snapping, a
  fit-to-target offer and the existing container fallback. Export GIF or WebP.
- Reorder a batch by dragging rows or using arrows. Select a row for start/end
  trims. Monitor progress, cancel and retry failed items.
- Click the preview to play or pause. Drag the preview or timeline to seek. Use
  **I** and **O** for cut points, **Space** for playback, **,** and **.** for
  frame steps. Right-click to copy or save a full-resolution PNG. The timeline
  menu includes snap intervals, zoom and audio. Use the loop button for repeats.
- Choose Downloads, the source folder, a custom directory or a save dialog after
  encoding. Copy outputs, show the folder or do nothing. Enable close after
  success, save named presets and restore settings across launches.

## Side-by-side Windows screenshots

The reference is the 8.0 WebView client. The native column shows the running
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

## Remaining differences

- The layout follows the 8.0 controls. Fonts, icons, gradients, popups and
  disabled-state styling differ. Short displays scale the native surface as a
  unit. Tauri reflows individual controls. Only Windows screenshots were
  compared. The native focus order, screen-reader support and monitor changes
  need a separate accessibility and scaling pass.
- [Preview](src/preview.rs) requests bounded RGBA frames from system FFmpeg.
  The player uses elapsed time and nominal FPS, capped at 60. FFplay audio runs
  independently. Audio synchronization, variable-frame-rate stepping, reverse
  shuttle and color management do not have HTML-player parity. J jumps back
  one second. K pauses and L resumes. There is no hardware preview guarantee.
- The native queue scrolls instead of paging. Import probes are sequential,
  and folder scans lack the Tauri progress and partial-result summary.
  Clipboard import supports file lists. Binary clipboard staging, platform
  clipboard persistence after exit and selecting an individual file in the
  OS file manager are incomplete.
- Presets use an independent schema. Native settings save on normal exit.
  Feedback opens email. The update client, installer flows, OS associations,
  single-instance forwarding, notifications, taskbar/Dock progress, in-app
  report collection and FFmpeg installer are still Tauri-only. Do not treat
  this as a drop-in production replacement.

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

The layout test renders each mode at the Windows reference scale, compares controls
against the Tauri captures and checks the enabled export button separately. It
excludes the video area and permits up to 12% of compared pixels to differ by
more than 40 intensity levels in any RGB channel. This is a regression check,
not pixel-perfect certification.
