# vidcord 8.0 architecture

The desktop editor runs from [native/src/main.rs](../native/src/main.rs). See the [native guide](../native/README.md) for the decoder, GPU export paths, controls and verification.

- [app.rs](../native/src/app.rs) owns editor state and job lifetimes. [ui.rs](../native/src/ui.rs) renders the window.
- [media.rs](../native/src/media.rs) handles import, export preparation and output publication. [compression.rs](../native/src/commands/compression.rs) owns FFmpeg processes, output reservations, cancellation and retries.
- [preview.rs](../native/src/preview.rs) manages the frame cache and portable decoder. [mf.rs](../native/src/preview/mf.rs) handles Windows hardware decoding.
- [updates.rs](../native/src/commands/updates.rs) verifies release assets. [package-native.mjs](../scripts/package-native.mjs) stages the release executable for the Windows and Mac installer templates. Linux uses [package-linux.sh](../scripts/package-linux.sh).
- [WebApp.tsx](../src/web/WebApp.tsx) and [WebEditor.tsx](../src/web/WebEditor.tsx) run the independent hosted editor. [ffmpegEngine.ts](../src/web/ffmpegEngine.ts) owns the browser worker and WebAssembly filesystem.
- [build.yml](../.github/workflows/build.yml) runs release checks and packaging. Publication requires a release tag.

## From import to export

The desktop frontend is entirely native Rust. winit handles window events and egui renders the interface without a WebView. A software renderer presents the
controls. [desktop.rs](../native/src/desktop.rs) handles OS integration and
instance forwarding. The editor accepts files from the OS, a file picker or
drag and drop. [events.rs](../native/src/events.rs) passes worker results to
the editor. Keep subprocess waits and directory traversal off the UI thread.

The preview worker owns decoder state. A cached frame can appear during a
drag while the exact seek completes. Timestamp-based stepping accounts for
variable frame rates. Preview audio uses CPAL and the default output device.
[Clip::video_seek](../native/src/media.rs) aligns FFmpeg preview, snapshots
and re-encoded cuts to the stream time base. Lossless cuts stay on keyframes.
The export job reads the original file, never a reduced preview frame.
Preserve job ownership during cancellation and target-size retries. Output
reservations protect existing files. Batch planning groups case variants on
Windows and macOS. Exclusive creation retries filename collisions on every
filesystem. The scanner follows linked files but skips directory links. Publication from a temporary destination
requires an explicit save target.

## Upgrades

[Preferences](../native/src/app.rs) checks for an existing native profile
before reading the 7.9 file. [services.rs](../native/src/services.rs) maps
compatible settings and presets, including the shared encoder cache.
[Integration](../native/src/integration.rs) refreshes owned AppImage launchers.
The [upgrade guide](UPGRADING.md) describes installation paths and the
[signing guide](RELEASE_SIGNING.md) covers updater validation and CI fixtures.

## Verification

Run the [quality gates](../CONTRIBUTING.md#quality-gates), then use the
[native test instructions](../native/README.md) and [browser scenarios](../scripts/e2e/README.md).
CI checks every installer against 7.9 and verifies the complete set of
release filenames and AppImage indexes before signing.

For the previous desktop architecture see the [7.9 source guide](https://github.com/cyroz1/vidcord/blob/v7.9/docs/ARCHITECTURE.md).
