# vidcord - Free Discord Video Compressor for Web, Windows, macOS, and Linux

> **8.0 release candidate**
> [Read the 8.0 release notes](CHANGELOG.md#v80), [compare performance](native/BENCHMARKS.md)
> or [upgrade from 7.9](docs/UPGRADING.md). Public downloads point to the
> latest stable release until 8.0 is published.

<p>
  <img src="site/marketing-assets/icon.png" height="64" alt="vidcord app icon">
</p>

**vidcord** is a free, open-source **Discord video compressor** with a native
desktop app and a quick browser demo for no-install or mobile use when you are
in a pinch. Open [vidcord.app](https://vidcord.app/) to see the desktop workflow
first and download the Windows, macOS, or Linux app for faster system encoding,
GPU encoders, native folders, Open With, notifications, and the complete desktop
workflow. The browser demo is linked under the download button for a quick local
export from a phone, tablet, or desktop browser.

The browser demo processes selected videos locally with FFmpeg WebAssembly:
choose a **20 MB, 50 MB, 100 MB, 500 MB, or 1 GB** target, trim the clip, or choose
**Lossless Trim** to cut on source keyframes without re-encoding. Finished files
download through the browser; selected videos never leave the device. It is a
lighter fallback for quick jobs: inputs must be readable by the browser and
are limited to **512 MB per file**, and speed depends on the device, browser,
available memory, and source format. GIF Mode creates animated `.gif` or `.webp` exports
with **5 MB**, **10 MB**, or **20 MB** size targets.

Select multiple videos through the browser's file picker or drag-and-drop to
enter browser **Batch mode** automatically. The browser queue applies the same
standard Compress profile to each full-duration video and downloads each MP4.
Reorder the queue with drag-and-drop or arrow controls, and retry failed or
cancelled files without rerunning completed downloads.
The desktop app additionally supports folder imports from drag-and-drop, the
folder picker, and file-manager context menus, plus Open With, command-line file
arguments, second-instance forwarding, shared batch trims, native output
handling, and native parallel workers. You can also paste a video from the
clipboard (Ctrl+V / Cmd+V or the Paste Video button). Copied files open in
place. Videos pasted as raw clipboard data can be up to 512 MiB. For these videos,
Clip folder saves to Downloads because there is no original folder.
**Latest Recording** finds the most recently modified supported video in
your system video folder and its subfolders. Folder scans stop at 100,000
items and warn if incomplete. They accept linked video files, skip linked
directories, and report unreadable items and unsupported files separately.

The native desktop app imports **MP4, MOV, MKV, AVI, WebM, FLV, and WMV**;
codec support within those containers depends on your system [FFmpeg](https://ffmpeg.org) install. It
adds hardware-accelerated encoding (NVIDIA NVENC, AMD AMF, Intel Quick Sync,
Linux VAAPI, Apple VideoToolbox), automatic bitrate calculation, strict output
size checks, output FPS controls, and platform-native installers. Both editions
process videos locally; neither requires an account and vidcord collects no
automatic usage telemetry. User-submitted feedback goes to the developer. The
desktop app uses Rust and egui. The browser editor uses React and FFmpeg WebAssembly.

<p>
  <img alt="Platforms"    src="https://img.shields.io/badge/platforms-windows%20%7C%20macos%20%7C%20linux-3b82f6">
  <img alt="Architectures" src="https://img.shields.io/badge/arch-x86__64%20%7C%20aarch64-1f6feb">
  <img alt="Version"      src="https://img.shields.io/github/v/release/cyroz1/vidcord?display_name=tag&sort=semver">
  <img alt="Downloads"    src="https://img.shields.io/github/downloads/cyroz1/vidcord/total">
  <img alt="Build"        src="https://img.shields.io/github/actions/workflow/status/cyroz1/vidcord/build.yml?branch=main">
  <img alt="License"      src="https://img.shields.io/badge/license-MIT-blue">
</p>

## What changed in 8.0

Drag a trim handle to see the selection move immediately. The preview can
show a nearby cached frame during a drag and resolves the exact frame when
you release it. Short pauses keep the decoders ready for up to 30 seconds.

In [Windows tests on a 26-second OBS AV1 replay](native/BENCHMARKS.md),
the first backward trim adjustment took **2.9 ms**, down from **208 ms**
in an earlier 8.0 build. Opening the same replay and saving a 480p MP4
took **4.62 s**, down from **16.47 s**. These timings depend on the clip,
hardware and settings. For uncached jumps, the editor can start FFmpeg
while you choose a position. It also reuses recently decoded frames when
you move a cut backward on eligible recordings. For widely spaced keyframes,
the FFmpeg preview can decode AV1 frames in parallel and keep recent VP9
decoder positions ready for another jump.

## Upgrading from 7.9

8.0 replaces the desktop editor with a native Rust application. Finish exports
and quit vidcord before replacing it. Keep your existing FFmpeg installation.
You can use the same videos, output folders and saved presets.

| Current installation | How to upgrade in place |
| --- | --- |
| Windows | Open the matching x64 or ARM64 setup from the updater or download page. Click **Install** using the same Windows account. |
| macOS | Open the universal DMG, drag vidcord into the same Applications folder and choose **Replace**. Eject the disk image. |
| Linux repository | Run your usual APT, DNF or pacman upgrade after the repository offers 8.0. |
| Standalone DEB, RPM or Arch package | Download the same format and architecture and install it with the [original package manager](docs/LINUX_INSTALL.md#one-off-package-installation). The 7.9 updater can offer an AppImage, which would leave the installed package in place. |
| AppImage | Make the new file executable, replace the old file at the same path and launch it. Keep the old filename if a shortcut uses it. |

On the first launch without an existing native profile, vidcord imports
compatible preferences and named presets. It leaves your original settings
file intact. Check the version in the footer, open a familiar preset and try
a short export. If the app still shows 7.9, check the path of your pinned
shortcut or application launcher. See [upgrade troubleshooting](docs/UPGRADING.md).

![vidcord native desktop Compress mode with video preview, trim timeline, and Discord target controls](site/marketing-assets/window.png)

> **At a glance** — Native desktop app at [vidcord.app](https://vidcord.app/) ·
> Windows 10/11, macOS 11+, and Linux · x86_64 + aarch64 · Native installers ·
> Discord targets 20 / 50 / 100 / 500 MB / 1 GB · Hardware acceleration and OS
> integrations on desktop · Desktop requires system FFmpeg on `PATH` · Quick
> browser demo with no install, local FFmpeg WebAssembly, and browser
> downloads · MIT licensed.

---

## Contents

- [Why vidcord](#why-vidcord)
- [Best for](#best-for)
- [Features](#features)
- [Screenshots](#screenshots)
- [Download vidcord](#download-vidcord)
- [Browser edition](#browser-edition)
- [FFmpeg setup](#ffmpeg-setup-for-the-desktop-app)
- [Usage](#usage)
- [Keyboard shortcuts](#native-desktop-keyboard-shortcuts)
- [Hardware acceleration](#hardware-acceleration)
- [Building from source](#building-from-source)
- [Project layout](#project-layout)
- [Troubleshooting](#troubleshooting)
- [FAQ](#faq)
- [Contributors](#contributors)
- [Contributing](#contributing)
- [License](#license)
- [Acknowledgements](#acknowledgements)

---

## Why vidcord

Discord's current upload limits are 20 MB (free), 50 MB (Nitro Basic /
Boost Level 2), 100 MB (Boost Level 3), and 1 GB (Nitro). Both editions pick
a target bitrate for the clip length you want and verify the result against the
selected size limit. The browser edition keeps the input in the page and
downloads the export through the browser. The desktop app can choose from the
video encoders exposed by system FFmpeg, save to **Downloads** by default or
another native destination, copy the finished file to the system clipboard,
and retry oversized results with safer bitrates and CPU fallback.

- **Platform-native packaging.** Windows has a per-user installer. On macOS the DMG contains a universal app. Linux offers APT, RPM, pacman and AppImage builds.
- **Desktop-speed encoding.** The native app auto-detects hardware encoders:
  NVENC, AMF, QSV, VAAPI, and VideoToolbox.
- **Local video processing.** Selected videos stay on your device. No account is required, and
  vidcord collects no automatic usage telemetry. If you submit feedback, the report goes to the
  developer with diagnostics described in the form.

## Best for

| Need                                                    | How vidcord helps                                                                                                                                        |
| ------------------------------------------------------- | -------------------------------------------------------------------------------------------------------------------------------------------------------- |
| Compress a video for Discord free upload limits         | Use the 20 MB target, trim the clip, and remove audio if needed.                                                                                         |
| Compress large MP4, MOV, MKV, AVI, or WebM files        | The desktop app uses system FFmpeg; the browser edition accepts formats its browser can decode.                                                          |
| Compress several videos in one pass                     | Browser Batch applies shared settings to full-duration files with reorder/retry controls; desktop Batch adds trims, native workers, and output handling. |
| Preserve original video quality while trimming          | Use Lossless Trim for keyframe-aligned stream-copy output without re-encoding.                                                                           |
| Turn a video clip into a Discord GIF                    | Enable GIF Mode and choose the 5 MB, 10 MB, or 20 MB target.                                                                                             |
| Make a video fit Discord Nitro or boosted server limits | Pick the 50 MB, 100 MB, 500 MB, or 1 GB target without calculating bitrates by hand.                                                                     |
| Keep video compression private                          | Everything runs locally on your computer; no web upload step.                                                                                            |
| Need a quick no-install export, including on mobile     | Use the browser demo for local WebAssembly processing and browser downloads; it is best for browser-readable files up to 512 MB each.                    |
| Use GPU video encoding from a simple GUI                | vidcord auto-detects NVENC, AMF, QSV, VAAPI, and VideoToolbox encoders.                                                                                  |
| Cap output frame rate for smaller files                 | Leave FPS unchanged, or choose a lower output FPS when Discord size is tight.                                                                            |

## Features

- **Desktop settings presets** — the footer menu saves, restores and deletes
  named profiles. Each profile includes export settings, the destination,
  completion action and close-after-export preference. Changes are autosaved
  separately from the named copy.

- **Desktop Batch mode** — selecting two or more videos switches from the single-video
  workflows automatically. The queue probes and shows each file's resolution, frame rate, codec,
  bitrate, and duration, with per-file queued, encoding, completed, failed, or cancelled states.
  Batch uses standard Compress controls only, always writes MP4 output, and provides separate
  start-trim and end-trim seconds that default to `0`. Reorder items with drag-and-drop or the
  arrow buttons, remove queued items before export, or use **Clear queue** to remove all
  queued videos at once. Retry failed or cancelled items individually or together without rerunning
  completed outputs. Restoring a preset in Batch keeps the queue open and
  applies its shared settings. The same start and end offsets apply to each
  clip. For clips at least a second long, vidcord reduces the offsets
  proportionally if needed to keep one second. Shorter clips stay intact.
- **Desktop parallel batch encoding** — up to two videos encode concurrently by default. If the selected
  encoder reports a device, session, or resource-contention error, remaining work continues one
  video at a time. Individual probe or encode failures do not stop the queue, and aggregate
  progress and ETA cover the whole remaining batch rather than only the currently active item.
- **Desktop folder imports** — drop a folder, choose one or more folders with **Add Folder**, or
  choose **Import folder in vidcord** from a Windows folder menu, **Open With → vidcord** in Finder,
  or **Open With → vidcord** in a Linux file manager. Linux packages register
  video and folder associations at install; AppImage users can enable Open With in setup. vidcord scans subfolders up to a safety limit, shows scan progress,
  queues supported videos, reports skipped or unreadable items, and warns if results may be
  incomplete.
- **Five Discord target profiles** covering current Discord tiers:
  - 20 MB @ 480p — Discord free tier
  - 50 MB @ 720p — Nitro Basic / Boost Level 2
  - 100 MB @ 1080p — Boost Level 3 or
    [Clips Bypass](https://github.com/riolubruh/YABDP4Nitro?tab=readme-ov-file#clips)
  - 500 MB @ native — legacy Nitro limit
  - 1 GB @ native — Nitro
- **GIF Mode** — export an optimized animated GIF or WebP for a 5 MB, 10 MB, or 20 MB
  target at 15, 30, or Discord-safe maximum 50 FPS. Choose the output format in the GIF
  settings. Video-only encoder, audio,
  and unrelated video controls are hidden while GIF Mode is active; the aspect-ratio crop selector
  remains available because it still applies to animated image output. Higher frame rates trade
  spatial detail for motion, and oversized exports are retried at
  progressively lower visual complexity without changing the selected FPS.
- **Advanced mode** — custom target size (MB), output resolution, FPS, and audio
  normalization in both editions. The desktop app additionally accepts any
  FFmpeg video encoder name or lets you pick one from the encoder panel.
  Choose tracks in the audio mixer. The browser can list tracks exposed by
  its media APIs or a supported MP4 index. Desktop preview plays the first
  selected track. Browser preview depends on track-switching support. Leave target size empty to encode at
  the source bitrate without a file-size limit.
- **Aspect-ratio cropping** — available in Compress, Advanced, and GIF Mode;
  crop to 16:9, 1:1, 9:16, 4:3, 3:4, 4:5, or 5:4 before scaling. A preset
  matching the imported video's native display ratio is hidden automatically.
- **Smart audio output** — both editions can peak-normalize retained audio so its
  highest sample peak reaches `0 dB` with a fixed gain, or remove audio. The
  desktop app starts with the first source track, switches to a later track only
  when it is at least 20% larger by estimated data, and can retain multiple separate tracks
  in Advanced mode; each selected track is encoded at 128 kbps and included in
  the video bitrate budget. Both editions can instead merge the selected tracks
  into one mixed track, which reserves a single 128 kbps stream in the budget.
  Peak normalization adjusts each track before mixing. With or without normalization,
  vidcord averages the tracks to reduce clipping when loud sounds overlap. The final
  mix can therefore peak below 0 dB. Browser Advanced shows
  track choices when its media APIs expose them and otherwise keeps the first stream.
  Preview plays only the first selected track.
- **Frame snapshots** — right-click the preview to copy a frame or save a full-resolution PNG.
  Desktop snapshots preserve the pixel dimensions of the selected frame or crop for PNGs up to
  128 MiB, and follow the configured output destination, completion action, and separate close-app
  setting; browser snapshots download through the browser.
- **Output FPS controls** — standard mode can leave FPS unchanged or cap it
  at 24, 30, or 60 FPS. The desktop app hides choices at or above the FFprobe
  frame rate when they would be redundant. The browser applies the same
  filtering when its metadata includes the source rate; when that rate is
  unavailable, it shows all standard choices and applies the selected rate.
  Advanced mode accepts a custom FPS value, or an empty field shown as Off
  for no change.
- **Desktop completion actions** — copy the finished output file to the system
  clipboard by default, with an automatic reveal fallback; show it in
  Explorer/Finder; or do nothing. A separate setting can close the app after a
  successful export.
- **Desktop trim timeline** with fine-grained handles, draggable playhead, snap
  controls, zoom, pan, undo/redo, and optional looped playback. The browser
  editor keeps handles, a playhead, history, loop playback, snap intervals,
  zoom, and pan in its lighter timeline.
- **Lossless Trim** — use the dedicated copy-mode tab beside Advanced to
  preserve source streams with a fast keyframe-aligned stream copy. Both
  editions discover source keyframes locally, and both can remove all audio
  tracks without re-encoding the video. When a selected segment is
  estimated to fit a chosen size target at the source bitrate, the desktop app
  offers this mode with a keyframe-precision warning. Boundaries snap outward
  to source keyframes; the desktop app prefers an MP4 stream-copy output, then
  the validated source container, and falls back to normal compression when
  neither is compatible.
- **Desktop video preview** uses a persistent hardware decoder on eligible Windows inputs and system FFmpeg for other clips. On all desktop platforms, eligible short, high-resolution H.264, HEVC, VP9 and AV1 clips can cache preview frames in the background for faster seeking. Preview audio uses the default audio device. Snapshots read the original file.
- **Desktop hardware acceleration**, auto-detected at startup:
  - NVIDIA NVENC (`h264_nvenc`, `hevc_nvenc`)
  - AMD AMF (`h264_amf`, `hevc_amf`)
  - Intel Quick Sync (`h264_qsv`, `hevc_qsv`)
  - Linux VAAPI (`h264_vaapi`, `hevc_vaapi`)
  - macOS VideoToolbox (`h264_videotoolbox`, `hevc_videotoolbox`)
- **Desktop ways to open videos:** drag-and-drop videos or folders onto the
  window, use **Browse File** or **Add Folder**, choose vidcord from the folder
  context menu, pass command-line file arguments, or launch a second instance.
  macOS uses Finder's **Open With** menu; Linux packages register video and
  folder associations at install, and AppImages refresh existing vidcord entries on launch. Selecting one video preserves the normal workflow;
  multiple videos activate Batch mode.
- **Source details at import** — the desktop app shows resolution, frame rate,
  codec, average bitrate, and duration from FFprobe. The browser shows the
  dimensions, container information, file-size-based bitrate estimate, and
  duration available from browser media metadata; exact codec and track details
  depend on the browser.
- **Desktop window fitted to your display** — Compress uses its familiar scrollable layout,
  while other modes size themselves to their controls and can switch to a side-by-side layout
  on shorter screens. Long Batch queues, audio-track lists, and encoder lists scroll in place.
- **System-matched macOS chrome** — the native title bar follows macOS Light
  and Dark appearances together with the app surface.
- **Remove audio in re-encoded modes** — strip the audio track to reclaim space.
- **Strict size checks with bounded retries** — finished files are measured
  against the selected target. Long target-size video exports use a short sample
  to improve the initial bitrate estimate. When an output is well below its size
  limit, bounded refinement passes can use more of the available size while
  preserving the best in-range result if a later pass fails. Target-size encodes
  apply encoder-specific peak-rate bounds and bounded measured-bitrate correction.
  Hardware output can fall back to CPU; if no attempt fits, vidcord reports the
  smallest result.
- **Real-time desktop progress** with ETA, current attempt number, encoder, and
  bitrate parsed from FFmpeg's stderr. Browser exports show in-page progress and
  ETA; Batch progress is aggregated across the applicable queue.
- **OS taskbar & dock progress integration** — reflects encoding progress directly on your OS taskbar or dock icon (macOS Dock, Windows Taskbar button, Linux Unity launcher bar) so you can track encoding while unfocused.
- **Native system notifications** — mirrors every in-app banner and error in order as
  a matching OS notification while vidcord is unfocused on Windows, macOS, and Linux;
  clicking a notification restores and focuses the app.
- **Race-safe cancellation** — cancelling keeps the job owned until FFmpeg
  exits, prevents another encode from starting early, removes partial output,
  terminates active batch children, and skips queued batch items.
- **Desktop collision-safe auto-named output** — direct destination modes atomically
  reserve `name-vidcord.mp4` before encoding and bump `-1`, `-2`, … if needed,
  even if another file appears at the intended path just before compression starts.
  Batch allocation reserves one unique MP4 path per input.
- **Desktop flexible output location** — save to Downloads, beside the imported clip,
  to a remembered custom folder, or choose a filename after compression finishes.
  For a batch using Ask when done, successful outputs are staged until one
  destination folder is chosen and then published together.
- **Verified desktop updates** — Windows, macOS, AppImages, and Linux installs without a
  configured vidcord package repository use GitHub update checks, which run
  after startup settles and no more than once every six hours. After approval,
  vidcord streams the matching installer to Downloads, validates its size and
  completeness, compares the bytes with GitHub's SHA-256 digest, verifies the
  independent Ed25519 release signature, and chooses an unused filename. Windows/macOS
  open the installer; Linux reveals the matching package or executable AppImage.
  Installed Linux packages use APT, DNF, or pacman when the vidcord repository is configured.
- **Desktop automated FFmpeg setup assistance** — Windows installers offer `winget`,
  and first launch prompts to install through the platform package manager.
  No FFmpeg binaries are bundled with vidcord.
- **Support vidcord** — a heart icon in the desktop app footer and a Support section
  on the website (with a matching top-nav link) point at
  [GitHub Sponsors](https://github.com/sponsors/cyroz1).
- **Cross-platform installers:** Windows NSIS (x86_64 + aarch64), macOS
  universal `.dmg`, Linux `.deb`, `.rpm`, and pacman packages (x86_64 + aarch64), and
  `.AppImage` downloads for both Linux architectures.

### Desktop input formats

The desktop import allowlist is MP4, MOV, MKV, AVI, WebM, FLV, and WMV.
Codec support within those containers depends on the installed FFmpeg build. Standard and Advanced mode output is
`.mp4` — H.264 (AVC) by default or H.265 (HEVC) if you pick an `hevc_*`
encoder. Lossless Trim prefers `.mp4` and can use the validated source video
extension when the source container is the compatible stream-copy choice. GIF
Mode creates an animated `.gif` or `.webp`, according to the selected output format.

Browser preview depends on the browser’s playback support. Re-encoding also
requires a decoder in the bundled FFmpeg WebAssembly build. AV1 can be previewed
where the browser supports it. Use the desktop app with an AV1-capable FFmpeg
build to re-encode it. The browser editor recognizes common video extensions including MP4, MOV, MKV, AVI, WebM, FLV, WMV, M4V, MPEG,
MPG, and OGV, but a browser may reject a container or codec that the desktop
FFmpeg build can read.

## Browser edition

Use the hosted [browser editor](https://vidcord.app/#web-editor) when you are
in a pinch and need a quick local export without installing the desktop app.
It is suitable for a phone, tablet, or desktop browser when the input is
browser-readable. The site leads with the desktop app and links this demo
directly under the primary download button. The editor renders before
requesting FFmpeg compiled to WebAssembly. After import metadata is ready, it
warms the encoder; export and Lossless Trim discovery also load it when needed. Selected files
stay in the browser, and videos and PNG frame snapshots use normal browser
downloads. Single Advanced, Lossless Trim, and GIF/WebP exports also attempt a
browser clipboard write for outputs up to 8 MiB when supported, with a two-second
deadline. This is automatic best-effort copying; there is no native completion-action
setting. Compress and Batch use downloads only.

The browser editor includes Compress, Advanced, Lossless Trim, GIF, single-file
trim and preview, crop, audio normalization, audio removal for re-encoded
exports, lossless audio removal, standard FPS controls, typed Advanced FPS up to 240, snapshots, and same-profile multi-file batches. In
Advanced mode, open the audio mixer to choose tracks, normalize volume or keep
tracks separate. Preview uses the first selected track when the browser allows
track switching. Otherwise it plays the browser default. Each
selected browser input is capped at 512 MB because FFmpeg WebAssembly processes
the file in browser memory. Browser Batch accepts up to 12 files and applies
one standard Compress profile to each file at full duration, reports per-file
progress and aggregate ETA, continues after individual failures, and supports
queue reordering, removal, and retrying failed or cancelled files without
rerunning completed downloads. Cancellation also stops encoder loading and
metadata reads. It does not expose per-file batch trim fields or a batch preview
timeline. After metadata is ready, the editor warms the local encoder and shows
encoder-load and export-stage progress. During encoding, the editor shows
processed time, frame count, speed, and output size when FFmpeg reports them.
It shows elapsed time while a stage has no usable progress reading. It warns
before exports estimated to need substantial memory. Phones use a faster x264
preset and limit repeat passes when a file already fits the size cap.

If a browser audio decoder or filter is incompatible, the exporter can retry
without normalization or audio and reports that change. A worker that stops
responding for four minutes is stopped, with one automatic export retry.

The browser encoder uses `libx264` in WebAssembly. The hosted editor uses the
multithreaded encoder when the page is cross-origin isolated and the single-threaded
encoder otherwise. Advanced mode can set a custom target size, resolution,
and FPS, and can select and merge source
audio tracks reported by the browser or a supported MP4 index. Compress and Batch
choose the largest track if it is at least 20% larger than the first. Otherwise they use
the first track. Preview track switching depends on browser support. Lossless Trim copies the source streams at
locally discovered keyframes and can omit audio streams with `-an`. Keyframe
discovery is limited to 60 seconds and 100,000 keyframes; if it exceeds either
limit, use Compress or the desktop app for that file. Its trim panel supports
snap intervals, zoom, and pan. Browser input support and performance depend on
the browser, device, available memory, and source format. Open **Input codec
compatibility** beside the editor introduction to see what your browser reports
for common codec and container combinations.

The browser edition does not provide the desktop app's system FFmpeg, GPU
encoder discovery, native output folders, Open With routing, saved settings
presets, native completion actions, OS notifications, taskbar/Dock progress, or
in-app installer updates. Linux packages use package-manager updates when both the package and vidcord repository
are configured. One-off package installs without the repository keep GitHub update checks.
On Linux, standalone 8.0 installs offer the same package format for manual installation. Portable installs offer an AppImage.
Browser exports always use the browser download flow;
the browser controls its download location and any download prompts. For large,
long, unsupported, or memory-intensive sources—or when you need those desktop
integrations—use the native app.

### Browser and desktop capability matrix

| Capability             | Browser demo at `/#web-editor`                                                      | Native desktop app                                                                |
| ---------------------- | ----------------------------------------------------------------------------------- | --------------------------------------------------------------------------------- |
| Processing engine      | Local FFmpeg WebAssembly                                                            | Local system `ffmpeg` and `ffprobe`                                               |
| Video encoder          | Fixed `libx264`                                                                     | CPU and detected GPU encoders, selectable on desktop                              |
| Inputs                 | Formats the browser can decode                                                      | MP4/MOV/MKV/AVI/WebM/FLV/WMV; installed FFmpeg codecs                             |
| Modes                  | Compress, Advanced, Lossless Trim, GIF (GIF or WebP)                                | Compress, Advanced, Lossless Trim, GIF (GIF or WebP)                              |
| Audio                  | Normalize, remove or merge exposed tracks. Preview plays the first selection.       | Separate or merged tracks, normalization or removal; preview plays first selected |
| Batch                  | Up to 12 files; shared Compress profile, full duration, browser downloads           | Shared start and end trims, up to two native workers                            |
| Output                 | Browser downloads                                                                   | Downloads, source folder, custom folder, or save prompt                           |
| Saved settings presets | Not available                                                                       | Available in the desktop footer                                                   |
| Native integrations    | None                                                                                | Open With, clipboard/reveal, notifications, taskbar/Dock                          |

To build the static browser bundle locally:

```sh
npm run web:build
```

This writes the deployable browser bundle to the root of `site/` alongside the
crawler files. The editor renders before the encoder is requested, then warms the deferred local
WebAssembly encoder after an imported video has readable metadata. Export and keyframe
discovery also load it when needed; no selected video is sent to a server. The build stores
the WebAssembly binary as a gzip-compressed asset so the static deployment stays
within Cloudflare's per-file size limit, then decompresses it in the browser
before starting FFmpeg. The root page combines the desktop download story with the quick
browser demo.

## Screenshots

The screenshots below show the native desktop app that headlines the website.
The browser demo at [vidcord.app/#web-editor](https://vidcord.app/#web-editor)
uses the same light editor visual language and supported core workflow, with the
desktop-only controls listed in the capability matrix removed.

| Compress mode                                                                                                         | Advanced mode                                                                                                                        | Lossless Trim                                                                                                                      | GIF mode                                                                                                                          | Batch mode                                                                                                             |
| --------------------------------------------------------------------------------------------------------------------- | ------------------------------------------------------------------------------------------------------------------------------------ | ---------------------------------------------------------------------------------------------------------------------------------- | --------------------------------------------------------------------------------------------------------------------------------- | ---------------------------------------------------------------------------------------------------------------------- |
| ![vidcord Compress mode with Discord target, crop, FPS, encoder, and trim controls](site/marketing-assets/window.png) | ![vidcord Advanced mode: custom target size, output resolution, and FFmpeg encoder override](site/marketing-assets/advancedmode.png) | ![vidcord Lossless Trim mode with keyframe-aligned trim controls and no video re-encoding](site/marketing-assets/losslesstrim.png) | ![vidcord GIF mode with Discord size target, FPS picker, trim timeline, and Create GIF button](site/marketing-assets/gifmode.png) | ![vidcord Batch mode with a multi-video queue and aggregate compression progress](site/marketing-assets/batchmode.png) |

| Output file                                                                                           | Windows context menu                                                                                                      | macOS Finder                                                                                                    |
| ----------------------------------------------------------------------------------------------------- | ------------------------------------------------------------------------------------------------------------------------- | --------------------------------------------------------------------------------------------------------------- |
| ![Compressed video saved to the Downloads folder as name-vidcord.mp4](site/marketing-assets/file.png) | ![Windows File Explorer right-click menu with Open with vidcord entry on a video file](site/marketing-assets/context.png) | ![macOS Finder right-click menu with Open with vidcord entry on a video file](site/marketing-assets/finder.png) |

On Linux, right-click a supported video and choose **Open With → vidcord**.
Native packages register video and folder associations at install; AppImage users can register from **Updates and setup**.

![Dolphin file manager Open With submenu with vidcord selected for a video file](site/marketing-assets/linux-open-with.png)

## Download vidcord

The [native desktop app](https://vidcord.app/#download) is the primary website
entry point for native speed, GPU encoders, OS integrations, or the full desktop
workflow. For a quick no-install export, use the browser demo linked directly
under the download button or open
[vidcord.app/#web-editor](https://vidcord.app/#web-editor). For installers, use
the desktop download section at
[`vidcord.app/#download`](https://vidcord.app/#download) or grab the latest
installer from GitHub:

**→ [Download latest release](https://github.com/cyroz1/vidcord/releases/latest)**

| Platform          | Architecture | File                                               |
| ----------------- | ------------ | -------------------------------------------------- |
| Windows 10/11     | x86_64       | `vidcord_<version>_x64-setup.exe`                  |
| Windows 10/11     | aarch64      | `vidcord_<version>_arm64-setup.exe`                |
| macOS 11+         | universal    | `vidcord_<version>_universal.dmg`                  |
| Debian / Ubuntu   | x86_64       | APT repository and `vidcord_<version>_amd64.deb`   |
| Debian / Ubuntu   | aarch64      | APT repository and `vidcord_<version>_arm64.deb`   |
| Fedora / DNF      | x86_64       | RPM repository and `vidcord_<version>_x86_64.rpm`  |
| Fedora / DNF      | aarch64      | RPM repository and `vidcord_<version>_aarch64.rpm` |
| Arch Linux        | x86_64       | pacman repository or `vidcord-bin-<version>-1-x86_64.pkg.tar.zst` |
| Arch Linux ARM    | aarch64      | pacman repository or `vidcord-bin-<version>-1-aarch64.pkg.tar.zst` |
| Portable AppImage | x86_64       | `vidcord_<version>_amd64.AppImage`                 |
| Portable AppImage | aarch64      | `vidcord_<version>_aarch64.AppImage`               |

See the [Linux install guide](docs/LINUX_INSTALL.md) for repository setup,
dependency handling, package-manager updates, and removal. Native packages
register desktop and file associations. **Running the portable Linux AppImage:** make it executable with

> `chmod +x vidcord_*.AppImage` first. AppImages need FUSE on the host:
> `sudo apt install libfuse2` (Debian/Ubuntu), `sudo dnf install fuse-libs`
> (Fedora), or `sudo pacman -S fuse2` (Arch).

> **The desktop app needs FFmpeg.** Debian/Ubuntu and Arch packages install it
> as a dependency; Fedora users can install it through RPM Fusion. Other
> installation methods can offer setup on first launch. vidcord does not bundle
> FFmpeg. The browser edition loads FFmpeg WebAssembly and does not require a
> system FFmpeg install.

The website detects the operating system and, on Linux, opens repository setup
commands for the detected distribution and architecture. If either is unclear,
it asks you to choose. The dialog also offers direct `.deb`, `.rpm`, or pacman
package downloads without adding the repository, plus a matching AppImage.
Windows links to the matching architecture-specific installer, and macOS links
to the universal DMG.
If Windows architecture is uncertain, the site asks you to choose x86_64 or
ARM64. If release metadata cannot be fetched or an installer is missing, it
falls back to the GitHub release page. Mobile devices show the desktop platform
choices without recommending an installer for the device.

## FFmpeg setup for the desktop app

The native desktop app shells out to the system `ffmpeg` and `ffprobe` binaries,
which must be on `PATH`. If they aren't, vidcord can prompt on first launch and
attempt a package-manager install: `winget` on Windows, `brew` on macOS, or
apt/dnf/pacman on Linux with privilege confirmation. The browser editor does not
use these system commands.

### Windows

```powershell
winget install Gyan.FFmpeg
```

The vidcord installer and first-launch setup can run this for you when FFmpeg is
missing. vidcord recognizes WinGet's FFmpeg install directory immediately, even
when the running process has not received the updated `PATH`.

### Windows (aarch64 — Surface Pro X, Snapdragon PCs)

vidcord tries the same `winget` setup first. If the package is unavailable for
your ARM64 PC, see [FFMPEG_SETUP.md](docs/FFMPEG_SETUP.md) for the community build
and manual PATH steps.

### macOS

```sh
brew install ffmpeg
```

### Linux

```sh
sudo apt install ffmpeg        # Debian / Ubuntu
sudo dnf install ffmpeg        # Fedora (needs RPM Fusion)
sudo pacman -S ffmpeg          # Arch / Manjaro
```

For more distros, manual installs, or troubleshooting, read
[FFMPEG_SETUP.md](docs/FFMPEG_SETUP.md).

## Usage

### Browser editor

1. Open [vidcord.app](https://vidcord.app/) and choose **Browse File**, or drag
   a browser-readable video onto the editor. On a phone or tablet, use the
   browser's file picker. Each selected browser input must be 512 MB or smaller
   because processing happens in WebAssembly memory.
2. Choose **Compress**, **Advanced**, **Lossless Trim**, or **GIF**. Use the
   Discord target, crop, FPS, audio, and trim controls that apply to the mode.
   Advanced mode accepts a positive typed FPS value up to 240; source-rate
   metadata is used to hide redundant standard FPS choices. The trim options panel also provides snap intervals and
   timeline zoom/pan controls.
3. Click the export button. FFmpeg WebAssembly finishes loading locally if needed, progress and ETA
   update in the page, and the finished video downloads through the browser.

Selecting multiple files enters browser Batch mode. The same standard Compress
profile is applied to each full-duration file; the queue shows per-file progress,
aggregate progress, and ETA, lets you reorder/remove videos, and can retry failed
or cancelled items without rerunning completed downloads.
Browser Batch accepts up to 12 files, does not offer per-file trim fields or a
batch preview timeline, and always uses browser downloads rather than desktop
output destinations.

### Native desktop app

Opening one video uses the normal single-video workflows. Select two or more
supported videos to activate Batch mode automatically; Browse, drag-and-drop,
Open With, command-line file arguments, and second-instance forwarding all
preserve the full selection.

1. **Open videos** — drop videos or a folder onto the window, choose **Import
   folder in vidcord** from a Windows folder menu, **Open With → vidcord** in
   Finder or a Linux file manager, or click **Browse File** or **Add Folder**.
   Use **Paste Video** for a copied clip or **Latest Recording** to find a capture.
   Linux packages register video and folder associations at install; AppImages
   refresh existing vidcord Open With entries on launch. Folder imports scan
   subfolders up to a safety limit, show progress, and report skipped files,
   linked folders, or unreadable items. If a large scan reaches the limit,
   vidcord warns that its results may be incomplete.
2. **Choose where to save** — use Downloads, the imported clip's folder, a
   remembered custom folder, or **Ask when done**. For pasted video data without
   a source path, **Clip folder** uses Downloads. After export, choose **Copy file**,
   **Show in folder**, or **Do nothing**; optionally enable **Close app** after a
   successful export.
3. **Pick a mode or target** — choose **Compress**, **Advanced**, **Lossless
   Trim**, or **GIF**, then select a target size for that mode: 20/50/100/500 MB or 1 GB for video or
   5/10/20 MB for GIF or WebP. GIF Mode lets you choose the output format.
   Compress, Advanced, and GIF Mode expose the aspect-ratio crop selector;
   Advanced also exposes custom target size, resolution, FPS, audio normalization,
   and encoder controls. Leaving its size empty uses the source bitrate
   without a file-size limit. Standard mode can cap output FPS at 24, 30, or 60
   when those values are below the source frame rate.
4. **Trim** (optional) — drag the handles or use `I` / `O` to stamp the
   playhead. `Space` plays the selected range from the current playhead when it
   is inside the trim.
5. **Choose audio handling** — keep the prioritized track, peak-normalize it to 0 dB, or
   remove audio to reserve more bitrate for video. In Advanced mode, open the
   audio mixer to inspect every source track,
   then select the tracks to keep for this video. Separate tracks reserve 128 kbps
   each. Choose **Mix selected tracks into one** to reserve 128 kbps total for
   two or more tracks. Preview plays only the first selected track.
6. **Export.** Compress and Advanced re-encode to the selected target, Lossless
   Trim uses **Trim Without Re-encoding** after keyframe discovery, and GIF mode
   creates the selected animated GIF or WebP format. Progress shows the current attempt, encoder,
   bitrate, and ETA for encoding modes; when the export is done, vidcord reports
   the result and runs your selected completion action.

In Batch mode, the queue shows source details and per-file status while each
video uses the same standard Compress target, crop, FPS, encoder, audio, and
shared start and end trim offsets. Up to two encodes run in parallel by default;
resource contention switches the remaining queue to one-at-a-time processing.
The queue continues after individual probe or encode failures, reports an
aggregate ETA for the remaining work, and skips queued items when cancelled.
Drag items or use the per-row arrows to choose the execution order before starting. **Clear queue**
removes every queued video at once. After a run, Retry reprocesses only failed or cancelled entries;
completed items and their outputs remain in place. Applying a preset keeps the queue in Batch mode.

The desktop footer preset selector starts at **Autosave**. Save the current
compression and mode settings as a named preset, restore it later, or delete it;
if you change one of those settings afterward, the selector returns to Autosave
to show that the saved preset no longer matches. Restoring a preset also restores its output folder, completion action and close-after-export preference. The browser editor has no saved setting-preset UI.

Compression goes to `~/Downloads/<original-name>-vidcord.mp4` by default, with
`-1`, `-2`, … appended if the name is taken. Lossless Trim uses the same
collision-safe naming and may use the source video extension when stream copying
requires it.

Batch compression always produces MP4 outputs. Direct destinations reserve a
unique path for every successful item. With **Ask when done**, all successful
outputs are staged until one destination folder is chosen, then published
together without overwriting existing files. The default completion action
copies successful outputs as one clipboard group; the reveal action selects successful outputs through the platform file manager. Linux
falls back to opening the containing folder if its file-selection service is unavailable. Do
nothing leaves the outputs saved without copying, opening a folder, or sending
a system notification. The independent close-app setting exits after a fully
successful batch.

## Native desktop keyboard shortcuts

| Key                        | Action                                   |
| -------------------------- | ---------------------------------------- |
| `Space`                    | Play / pause preview at the playhead    |
| `,` / `.` or `←` / `→`     | Step to the previous / next video frame  |
| `L`                        | Play from the current position           |
| `Shift` + `←` / `→`        | Nudge the active trim handle by 20 ms |
| `J` / `K`                  | Jump playhead to trim start / end        |
| `[` / `]`                  | Extend the start / end by 100 ms   |
| `I` / `O`                  | Set trim in / out to current playhead    |
| `R` / `U`                  | Reset trim to full clip                  |
| `Cmd/Ctrl` + `Z`           | Undo trim                                |
| `Cmd/Ctrl` + `Shift` + `Z` | Redo trim                                |
| `Cmd/Ctrl` + `Shift` + `S` | Save a PNG snapshot of the current frame |

In the browser editor, press `?` to open trim options and select Keyboard shortcuts.
Play preview audio controls monitoring independently of the exported audio.
Editing shortcuts apply while the timeline has focus.

## Hardware acceleration

At startup vidcord runs `ffmpeg -encoders`, detects compatible CPU and hardware
encoders, and prefers the first available H.264 hardware encoder on a new
installation. A saved encoder choice, including CPU, remains unchanged.
Advanced mode can accept any FFmpeg video encoder string; the **Encoders**
dialog shows what your installed FFmpeg exposes. Hardware jobs use
compatible hardware decode and scaling paths for supported inputs and devices.
Cropping, frame-rate conversion or tone mapping can require software filters.
The editor can retry with software decoding or CPU encoding.
See [GPU export](native/README.md#gpu-export) for eligibility and hardware coverage.

| Vendor / Platform | Encoder                                  | Notes                                                      |
| ----------------- | ---------------------------------------- | ---------------------------------------------------------- |
| NVIDIA            | `h264_nvenc`, `hevc_nvenc`               | Maxwell 2nd-gen and newer                                  |
| AMD               | `h264_amf`, `hevc_amf`                   | Windows only; Linux uses VAAPI                             |
| Intel             | `h264_qsv`, `hevc_qsv`                   | HD Graphics 500-series and newer                           |
| Linux (any GPU)   | `h264_vaapi`, `hevc_vaapi`               | Requires a working `/dev/dri/renderD*`                     |
| macOS             | `h264_videotoolbox`, `hevc_videotoolbox` | Available on Intel or Apple Silicon when exposed by FFmpeg |
| Fallback (CPU)    | `libx264`, `libx265`                     | Requires support in your FFmpeg build                      |

On Linux, vidcord probes `/dev/dri/renderD*` once per session to pick the
right VAAPI device, and sets `LIBVA_DRIVER_NAME=radeonsi` for AMD systems.

## Building from source

### Prerequisites

| Tool                                       | Version               | Notes                                                                                                      |
| ------------------------------------------ | --------------------- | ---------------------------------------------------------------------------------------------------------- |
| [Rust](https://rustup.rs)                  | stable (2021 edition) | `rustup default stable`                                                                                    |
| [Node.js](https://nodejs.org)              | `^20.19` or `>=22.13` | see `package.json` engines                                                                                 |
| [FFmpeg](https://ffmpeg.org/download.html) | any recent            | required on `PATH` for the native desktop runtime; not needed for the browser build                        |
| **Linux extras** | — | See [native dependencies](.github/workflows/native.yml). Packaging also uses rpm, dpkg-deb, desktop-file-utils, zsync and curl. |
| **Windows extras** | — | MSVC C++ build tools and Windows SDK |

### Run the dev build

```sh
git clone https://github.com/cyroz1/vidcord
cd vidcord
git switch 8.0
cargo run --manifest-path native/Cargo.toml --locked
```

For the browser editor, install dependencies with `npm ci` and run `npm run dev`.
Use `npm run web:build` to regenerate the hosted editor.

### Produce a release binary

```sh
cargo build --manifest-path native/Cargo.toml --release --locked
npm ci --prefix tools/tauri-cli
npm run native:package -- x86_64-pc-windows-msvc
```

The example builds the Windows x64 installer on Windows. Use the matching
target from the [build matrix](.github/workflows/build.yml) on other hosts.
Installers land in `native/target/installer/<target>/release/bundle/`.
The locked Tauri CLI supplies Windows and Mac installer templates only. Linux uses dpkg-deb, rpmbuild and appimagetool directly. The executable runs without a WebView.

### Quality gates

```sh
npm run lint                                            # eslint src
npm run typecheck                                       # tsc --noEmit
npm test                                                # vitest
npm run build                                           # Vite browser editor
npm run bundle:check                                    # browser bundle budgets
npm run version:check                                   # package, locks, installer and site versions
npm run assets:check                                    # canonical assets + video extension parity
npm ci --prefix tools/tauri-cli --prefer-offline --no-audit --fund=false
npm run build-tools:check                               # minimal Tauri CLI lock integrity
npm run web:build                                       # build the static browser edition into site/
npm run site:check                                      # validate generated root site files
node scripts/check-site-generated.mjs                   # rebuilt WASM vs committed HEAD
node --test workers/feedback/test/index.test.js           # standalone feedback service
npm run format                                          # modifies src formatting; not a read-only gate
cargo fmt   --check --manifest-path native/Cargo.toml
cargo clippy --manifest-path native/Cargo.toml --tests -- -D warnings
cargo test  --manifest-path native/Cargo.toml
cargo audit --file native/Cargo.lock
```

CI treats any clippy warning as an error and also runs npm/Rust audit, version,
asset, lint, typecheck, test, build-tool integrity, artifact provenance, and
build checks. Site Checks validates root HTML formatting, JSON-LD, sitemap,
asset layout, versions, and Cloudflare size limits. Site Browser Build separately
rebuilds the browser bundle and verifies committed output (decompressed bytes
for WASM). The site workflows also run on the 8.0 branch and other version branches.
Run the [browser scenarios](scripts/e2e/README.md) with `npm run e2e:web`.
The native workflow exercises desktop media and window behavior.

### Build profiles

Branch and tagged installers both use Cargo’s locked release build with
optimization level 2 and stripped symbols. Development builds optimize
dependencies at level 1. See [native/Cargo.toml](native/Cargo.toml).

### CI / releases

[`.github/workflows/build.yml`](.github/workflows/build.yml) runs a shared
frontend build, consolidated Rust formatting/audit/clippy/test checks, and a
5-way platform matrix (Windows x86_64/aarch64, macOS universal, Linux
x86_64/aarch64). On tagged releases and manual runs, a separate job attests the
completed platform artifacts so build jobs that execute pull-request source
keep read-only permissions. The release job verifies provenance and creates
detached Ed25519 signatures before publishing a GitHub release immediately from
the matching `CHANGELOG.md` section. See
[`RELEASE_SIGNING.md`](docs/RELEASE_SIGNING.md) for the signing-key contract.

## Project layout

- `native/src` contains the Rust desktop editor, FFmpeg jobs and OS integrations.
- `native/tauri.conf.json` supplies installer metadata to the packaging CLI.
- `src/web` contains the React browser editor. The generated site is in `site`.
- `scripts` contains build, packaging, validation and upgrade tests.

## Troubleshooting

**Desktop app says "FFmpeg not found" after installing it.**
Click the version in the footer, open **FFmpeg setup** and choose **Check again**.
On Windows, vidcord checks WinGet installations. Use **Choose trusted FFmpeg folder…**
for manual installations. If you changed PATH, restart vidcord. If a new terminal cannot
run both `ffmpeg -version` and `ffprobe -version`, repair the install or its
PATH entry using the [setup guide](docs/FFMPEG_SETUP.md).

**The output file exceeds the target size.**
Both editions retry target-based exports automatically and report when the
smallest result is still oversized. On desktop, retries can lower the bitrate
with the selected encoder and then fall back to CPU encoding; the browser uses
its fixed `libx264` WebAssembly encoder. Try **Remove audio**, drop to a lower
resolution in Advanced mode, or on desktop pick `hevc_*` (H.265) if your
recipient can decode it.

**Desktop video preview on Linux.**
Install FFmpeg and FFprobe on PATH. Preview audio uses the first selected track and the default output device.

**Windows console flashes during a compress.**
Shouldn't happen — every FFmpeg invocation sets `CREATE_NO_WINDOW`
(`0x08000000`). If you see it, open an issue with the vidcord log
(`%LOCALAPPDATA%\vidcord\vidcord.log`).

**Where do settings live?**

| OS | Native settings | 7.9 settings and current log directory |
| --- | --- | --- |
| Windows | `%APPDATA%\vidcord-native\settings.json` | `%LOCALAPPDATA%\vidcord` |
| macOS | `~/Library/Application Support/vidcord-native/settings.json` | `~/Library/Application Support/vidcord` |
| Linux | `~/.config/vidcord-native/settings.json` | `~/.local/share/vidcord` |

Linux respects XDG configuration and data directory overrides.
The log file is `vidcord.log` and rotates at 5 MB.
The browser editor stores only its lightweight current settings in browser
storage and has no named settings-preset records.

## FAQ

### What is the best free Discord video compressor?

vidcord is built specifically for Discord uploads. It offers one-click
20 MB, 50 MB, 100 MB, 500 MB, and 1 GB targets. The browser editor runs local FFmpeg
WebAssembly, while the desktop app runs system FFmpeg on Windows, macOS, and
Linux; neither uploads your video to a third-party compression website.

### How do I compress a video for Discord under 20 MB?

Open the video in vidcord, choose the **20 MB** target, trim to the part you
want to share, optionally enable **Remove Audio**, and click **Compress**.
vidcord calculates the target bitrate from the clip length, verifies the
finished file size, and retries with safer settings if the output is too
large.

### Is vidcord free and open-source?

Yes. vidcord is released under the [MIT License](LICENSE) with the full
source on GitHub. There are no paid tiers, accounts, or trials.

### Does vidcord upload my videos anywhere?

No. The browser keeps selected video files in the page while FFmpeg WebAssembly
runs locally, and the desktop app runs system FFmpeg locally; neither uploads
videos for compression. No account is required, and vidcord collects no automatic
usage telemetry. If you submit feedback, your report goes to the developer;
desktop reports include the app version, OS, and last 100 lines of the app log;
browser reports include the page URL, browser user agent, and language. The app
automatically checks the GitHub Releases API for Windows, macOS, and AppImage
updates at most once every six hours, deferred for eight seconds after startup.
Linux installs with both the package and vidcord repository configured update through APT, DNF, or pacman with normal
system upgrades. The app only downloads an installer after you choose to
install an available update.
The website also requests public release metadata from GitHub and an aggregate
download count from Shields.io; no video data is included in either request.
Desktop compression works without an internet connection once its dependencies
are installed; the browser editor must first load its website and WebAssembly
assets, then can process selected files without uploading them.

### Can I use vidcord in a browser?

Yes. Open the [browser demo](https://vidcord.app/#web-editor) for a no-install
workflow. It runs FFmpeg WebAssembly locally, keeps selected files in the
browser, and downloads finished exports. It is linked under the desktop
download button and includes the four export modes,
trim, crop, audio normalization, audio removal for re-encoded exports, lossless
audio removal, typed Advanced FPS when source metadata permits, snapshots, and
same-profile Batch mode. Each selected browser input is limited to 512 MB. It is a lighter
alternative with a fixed `libx264` WASM encoder and browser-dependent input
support; use the desktop app for native folders, Open With, GPU encoder
discovery, saved settings presets, and other OS integrations.

### Is the browser demo suitable for mobile?

It is the quick no-install fallback for a phone or tablet when you need an
export in a pinch. It works best for browser-readable files up to 512 MB each,
but browser memory, device performance, source format, and download behavior
vary by browser. The encoder is fixed to `libx264`, Browser Batch uses one
full-duration Compress profile for up to 12 files, and the browser controls the
download location. Use the desktop app for large or difficult inputs, GPU
encoding, shared Batch trims, saved presets, native folders, Open With, and
the other desktop integrations.

### How do desktop updates work?

When running inside Flatpak, vidcord leaves updates to Flatpak and disables its
in-app installer flow. This detection does not imply an official Flatpak package
is built by this repository.

Linux packages update through APT, DNF, or pacman when both the package and
vidcord repository are configured. One-off package installs without that
repository offer the corresponding signed DEB, RPM or Arch file for local installation. For Windows, macOS, and AppImage installs, when an
update is available the desktop app offers the matching installer and keeps the
GitHub release page as a fallback. After you approve the download, it fetches
that exact release tag even if a newer release appears before installation
begins, and refuses a release that is not newer than the installed version.
It streams the installer to Downloads, enforces size and completeness limits,
compares the bytes with the SHA-256 digest published in GitHub release
metadata, verifies the pinned independent Ed25519 release signature, and only
then gives the installer an unused filename and opens it on Windows/macOS. Linux reveals the matching package or executable AppImage. This independent
release signature does not replace platform code signing.

### What are Discord's video upload size limits?

- **Free accounts:** 20 MB per file.
- **Server Boost Level 2 / Nitro Basic uploads:** 50 MB.
- **Server Boost Level 3 uploads:** 100 MB (also the ceiling for the
  [Clips Bypass](https://github.com/riolubruh/YABDP4Nitro?tab=readme-ov-file#clips)
  trick).
- **Nitro:** 1 GB per file.

Each edition provides one target profile per tier and picks a resolution cap
that usually looks reasonable at that bitrate. The desktop app also supports
named settings presets; the browser editor does not.

### Which video formats does vidcord support?

Desktop import accepts **MP4, MOV, MKV, AVI, WebM, FLV, and WMV** extensions.
Their codecs must be supported by the installed system FFmpeg build. Compress and Advanced output `.mp4`
(H.264 by default, H.265 if you pick an `hevc_*` encoder in Advanced mode);
Lossless Trim prefers `.mp4` and can use the validated source extension when
needed. The browser editor accepts video formats its browser can decode and
uses a fixed `libx264` encoder for re-encoded video.

### Can vidcord compress MP4 files for Discord?

Yes. MP4 is the main output format and one of the common supported input
formats. You can open an existing `.mp4`, trim it, choose a Discord size
limit, and export a smaller `.mp4` ready to upload.

### Can vidcord compress multiple videos at once?

Yes. In the browser, select two or more files through Browse or drag-and-drop;
the reorderable queue applies the same standard Compress target, crop, FPS, and
audio settings to each full-duration file, reports per-file progress plus an
aggregate ETA, and can retry failed or cancelled items. The desktop app also
accepts Open With, command-line file arguments, and second-instance launches;
folders can be imported recursively from drag-and-drop, the folder picker, and
file-manager context menus. Its Batch mode adds shared start and end trims, up to
two native workers, and native output handling. Folder scans stop at a safety
limit and warn when results may be incomplete.

### Does vidcord require Discord Nitro?

No. The 20 MB target covers free Discord accounts; the 50 / 100 / 500 MB / 1 GB
targets cover Nitro Basic, boosted servers, and Nitro.

### Can I change the output FPS?

Yes. Standard mode offers Off, 24, 30, and 60 FPS, and hides choices at or
above the source video's frame rate when they would be redundant. In the browser,
unknown source-rate metadata leaves the standard choices visible because the
browser cannot identify a redundant rate. Advanced mode lets you enter any
positive FPS value, or leave the Off field empty to keep the original cadence.

### How is vidcord different from using FFmpeg directly?

The browser editor provides a no-install local workflow with a fixed
WebAssembly `libx264` encoder and browser downloads. The desktop app calculates
the target bitrate, detects CPU and hardware encoders, remembers settings,
streams attempt details and ETA, verifies the final file size, retries
oversized results, handles visual trimming, and writes to a predictable
auto-incremented path in Downloads, beside the source clip, or in a remembered
custom folder. It can also ask for the final filename, then copy or reveal the
completed file, or do nothing; a separate preference can close the app after
the export finishes. Under the hood the desktop app is still FFmpeg; Advanced
mode exposes the encoder string so you can override any of it.

### Can vidcord compress a video without re-encoding?

Yes. **Lossless Trim** stream-copies the selected source streams and snaps the
visible boundaries outward to source keyframes, so the export keeps original
quality without video re-encoding. The browser and desktop editions discover
keyframes locally, and both can remove audio streams without re-encoding video.
It does not promise a target size; on desktop, when a
size-based segment is estimated to fit, Compress offers the same mode with a
keyframe-precision warning. Keyframe discovery failure blocks the lossless
export, and incompatible stream-copy inputs fall back to normal compression.

### Does vidcord work on Linux and Wayland?

Yes. vidcord ships APT, RPM, and pacman packages for x86_64 and aarch64, and an
`.AppImage` for both Linux architectures. The native window supports X11 and Wayland.
Hardware-accelerated encoding uses VAAPI via
`/dev/dri/renderD*`. Preview uses host FFmpeg.

### Is there a CLI version?

No — vidcord is a GUI app. For scripted workflows, call FFmpeg directly. The
desktop target profiles are wrappers around standard FFmpeg arguments; the
browser editor runs its fixed WebAssembly build.

### Does vidcord work offline?

The desktop app works offline once vidcord and system FFmpeg are installed. The
browser editor needs the website and its WebAssembly assets to load first, then
processes selected files locally without uploading them. Update lookup,
installer downloads, and the website's live download count remain unavailable
while offline.

### What are the system requirements?

- Browser edition: a modern browser with WebAssembly, local file access, and
  support for the selected video's container and codec; each selected input is
  limited to 512 MB.
- Windows 10 or 11 (x86_64 or aarch64).
- macOS 11 (Big Sur) or newer, Intel or Apple Silicon.
- Linux with glibc, ALSA, X11 or Wayland and [native dependencies](docs/LINUX_INSTALL.md#package-dependencies-and-runtime).
- Disk space for the desktop app and FFmpeg; exact sizes vary substantially by
  platform and package source. The browser edition also needs enough browser
  memory for the selected video and the WebAssembly encoder.

## Contributors

- [wvbzy](https://github.com/wvbzy) ([WubzyFN on X](https://x.com/WubzyFN)) —
  suggested the output destination and completion action features.

## Contributing

Issues and PRs are welcome. Before opening a PR:

1. Run all quality gates above — CI is strict about clippy and formatting.
2. Work on the active `X.Y` version branch for application changes. Add meaningful
   user-visible changes to its leading `## WIP` or matching `## vX.Y` section in
   [CHANGELOG.md](CHANGELOG.md); exclude documentation-only maintenance. Finalize
   that section as `## vX.Y` before tagging.
   The release workflow uses it as the GitHub release body.
3. **Don't bump version numbers casually.** Package manifests, lockfiles, Tauri
   configuration, source and generated site JSON-LD, and the crawler version
   declaration must stay aligned. A `vX.Y` tag push triggers the public release
   pipeline; changing version fields alone does not publish a release.

Read [AGENTS.md](AGENTS.md) and [the architecture guide](docs/ARCHITECTURE.md)
for editor state, background jobs, file handling and verification.

## License

vidcord is released under the [MIT License](LICENSE). FFmpeg is a separate
dependency and is licensed under the LGPL/GPL by its own authors — vidcord
invokes the `ffmpeg` and `ffprobe` binaries on your system but does not
redistribute them. The hosted browser bundle includes the separately licensed
`@ffmpeg/core` WebAssembly package; see its package license and source
distribution for the corresponding notices.

## Acknowledgements

- [FFmpeg](https://ffmpeg.org/) — the actual video compression.
- [egui](https://github.com/emilk/egui) and [winit](https://github.com/rust-windowing/winit) power the native desktop UI.
- [React](https://react.dev/) + [Vite](https://vitejs.dev/) — browser editor.
- [YABDP4Nitro](https://github.com/riolubruh/YABDP4Nitro) — documented the
  Discord Clips size-limit quirk that the 100 MB preset targets.

---

<sub>
Keywords: Discord video compressor, compress video for Discord, Discord
20 MB limit, Discord 50 MB upload, Discord 100 MB upload, Discord 1 GB Nitro,
shrink MP4 for Discord, FFmpeg GUI,
FFmpeg frontend, cross-platform video compressor, Windows video
compressor, macOS video compressor, Linux video compressor, open-source
video compressor, free video compressor.
</sub>
