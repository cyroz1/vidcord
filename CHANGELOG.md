# Changelog

Release dates are taken from the corresponding repository release tags. The duplicate
numeric and `v5.1` tags are consolidated into one `v5.1` entry.

## v8.1

- On Windows, see the first preview sooner when opening a compatible H.264 clip. Fast timeline drags respond sooner to direction changes, and Radeon GPUs avoid stalls from extra decoders.
- Open videos sooner in folders with many unrelated files. On Windows, scaled H.264 CPU exports use fewer decoder threads on systems with at least 16 logical processors.
- Drag the selected trim range to move both cuts together. Tab to either handle and use the arrow keys to adjust it. Editing a timestamp previews the cut and flags invalid entries.
- Clearing Batch or removing all but one video restores the previous single-video mode.
- In Advanced mode, click the Encoder field to browse available encoders or type to filter them. Accept inline suggestions with Tab or → at the end of the name.
- Select multiple folders at once with Add Folder. Batch shows live counts for completed, failed and cancelled videos.
- Advanced audio now follows the 7.9 automatic track selection rule. The mixer shows whether selection is automatic or custom and lets you select all tracks, deselect all or restore Automatic.
- Up to five notifications stack on screen for five seconds. Dismiss each one independently.
- Selecting an H.265 encoder shows a warning about playback on older Discord clients, browsers and devices.
- Bug descriptions are optional again. If sending fails, open the report with diagnostics in your mail app or use the saved copy at the path shown in Feedback.

## v8.0

**We rewrote the entire desktop frontend in native Rust.** The window, video
preview, timeline, audio mixer, export controls and batch queue now run in one
native app on Windows, macOS and Linux. The old React interface and embedded
WebView are gone from the desktop app. The new interface uses egui and winit,
and system FFmpeg still handles encoding. The [browser editor](https://vidcord.app/#web-editor)
remains available for local editing without an install.

### Faster from opening a clip to saving it

- **Open and preview sooner.** The editor can start preparing the first frame
  while it reads video metadata. Opening a file from your file manager also
  starts loading it while the window opens.
- **Scrub and fine-tune cuts.** Trim handles respond in the same paint as
  the input. During a drag, cached previews appear while the decoder finds
  the exact frame. On Windows, hardware decoding keeps recent frames ready
  for backward steps, even on long OBS recordings. On Windows, macOS and
  Linux, eligible short, high-resolution H.264, HEVC, VP9 and AV1 clips cache
  preview frames in the background for faster scrubbing and seeking.
  The FFmpeg preview can prepare for uncached jumps and reuse up to 20
  earlier frames when you move a cut backward. On recordings with widely
  spaced keyframes it can decode more AV1 frames in parallel and resume
  VP9 decoding from a recent position. Fast AV1 seeking also works with
  FFmpeg builds that use a decoder other than dav1d.
- **Resume without a restart.** Short pauses keep the audio and video decoders
  ready for up to 30 seconds. High-frame-rate previews skip excess frames
  before scaling. Export still reads the original video.
- **Spend less time on extra passes.** Eligible exports skip a sample encode
  when the source is already well within the size budget. Compatible GPUs can
  keep frames on the device through decoding, scaling and encoding. Windows
  and Apple silicon gain faster paths for supported AV1 recordings.

In Windows tests on a **26-second 1440p60 OBS AV1 replay**, the first backward
trim adjustment fell from **208 ms to 2.9 ms**. Launching vidcord and saving
the full replay at 480p took **4.62 seconds**, down from **16.47 seconds**.
On an **Apple M4**, the median time to open and save a 4.1-second AV1 trim
fell from **5.23 seconds to 2.53 seconds**. These are comparisons with earlier
8.0 builds on the same machines. A jump to uncached footage takes longer
than a nearby adjustment. [See the benchmarks and test settings](https://github.com/cyroz1/vidcord/blob/v8.0/native/BENCHMARKS.md).

### A more precise editor

- Step through variable-frame-rate clips using source timestamps. Zoom up to
  100×, pan with the wheel, type a time to jump there, or loop a selection.
  Lossless Trim snaps the cut points to keyframes while the playhead stays free.
- Save or copy a full-resolution PNG with the selected crop. On recordings
  with coarse timestamps, preview, snapshots and re-encoded trims now agree
  on the first frame at or after the cut. Both trim boundaries use the same rule.
- Windows preview respects full-range video levels, including in cached
  thumbnails. Supported HDR sources use the same tone mapping for preview,
  snapshots and export when FFmpeg provides the required filters.
- Compress picks a source audio track independently of the Advanced mixer.
  Preview the first selected track, keep tracks separate or mix them together.
  GIF and WebP previews are silent.
- In Advanced, search for an encoder by name or description and select it
  without changing the audio mix. The encoder list loads in the background.
- If FFmpeg lacks animated WebP support, vidcord offers to help you set it
  up. You can also switch to GIF and export immediately.
- Use larger menus, visible keyboard focus, screen-reader labels and shortcut
  help. The preview shrinks on short displays so the controls stay accessible.

### Batch exports and file safety

- Paste a video with **Ctrl+V** or **Cmd+V**. Copied files open in place.
  For video data pasted directly from the clipboard (up to 512 MiB),
  the Clip folder option saves to Downloads.
- Use **Latest Recording** to open the newest supported video in your
  system video folder or its subfolders.
- Scroll and reorder the queue, apply shared start and end trims, and retry
  one unsuccessful video or all of them. Up to two encodes run at a time.
- Folder imports report unreadable items, unsupported files and skipped
  directory links. Linked video files can be imported without following
  folder loops.
- Batch exports reserve filenames before writing and retry collisions, including
  names that differ only in capitalization. Saving protects the original clip
  and works on drives without hard links. If a batch save fails, vidcord tells
  you where to recover the remaining files.

### Upgrading from 7.9

- On first launch, vidcord imports compatible preferences and named presets
  into a separate native profile. It uses the old encoder cache when available
  and backs up damaged settings before recovering valid fields.
- **Windows** keeps your default video player, refreshes Open With entries
  and removes the old app’s WebView profile. The one-click installer offers
  optional FFmpeg installation through WinGet.
- **macOS** ships a universal disk image. Drag vidcord into Applications and
  choose Replace. Finder’s Open With loads videos on launch and while vidcord
  is running. The app is ad-hoc signed and is not notarized.
- **Linux** packages no longer require the old WebKit desktop stack. Keep
  using your existing package manager. AppImages refresh vidcord-managed
  launchers when moved. Standalone 7.9 package users should install the same
  package format if the old prompt offers an AppImage.

Finish active exports and close vidcord before upgrading. Keep FFmpeg and
FFprobe installed. [Read the upgrade guide](https://github.com/cyroz1/vidcord/blob/v8.0/docs/UPGRADING.md).

### Browser editor and website

- The browser editor follows the system theme and brings the desktop layout,
  trim controls, audio mixer and keyboard help to the web. It still uses
  React and FFmpeg WebAssembly, and your videos stay on your device.
- Advanced exports keep WebM audio by default even when the browser does
  not list the source tracks.
- Supported MP4 files provide local track sizes and frame timestamps for
  audio selection and frame stepping. Scrubbing skips intermediate pointer
  updates and reuses the paused-frame canvas.
- The website shows real macOS windows for all five modes and switches
  screenshots when your system appearance changes.

## v7.9

### Audio

- The audio track picker can now merge the selected tracks into a single mixed track
  instead of keeping them as separate streams, on both the desktop app and the browser
  editor. Merging is opt-in, and the default keeps each selected track separate.
  If you enable peak normalization, vidcord measures all selected tracks in one
  pass and adjusts each one before mixing. With or without normalization, vidcord
  averages the tracks to reduce clipping when loud sounds overlap.

### Desktop interface

- On macOS, previews can open compatible H.264 and HEVC MKV files through a temporary
  MP4 copy. If the original audio cannot be copied into MP4, the preview converts it to AAC.
- Paste a video straight from the clipboard with Ctrl+V / Cmd+V, or with the new Paste Video
  button on the start screen. Copied files open in place. If the clipboard contains
  video data without a file path, vidcord accepts up to 512 MiB and saves Clip folder
  exports to Downloads.
- A new Latest Recording button on the start screen checks dedicated capture folders first, then
  falls back to the system video folder and its immediate subfolders for tools such as OBS.
  On macOS, the last search covers the top level of Pictures and Desktop.
- The desktop import buttons stay on one row and the window keeps its compact starting width.
- Batch mode's encoding settings row now stacks the Encoder caption above its select, aligned
  with the Discord target, Crop, and FPS fields, and long encoder names no longer run under
  the dropdown chevron.
- Preview snapshots wait for the requested frame after a seek.
- Fixed the preview play control on Linux, where it could stay on Play while the video was
  already playing, so pressing it again restarted the segment instead of stopping it.

### Desktop performance

- Repeated timeline drags share one pending seek, including releases. The preview can seek
  approximately during a drag and settles at the exact release time. The play and stop control
  keeps keyboard focus.
- Desktop startup starts loading the interface earlier. Encoder discovery waits for the
  initial import and refreshes once per launch.
- Lowering the frame rate of HDR and deep-color video avoids converting frames that the
  export discards. Lossless Trim releases cached frontend keyframes when the file changes.

### Browser exports

- The browser editor marks a codec supported when the browser reports playback support
  and vidcord can re-encode it. AV1 compression shows a short explanation and points
  to the desktop app.
- Live export progress shows encoded time, frames, processing speed, and output size when
  available. The editor names the current step and shows elapsed time while measuring progress.
- Long H.264, HEVC, and VP9 trims seek directly to the selected range, and phones spend less time
  rerunning exports that already fit the target. Encoder startup streams decompression to reduce
  memory use.
- The browser encoder can use multiple CPU cores when the page is cross-origin isolated
  and the browser supports shared memory. Otherwise it uses a single thread.
- The editor recovers from stalled codec checks, output reads, and lossless trims.

### Feedback

- Feedback submissions work with the aggregate send quota enabled.

### Dependencies

- Updated JavaScript and Rust dependencies to address security advisories.

### Website

- The homepage now shows browser codec compatibility before you open the editor.
- Restyled the public site with floating navigation, rounded panels, and light and dark palettes.

## v7.8

### Desktop interface

- Compress keeps its familiar scrollable layout and settings row, while fitting the
  window to the available display area. Other desktop modes fit their controls and
  can use a shorter layout on small screens. Window width stays stable while working,
  and fractional display scaling no longer causes the bottom edge to flicker.
- Window sizing follows fallback screen dimensions when native monitor lookup is unavailable;
  when work-area data is available, placement stays within that area after moves and resizes.
- When content cannot fit in the available work area, it remains reachable by scrolling;
  settings labels remain visible on short displays.
- Long encoder and audio-track lists use pages, and large batch queues render more efficiently.
- Trim slider handles are no longer clipped at the top and bottom.
- Fixed a Linux startup crash caused by concurrent X11 access.
- Linux packages register supported-video and folder associations at install; AppImages add the
  same per-user Open With entry on first launch.
- Linux clipboard copies remain available after vidcord exits, including without a clipboard
  manager. Batch queue pagination resets when the queue changes.
- Desktop feedback submission uses the native network client, fixing failures on Linux.

### Export reliability and security

- Temporary single-file and batch exports use protected staging directories, including
  safeguards against redirection by another local user.
- File-open handling limits access to the selected files and folders, and oversized
  batch-probe and import requests are rejected before processing.
- Browser encoder download progress remains visible when an export starts during
  background preparation, and content-encoded downloads no longer fail size checks.
- The feedback service limits aggregate report sends as well as per-address requests.

### FFmpeg setup

- On Windows, vidcord no longer searches drive-root folders such as `C:\ffmpeg` by itself.
  The FFmpeg-missing banner offers **Choose folder…** for a manual installation and
  remembers the chosen folder. WinGet installations are still found automatically.

### Linux downloads

- The website's Linux install options show repository commands for the detected distribution and
  architecture, allow manual selection when detection is uncertain, and offer direct package and
  matching AppImage downloads.

### Updates

- Update checks during installation have a timeout, and the installer rejects releases
  that are not newer than the running version.
- Installers published through the copy fallback are verified again after copying.
  Cleanup no longer removes another process's downloads, while stale partial downloads
  from crashed attempts are still cleaned up.
- Linux package-manager update detection recognizes DNF metalink and mirrorlist entries
  and pacman `Include` mirrorlists. The update prompt says when an installer will be
  shown in the file manager.

### Performance

- Parallel software batch encodes share a CPU thread budget instead of each claiming
  more threads than the machine has.
- Size-estimate samples skip the MP4 faststart rewrite, and hardware decoding is tested
  before encoding begins so an unusable path can fall back earlier.
- The Linux AppImage is smaller because it includes only the media playback plugins and
  libraries needed by the preview player.

## v7.7

### Preview

- Desktop preview uses the HTML video player on every platform, keeping its current frame when
  paused. PNG snapshots capture that frame and save safely without FFmpeg rendering.
- Crop previews match the exported composition during playback and while paused, and rotated
  videos retain the correct orientation and output dimensions.
- Dragging the trim handles during playback no longer stops the preview or drops the current
  frame.
- PNG snapshots preserve the full pixel resolution of the selected frame or crop while capturing
  directly from the native preview.
- Preview playback now works for videos selected through file symlinks.
- Fixed Linux previews failing after many videos had been opened in one session.
- Fixed the preview pane getting stuck when an initial playback source fails and a fallback
  source loads successfully.

### Browser exports

- GIF Mode now exports animated GIF or WebP files in both the browser editor and desktop app.
- Advanced preview follows the selected audio track; when several tracks are selected, preview plays
  only the first one instead of mixing them together.
- Browser export progress now spans the full export and reports output checks and finalization
  instead of showing 100% and “Continuing…” between encoding passes.
- GIF exports recover their palette after a browser encoder restart. Desktop GIF exports generate
  the palette separately to keep memory use from growing with the decoded clip length.
- Browser exports now recover when the encoder stalls during audio analysis, size estimation, or
  GIF palette generation instead of ending as a false cancellation.

### Export reliability

- Cancelling while a desktop export is preparing prevents it from starting later.
- Lossless Trim now finds keyframes in long recordings instead of stalling or failing on large
  keyframe lists.
- Frontend rendering errors show a recovery screen; after three failed retries, it offers a full
  app reload instead of returning to the same crashing state.
- FFmpeg package-manager installs now stop after ten minutes and report a timeout instead of
  leaving setup stuck indefinitely.
- An encode that produces an empty output file now fails instead of being reported as a
  successful export.
- Files that carry cover art as a separate video stream now probe and export the real video
  stream instead of the artwork.
- A settings change made while the app is still starting can no longer reset every other
  setting back to its default.

### Performance

- Size-target exports are much faster and land closer to the requested size. An export that
  fills at least 85% of the target is now accepted as the best fit instead of being encoded a
  second time, the size estimate samples the middle of the clip and no longer stacks several
  safety margins on top of each other, and x264 size-target exports use the veryfast preset,
  which encodes about 1.8x faster at the same output size.
- Compression progress and folder import scanning now update smoothly instead of flooding the
  interface with an update for every event.
- Parallel Batch progress stays attached to each video row, including when several files report
  progress in the same display frame.
- Folder imports of very large trees now stop at a generous cap and report that the results
  were truncated instead of scanning indefinitely.
- Folder import progress and results stay with the latest selection across overlapping scans and
  WebView reloads; incomplete scans are identified before their partial results can be loaded.
- Repeated settings saves now flush the directory entry after atomic replacement, improving
  durability if the app or system stops immediately afterward.

### Updates

- Update downloads no longer fail on slow connections; a download only gives up when it stops
  making progress.
- On Linux, the in-app updater now defers to APT, DNF, or pacman only when that package
  manager has the active official vidcord repository configured. Other native installs, such
  as a one-off package install without the repository, receive update prompts from the app
  again instead of being silently treated as package-manager managed.
- Flatpak installs no longer check GitHub for updates; the platform delivers them.
- Package-manager and Flatpak installs now say so in the footer (for example, "updates via
  apt"), since those installs update outside the app and never see an update prompt.

### Feedback

- Successful direct bug-report submissions delete the saved full report. Failed submissions keep
  the local copy for the email fallback, and copies older than seven days are cleaned up.
- Bug reports still send when the local report copy cannot be written, and very long reports
  are trimmed to fit the submission limit instead of failing.

### Security

- The desktop app now receives access to a video file only when you open or import it, instead
  of holding standing permission for every video file on the system.

### Packaging

- Desktop installers are smaller: the browser encoder (about 31 MB) is no longer bundled into
  the desktop app.
- Linux releases now include native packages for x86_64 and aarch64: `.deb` and `.rpm`
  files, a pacman package for Arch Linux and Arch Linux ARM, and the portable AppImage.
  Signed APT, RPM, and pacman repositories let native installs update through the system
  package manager.
- Every installable release artifact, including the pacman package, carries a detached
  Ed25519 signature. The AppImage `.zsync` sidecars carry build provenance but are not
  Ed25519-signed.

### Linux

- Arch FFmpeg setup now uses a full pacman sync upgrade when installing FFmpeg, avoiding an
  unsupported partial upgrade. The privilege prompt explains this behavior.

### Compatibility

- Video probing works with the older FFprobe 4.x builds shipped by some Linux distributions.

## v7.6

### Preview

- Stopping or pausing desktop and browser preview playback now holds on the
  current frame and resumes from that position instead of jumping back to the
  start.
- Fixed the browser preview time display so playback and scrubbing keep the
  timestamp in sync with the selected video.

### Export completion

- Added **Do nothing** as an export action and a separate **Close app when done**
  control. It can be combined with Copy file, Show in folder, or Do nothing,
  and applies to frame snapshots and batch output too.
- Adjusted the output and completion controls to fit the app's fixed-size window.

### Batch and folder imports

- Added recursive desktop folder imports through **Add Folder**, folder drag-and-drop,
  and supported file-manager context menus. Supported videos are queued, and import
  results report skipped or unreadable items. Linux AppImages add a per-user folder
  **Open With** entry on first launch.
- Added **Clear queue** to remove all queued videos at once.
- Fixed browser Batch imports when a new selection includes the clip that is
  already active.
- Folder scans now report progress, and desktop batch imports probe up to two videos
  concurrently while cancelling stale work when a new selection replaces the current one.
- Saved presets are disabled during Batch mode so every queued video keeps the shared
  Compress profile.

### Target-size exports

- Long size-target exports use a short sample to improve the initial bitrate estimate
  and reduce full-length retries.
- Desktop, batch, and browser exports can make bounded refinements when an output is
  well below its size limit, and keep the best in-range result if a later refinement
  fails or produces a worse fit.

### Updates

- Update installers are now fetched from the exact release selected in the update
  prompt, even if a newer release appears before installation begins.
- Cleaned up the update dialog's version label so it no longer repeats the leading
  `v` from the release tag.

### Linux

- Fixed the Linux FFmpeg installer when `sudo` requires a password. It now tries
  passwordless sudo, a graphical polkit prompt, then an interactive terminal, and
  reports package-manager errors instead of only an exit code.

### File handling

- Fixed FFprobe treating video filenames that begin with a hyphen as command
  options.

### Performance

- Fixed browser exports getting stuck at 100% on "Continuing…" when the phone
  silently killed the encoder worker: the export now detects the stall,
  restarts the encoder, and retries the pass once before reporting an error.
- Browser exports on phones now use the faster x264 superfast preset, since the
  WebAssembly encoder is single-threaded software encoding. Desktop exports
  keep the veryfast preset and unchanged quality.
- The browser editor warms the local encoder after video metadata is ready, reports
  encoder download progress, warns before exports likely to need substantial working
  memory, and keeps progress moving across export stages.
- Browser trim controls stay responsive during preview playback; only the playhead and
  time display update with media time.
- The desktop preview stays responsive while moving trim controls.

### Interface

- Fixed the main controls shifting horizontally when compression starts and the
  scroll area overflows.
- Fixed the Linux preset selector ignoring the app theme and kept export status
  visible above the footer in the fixed-size window.

### Feedback and diagnostics

- Added **Report a bug** to the desktop app. Reports include the app version, OS,
  architecture, and recent app-log lines; a full report is also saved locally.
  If direct delivery fails, the app can open a prefilled email instead.
- FFmpeg command log entries now use input and output file names instead of
  absolute paths, keeping home-directory paths out of shared reports.
- Added a website report form that sends feedback with basic browser context.

### Website

- Added scroll-reveal motion and shortened copy across the marketing page.

## v7.5

### Preview

- Fixed the macOS preview showing corrupt green frames for 10-bit 4:2:2 H.264/HEVC
  sources (e.g. Sony XAVC-S 10-bit) and full-range 4:2:2/4:4:4 variants.
  VideoToolbox cannot decode those pixel formats
  and corrupts the picture instead of erroring, so the preview now detects them from
  the probe and uses the FFmpeg-generated frame, filmstrip, and clip path instead of
  the native video element.
- Fixed the preview play button looking dead for sources that need an FFmpeg-generated
  clip (e.g. 10-bit 4:2:2 on macOS): the button now shows a spinner while the clip is
  being prepared, repeat presses are ignored while one is in flight, and a failed
  transcode shows an error toast instead of silently doing nothing.
- Fixed generated preview clips playing silently: they now carry AAC audio and the
  preview tries unmuted playback first, falling back to muted if the browser blocks it.

### Color handling

- Fixed 10-bit 4:2:2 and HDR sources compressing to oversaturated output. The desktop
  app now probes each source's pixel format and color transfer, and converts HDR
  (PQ/HLG) to SDR BT.709 with the system FFmpeg's `tonemap`/`zscale` filters when both
  are available. Deep-color inputs are converted to 8-bit while retaining their source
  color tags; BT.709 tags are applied only after an actual HDR color conversion.

### Lossless trim

- Fixed lossless trim silently falling back to a full re-encode for sources carrying
  data streams (e.g. Sony XAVC-S files with gyro/timed-metadata `rtmd` tracks). The
  stream copy now excludes data streams (`-map -0:d`) while keeping video, audio,
  subtitles, and attachments, so trims stay lossless. If a copy still fails for any
  reason, the app falls back to normal compression with a status notice instead of
  erroring out.

### Windows

- Improved FFmpeg discovery on Windows ARM64 by detecting a native build in `C:\ffmpeg` and
  retrying encoder discovery when the initially resolved FFmpeg command fails.

### Browser

- Fixed mobile browser exports silently dropping audio. Mobile WebKit can report an empty
  audio track list for videos that do have playable audio; the browser edition now treats
  that as unknown and keeps audio enabled so FFmpeg preserves it.
- Made the browser export progress bar and ETA track the current pass instead of the whole
  export, so both move smoothly within each pass instead of jumping at pass boundaries.
- Fixed non-16:9 videos (e.g. portrait phone clips) filling the browser demo's preview
  instead of fitting inside it. The preview video is now absolutely positioned in its
  frame like the desktop preview, so `object-fit: contain` letterboxes correctly.
- Fixed the browser export ETA reading "Complete" while encoding was still running.
  The bar and ETA track the current pass, so a finished pass (e.g. pass 1 of 3) made
  it look like the whole export was done. It now reads "Continuing…" until the final
  pass of the final file actually finishes.
- Fixed the browser export progress bar jumping to 100% mid-encode for some sources.
  When the browser's reported duration disagrees with FFmpeg's timestamps, the
  media-time ratio could hit 100% while encoding was still in flight. The bar now
  cross-checks FFmpeg's own progress ratio and keeps tracking instead of jumping.

### Discord targets

- Added a 1 GB native-resolution Discord target to both the desktop app and the
  browser demo, matching Discord's new Nitro upload limit (doubled from 500 MB).

### Donations

- Added a donate link (heart icon) to the desktop app footer, opening the GitHub
  Sponsors page in the browser, and a compact "Support vidcord" section on the website
  with a matching "Support" link in the top nav. Donate URLs live in `src/donate.ts`.

### Linux and release packaging

- Fixed the Linux in-app updater so it reveals the downloaded AppImage in the file manager with
  quit, replace, and relaunch instructions instead of opening a second instance that exits.
- Improved Linux FFmpeg installation by refreshing apt package lists first and pointing Fedora
  users to the RPM Fusion setup step when ffmpeg is unavailable from the default repositories.
- Documented AppImage executable and FUSE requirements, updated the Tauri CLI to 2.11.5 to fix
  missing AppImage icon metadata, and the release workflow now publishes tagged releases
  immediately so the in-app updater can see them.
- Fixed the shipped AppImage failing to launch for other users with "Permission denied".
  The release workflow now extracts the AppImage payload, normalizes it to
  world-readable/executable permissions, and repacks it before attestation.

## v7.4.2

- Fixed Linux AppImage permissions: files inside the AppImage were packaged with
  restrictive modes, so anyone but the build user got "Permission denied" on launch.
  The release workflow now normalizes payload permissions and repacks the AppImage
  before publishing.

## v7.4.1

- Added a donate link (heart icon) to the desktop app footer, opening the GitHub
  Sponsors page in the browser, and a compact "Support vidcord" section on the website.
  Donate URLs live in `src/donate.ts`.
- Fixed the Linux in-app updater: it now reveals the downloaded AppImage in the file
  manager with quit/swap/relaunch instructions instead of silently failing to open it
  (the single-instance guard killed the new copy on launch).
- The Linux FFmpeg installer now refreshes apt package lists before installing, and
  Fedora install failures point at the RPM Fusion enablement step (Fedora's official
  repos do not ship ffmpeg).
- Documented Linux AppImage run prerequisites (executable bit, FUSE) on the website,
  in the README, and in FFMPEG_SETUP.md.
- Bumped the Tauri CLI to 2.11.5, fixing the missing `.DirIcon` in built AppImages,
  and releases now publish immediately instead of as drafts so the in-app updater
  sees them right away.

## v7.4

### Batch processing

- Added drag-and-drop and keyboard arrow controls for setting the desktop Batch export order while
  keeping per-file progress and results attached to the correct input.
- Added per-item Retry actions plus a retry-all control for failed or cancelled items. Retrying a
  subset leaves already completed outputs untouched.

### Browser edition

- Added a client-side browser editor at `/` beneath the desktop app headline and download CTA. It
  processes selected videos locally with FFmpeg WebAssembly and exports through browser downloads,
  with Compress, Advanced, Lossless Trim, GIF, trim, crop, audio controls, FPS controls,
  snapshots, and same-profile batches. It is clearly positioned as a quick no-install fallback for
  in-a-pinch phone, tablet, or desktop-browser use rather than a replacement for the native app.
- Browser Batch mode applies one standard Compress profile to each full-duration file, reports
  per-file progress and aggregate ETA, and supports queue reordering, removal, and retrying failed
  or cancelled files without rerunning completed downloads. It keeps desktop-only encoder
  selection, native output destinations, completion actions, saved presets, and file-manager
  integrations out of the browser edition.
- Fixed browser settings, mode, and queue changes so feedback from a previous export cannot remain
  attached to a newly selected video or profile. Added browser Lossless Trim audio removal,
  512 MB input bounds, trim snapping, zoom and pan controls, and aligned crop/scaling, FPS,
  bitrate, GIF retry, and audio-error safeguards with the native export policy.
- Changed GIF size presets in both editions to 5 MB, 10 MB, and 20 MB targets, with semantic
  migration for existing saved settings and safe handling of legacy values.
- Rebuilt the root page around the desktop app's original headline, followed by the browser demo,
  feature tour, FFmpeg setup, FAQ, responsive screenshots, and platform-aware download section.
- Updated product documentation, metadata, structured data, crawler files, and deployment notes to
  document the browser/desktop capability boundary and local-only processing model, including the
  browser's 512 MB-per-file input limit, 12-file Batch limit, browser-decoder and memory
  constraints, fixed `libx264` encoder, browser download flow, and desktop-only capabilities.

### Performance and UX

- Isolated browser editor updates from the marketing page, added hosted-only resource hints for
  the browser root and responsive hero image, enabled immutable caching for content-hashed assets,
  and replaced the hosted favicon's full app logo with the existing 32px icon.
- Deferred the browser FFmpeg/WebAssembly runtime until export work needs it, so the editor can
  render before the large encoder assets are fetched. Lossless Trim loads the runtime when local
  keyframe discovery is requested.
- Fixed Windows completion-action reveals so File Explorer receives usable paths after canonical
  path resolution instead of rejecting the `\\?\` extended-length prefix.
- Reused one prepared input across audio analysis and adaptive size passes, reduced output-buffer
  copying, read browser inputs directly through read-only worker mounts, cached metadata by file
  identity, throttled progress updates, and stopped futile retries at the minimum viable bitrate.
  GIF exports build their palette in a separate pass to avoid retaining the entire decoded clip.
- Improved browser batch locking, cancellation reporting, silent-source audio controls, and preview
  failure states so long-running exports remain responsive and explain partial results clearly.
  Encoder downloads and metadata reads can be cancelled, failed batch items no longer stop the
  remaining queue, and trim history stays locked during export. Fixed trim shortcuts, scroll
  handling, stale export feedback, and Lossless Trim exports for unusual filenames.
- Added a static critical marketing stylesheet link and prioritized the hero screenshot to reduce
  first-paint layout movement. Added bundle and hosted-site size checks, gzip publication for the
  browser WebAssembly asset, a desktop-only hero preload with mobile-friendly lazy loading, and
  baseline security headers for the deployed site.
- Hardened platform download selection to accept only expected GitHub release assets, require a
  universal macOS build, and fall back cleanly when release metadata or architecture detection is
  unavailable or an asset is missing. Mobile devices no longer select desktop installers.

## v7.3

### Batch Processing

- Added automatic multi-video Batch mode for Browse, drag-and-drop, Open With, CLI, and second-instance selections, with separate start/end trims, standard Compress controls, two-worker parallel encoding, adaptive serial fallback, continue-on-error processing, and grouped completion actions.
- Batch queues now probe and display per-file source details, expose queued/encoding/completed/failed/cancelled states, remain scrollable for long selections, and let users remove items before export. Returning to one selected video restores the previous single-file workflow.
- Batch trim fields default to zero seconds and clamp overlapping start/end requests proportionally so every source retains at least one second. Aggregate progress and ETA now account for the whole remaining queue instead of jumping between active workers.
- Batch output allocation stays collision-safe. Ask when done stages successful outputs for one folder selection, then publishes the full set without overwriting existing files; completion actions copy successful outputs as one clipboard group or reveal each distinct output folder once with every successful output selected.
- Fixed macOS Batch completion clipboard copies so Discord receives each output as a separate file item.
- Batch Reveal now selects all successful output files together in each destination folder.

### UI

- Updated the Discord target presets for the 20 MB free upload limit: 20 MB at 480p, 50 MB at 720p, 100 MB at 1080p, and 500 MB at native resolution. GIF Mode now uses a 20 MB Free target as well.
- Centered the active Lossless Trim tab label and refreshed the main-window and Batch mode website screenshots.

### Performance

- Reduced preview-scrubbing contention with bounded background filmstrip work, shared encoder discovery, source-scoped frame caching, and memoized trim-insensitive controls.

### Security

- Added independent Ed25519 release-signature verification to in-app updates. Installers now require a valid signature bound to the release tag, asset name, and downloaded SHA-256 digest before they can be opened.
- Pinned GitHub Actions and the Rust/Node toolchains, installed the Tauri CLI from the lockfile, verified build-tool integrity, and added signed artifact provenance checks before release publication.

## v7.2

**Released:** 2026-08-10

### Audio

- Added per-video Advanced mode audio track controls with a mixer popup that lists track names and estimated sizes, supports selecting individual tracks or all tracks, and reserves 128 kbps per selected AAC track in the target video bitrate.
- Changed audio normalization to measure the highest sample peak and apply fixed gain to reach 0 dB, without EBU R128 loudness normalization or dynamic compression.
- Changed automatic audio selection to start with the first source track and switch to a later track only when it has at least 20% more estimated data.

### Performance

- Size-target video exports now apply encoder-specific peak-rate bounds and skip redundant native-size filtering, reducing oversized full-encode retries while retaining the bounded CPU fallback.
- Standard exports reuse the audio track identified during import instead of running a second FFprobe scan.
- Frame snapshots serialize concurrent requests and enforce bounded FFmpeg work, so repeated shortcut presses cannot pile up overlapping jobs.

### Preview

- Exact scrub-frame work is isolated from background filmstrip generation, so cancelling a stale frame no longer interrupts the fallback timeline.
- Static previews and generated fallback clips request display-sized, bounded in-memory media; generated clips omit unused audio and repeated direct-preview attempts stop after a source failure.
- Lossless Trim keyframe discovery cancels superseded probes and reuses recent results for the current import.

### UI

- Anchored the version, links, and settings preset controls to the bottom of the window so they stay in place when switching export modes.
- Added the aspect-ratio crop selector to standard Compress mode alongside Advanced and GIF Mode.
- Hid the standard FPS choice that matches the imported video's frame rate while retaining the Source option for unchanged output.
- Added the active crop setting to the compact export summary above the action button.
- Kept preview frames at an exact 16:9 output ratio so 16:9 videos do not show side gaps.
- Fixed the compress button glow being clipped at the footer boundary.

## v7.1

**Released:** 2026-07-31

### Compression

- Added a dedicated **Lossless Trim** mode beside Advanced that preserves source streams with a fast, keyframe-aligned stream copy, hides unrelated settings, can remove all audio tracks without re-encoding the video, and falls back to normal compression when stream copying is incompatible. Trim boundaries snap outward to source keyframes, and exports prefer MP4 before using a validated source container.
- Size-based compression now offers Lossless Trim when the selected segment is estimated to fit the chosen target at the source bitrate; accepting the offer switches to less-precise keyframe trimming so the user can choose trim points again before exporting.

### Settings

- Added named settings presets alongside Autosave, with save, restore, delete, case-insensitive name replacement, and up to 20 persisted presets. Changing a compression or mode setting after restoring a preset returns the footer label to Autosave so it no longer implies the saved preset is active.

### UI

- Kept the persisted aspect-ratio crop selector visible in GIF Mode so switching workflows does not hide a crop that still applies to the export.
- Refreshed the website's Compress, Advanced, Lossless Trim, and GIF mode screenshots and added a dedicated Lossless Trim showcase section.
- Reorganized the export workflow around labeled Compress, Advanced, Lossless Trim, and GIF tabs, collapsed loaded videos into a compact file summary, kept the preset footer controls visible, placed trim controls directly beneath the preview, added target-aware summaries and action labels, and moved secondary timeline tools into an overflow panel.
- Stabilized the loaded-video layout, hid idle progress chrome, improved light-mode contrast, reduced the frame-snapshot overlay to a hover control, and constrained expanded keyboard shortcuts within the app window.

## v7.0

**Released:** 2026-07-28

### Features & Audio

- **EBU R128 Loudness Normalization**: Added optional audio loudness normalization (`-af loudnorm=I=-14:TP=0.0:LRA=11`) targeting a 0 dB True Peak limit to eliminate quiet audio without clipping or distortion.
- **Smart Multi-Track Audio Selection**: Automatically detects multi-track audio recordings (such as OBS or ShadowPlay multi-stream MP4s) and extracts/encodes only the primary audio stream with the most data, preferring the first stream on ties and reliably falling back to that first stream if discovery fails.
- **Aspect Ratio Cropping Presets**: Added aspect ratio crop options (`16:9`, `1:1` Square, `9:16` Vertical/Shorts, `4:3` Standard, `3:4`, `4:5`, `5:4`) prepended ahead of scaling filters in FFmpeg's video pipeline.
- **Native Aspect Ratio Detection & Filtering**: Detects the input video's native display aspect ratio and dynamically excludes matching crop presets from the selector dropdown to avoid redundant crop operations (e.g. excluding 16:9 for a 1920×1080 clip).
- **Frame Snapshots**: Added a 📷 **Snapshot** overlay button and `Cmd+Shift+S` / `Ctrl+Shift+S` global keyboard shortcut to extract full-resolution PNG frames at any playback position.
- **Integrated Snapshot Output Workflow**: Frame snapshot saving respects the user's configured output destination (Downloads, source clip folder, custom directory, or save prompt) and completion action (copies saved PNG to clipboard with reveal fallback, or reveals in file explorer).

### Integration

- **OS Taskbar & Dock Progress Bar**: Real-time encoding progress is now reflected on the OS taskbar/dock app icon (macOS Dock, Windows Taskbar button, Linux Unity launcher bar) so you can monitor compression progress while unfocused.
- **Native System Notifications**: Every in-app banner and error is mirrored in order as a matching desktop notification while vidcord is unfocused, using delivery paths that report failures consistently on Windows, macOS, and Linux. Clicking a notification now restores and focuses the vidcord window on every platform, and macOS builds now carry the stable app identity required for Notification Center authorization.
- Increased in-app banner opacity so notification text stays legible over the controls behind it.

### Performance

- Made GIF sizing progressive, kept Linux GPU discovery off the cold-import path, validated hardware encoders before first-run auto-selection, and remembered failed preview hardware-decode paths.
- Bounded compression cancellation and desktop helper processes, capped preview-frame cache memory by bytes, and invalidated generated preview clips when a same-path source is re-imported.
- Isolated high-frequency playhead movement from full-app React renders, preserved toast memoization, removed redundant FFmpeg setup probes, and started website release requests concurrently with platform detection.
- Removed unnecessary backdrop filters from opaque app controls and aligned the direct `dirs` dependency with Tauri's runtime version.
- Deferred cold encoder and GPU discovery until the interface is idle, while immediately restoring the last detected encoder capabilities.
- Encoder discovery now waits for a quiet startup/import window, and superseded FFmpeg preview-frame requests are terminated so the newest scrub position is not blocked behind stale work.
- Avoided redundant live-video seeks during playhead dragging and skipped expensive filmstrip generation when native preview seeking is available.
- New installs prefer an available H.264 hardware encoder, while saved encoder choices remain unchanged and failed hardware decode or encode paths fall back automatically.
- Long encodes run below normal process priority to keep the app and desktop responsive, and GIF exports use a short sizing sample to avoid unnecessary full-size retry passes.
- File imports cancel superseded FFprobe processes and cap metadata analysis at six seconds instead of leaving stale probes active.
- Ask-when-done saves use a same-filesystem hard-link publish path when possible, avoiding a second full output copy while retaining the safe copy fallback.
- Fixed Windows ask-when-done publishing so hard-linked output files can complete their durability sync instead of failing with an access-denied error.

### Preview

- FFmpeg filmstrips now start only after the first exact frame, decode keyframes into fewer lower-resolution thumbnails, and remain available as a fallback on Linux or when native preview loading fails.
- Preview frame, filmstrip, and fallback-clip jobs now enforce time and output-size limits instead of waiting indefinitely on a stalled FFmpeg process.
- Failed or stopped preview playback now preserves the current scrub position, while generated fallback clips remain autoplay-safe on WebKit instead of briefly starting and stopping.
- Replaying a preview after it reaches the trim end now restarts from the trim start instead of resuming at the out point.
- Long Linux filmstrips use eight representative frames, and fallback playback keeps only the latest generated clip in the webview to reduce FFmpeg work and memory copying.

### UI

- **Single Horizontal Line Advanced Controls**: Layout Advanced Mode controls (`Size`, `Resolution`, `Crop`, `FPS`, `Encoder`, `Mute`, `Norm`, `Info`) into a clean 5-column single horizontal row.
- **Icon-Only Audio Controls**: Updated `Mute` and `Norm` controls to compact 28px square icon-only SVG buttons with tooltips and accessible aria-labels.
- **Maxed-Out Active Waveform Icon**: The active audio normalization button displays a full-amplitude 5-bar waveform icon when enabled.
- **Memoized Controls Render Pipeline**: Added `audioNormalize`, `cropAspectRatio`, and dynamic `cropOptions` to `MemoizedSubtree` dependencies so control state updates instantly without re-rendering the trim timeline.
- Video imports now show an explicit “Reading video…” state, and missing FFmpeg uses the non-blocking in-app setup banner instead of an automatic system confirmation dialog.
- Trim controls use a tighter segmented layout and compositor-driven range/playhead motion to reduce layout work inside the glass timeline card. Unchanged import and settings controls are also skipped during trim-only renders.
- The timeline playhead now follows an actively moved trim handle in both directions instead of retaining a stale position when the handle reverses.
- Reduced glass-filter compositor cost, honored reduced-transparency settings across every glass control, and removed duplicate taskbar-progress and desktop-notification updates.

## v6.9

**Released:** 2026-07-23

### Setup

- **Reliable Windows FFmpeg detection**: vidcord now recognizes WinGet's FFmpeg aliases and package directory immediately after installation, even before the running app receives an updated PATH, and no longer reports a successful setup when either `ffmpeg` or `ffprobe` is still unavailable.

### UI

- **Discord-ready GIF exports**: a bottom-right GIF Mode switches the app to focused 10 MB Free and 50 MB Nitro Basic targets with selectable 15, 30, or Discord-safe maximum 50 FPS, removes unrelated video controls, and creates optimized animated GIF files with automatic size retries that preserve the chosen frame rate.
- **Long-video timeline controls**: the trim timeline can now show hours, minutes, and seconds, and its zoom range extends from 20× to 100× for more precise edits in long videos.
- **Direct trim-time entry**: Advanced Mode turns the timeline's start and end labels into editable fields that accept seconds or hours, minutes, and seconds.

### Compression

- **Source-bitrate exports**: leaving the Advanced mode size field empty now encodes at the source video's bitrate without enforcing a target file size.

### Website

- Refreshed the main and Advanced mode screenshots and added a dedicated GIF Mode showcase.

## v6.8

**Released:** 2026-07-16

### UI

- **Less intrusive playback controls**: Stop now appears only while hovering the preview during playback instead of remaining visible after Play retains focus.
- **Contained playback previews**: live video playback now stays clipped to the preview instead of painting artifacts over nearby output controls.
- **Clearer compression results**: successful compression messages now show the percentage reduction from the original file size without repeating the selected target size.
- **Richer import details**: imported videos now show source resolution, frame rate, codec, average bitrate, and length in a compact one-line summary, while the preview uses a single playhead-over-duration readout.
- **System-matched macOS title bar**: the native title bar now follows the current macOS Light or Dark appearance instead of remaining white in Dark Mode.
- **Flexible output completion**: compact, always-visible settings-style controls above Compress let you choose Downloads, the imported clip's folder, a remembered custom folder, or an after-compression save prompt. Completed files are copied to the system clipboard by default, with a reveal fallback if copying fails, or can always be revealed instead.
- **Feature idea credit**: output destination and completion action ideas were suggested by [wvbzy](https://github.com/wvbzy) ([WubzyFN on X](https://x.com/WubzyFN)).
- **Reliable folder selection**: custom output folders now open through the already-loaded native dialog API instead of failing when a deferred module cannot be fetched.

## v6.7

**Released:** 2026-07-15

### Updates

- **In-app update installer prompt**: update notices can now download the matching installer for the current platform to Downloads and open it directly, with a release-page fallback.
- **Safer update downloads**: update installers are streamed asynchronously to disk with size, completeness, and GitHub-published SHA-256 integrity checks, then published under a collision-safe filename without replacing an existing Downloads file, including on FAT, exFAT, and network filesystems without hard-link support.
- **Less intrusive update checks**: automatic GitHub release checks now wait until startup work has settled instead of competing with initial file loading and encoder detection.

### Compression

- **Race-free cancellation**: cancelling an encode now keeps the app in a cancelling state until FFmpeg exits, prevents overlapping compression jobs, and keeps stale cleanup from affecting a newer job.
- **Faster size correction**: strict-size compression now caps adaptive work at four full attempts for hardware encoders and two for CPU encoding, giving both the selected encoder and CPU fallback one measured bitrate correction instead of retrying as many as six times.
- **More resilient encoding**: hardware failures fall back to CPU even without a target-size retry, invalid command options are rejected early, malformed FFmpeg output is memory-bounded, and failed jobs are killed, reaped, and cleaned up consistently.
- **Collision-safe output files**: output names are atomically reserved before FFmpeg starts and remain owned across adaptive retries, preventing a late Downloads-file collision from being overwritten.

### Preview

- **Faster startup and file import**: encoder discovery now overlaps settings loading, native media loading begins while FFprobe validates the file, and probes request only the metadata vidcord uses.
- **Documented Linux preview limits**: Linux continues to use FFmpeg-generated frame and filmstrip scrub previews; live video scrubbing and trim playback remain disabled because WebKitGTK's playback path can crash the renderer on some systems.
- **Cancellable preview work**: obsolete frame, filmstrip, fallback-clip, and pending playback work is invalidated when a new file loads, compression starts, playback stops, or the preview unmounts.
- **Lighter filmstrips**: sparse seeking now starts at three minutes, and preview images scale to the actual display pixel ratio instead of always rendering at 2x resolution.
- **More stable preview caching**: duplicate clip replacements now keep exact cache accounting, while oversized clips no longer evict useful cached previews.

### FFmpeg Setup

- **Automated FFmpeg setup assistance**: Windows installers and first launch can offer package-manager FFmpeg installation while still keeping FFmpeg as a system dependency.
- **More accurate FFmpeg detection**: startup checks now require both `ffmpeg` and `ffprobe`, so missing `ffprobe` still shows setup help before video probing fails.
- **Faster startup detection**: GPU discovery now overlaps encoder enumeration where safe, skips unnecessary work when FFmpeg cannot launch, reuses that successful probe instead of spawning a redundant version check, and terminates stalled GPU, FFprobe, encoder, and VAAPI discovery commands at bounded deadlines.
- **Fixed Fedora AppImage detection**: system FFmpeg tools no longer inherit incompatible libraries bundled inside the AppImage, preventing false missing-FFmpeg errors on newer Fedora releases.

### File Opening

- **More reliable Open With routing**: file-open events now wait for the React listener to register before delivering cold-start, reload, or second-instance file paths.
- **Fixed Linux output reveal**: Browse File now launches desktop helpers without AppImage-bundled library paths, preventing host file managers from failing with incompatible GLib symbols.

### UI

- **Fixed app and preview sizing**: the main window now stays locked at 460×690, and preview/filmstrip thumbnails use a fixed 16:9 surface instead of resizing to content or source aspect ratio.
- **Accurate VideoToolbox labels**: macOS hardware encoders are now labeled for macOS instead of implying they are limited to Apple Silicon.
- **Safer file switching**: rapid file selections can no longer let an older probe replace the newest video, and unsupported drops leave the current selection intact.
- **More accessible controls**: the file picker is fully keyboard-operable, compression progress is exposed to assistive technology, update/encoder dialogs trap and restore focus correctly, and native Space/right-click behavior is preserved on interactive fields.
- **Restored liquid-glass window styling**: the app shell, cards, controls, footer, and light/dark palette once again match the established main-branch design while retaining the denser trim toolbar.
- **Clearer trim editing**: trim commands are grouped into an intuitive native toolbar with a recognizable magnet, honest zoomed/off-screen handles, undoable keyboard edits, and `?` shortcut help.
- **Fixed-size window layout**: standard and advanced controls continue to fit the 460×690 window without horizontal overflow, while the main-branch vertical scroll behavior remains available when platform title-bar space is tighter.
- **Readable encoder suggestions**: the advanced encoder dropdown now uses a fully opaque, content-sized surface so names remain visible without controls showing through.
- **Responsive trim previews**: dragging either the in or out handle keeps the thumbnail updated even when the WebView cannot seek the source directly or filmstrip generation is unavailable; on supported platforms, releasing a handle keeps the already-seeked video frame visible immediately while the exact FFmpeg fallback frame is generated in the background, and Play/Stop no longer reloads or clears that frame.
- **Selection-centered timeline zoom**: zoom buttons and Ctrl/Cmd-wheel zoom now focus the visible timeline on the current in/out range instead of the full clip midpoint.
- **Stable compression hover state**: the Compress Video button now keeps its gradient surface while hovering instead of flashing between gradient and solid-color paints.

- **More reliable preferences**: repeated settings changes now replace the persisted file atomically on Windows instead of failing after the first save.
- **Restored footer spacing**: version and link controls use the main-branch spacing, with Advanced Mode anchored at the opposite edge.

### Website

- **Live release download count**: the landing page now shows the aggregate GitHub release download total and falls back cleanly when the count service is unavailable.

### Build and Release

- **Stronger release safeguards**: CI now enforces frontend bundle-size budgets and high-severity npm audits on pull requests, validates structured data and the sitemap, rejects empty tagged changelog sections, pins the write-enabled release action, and prevents published tag builds from being cancelled by later pushes.
- **More reliable cross-platform builds**: Rust caches are isolated by compatible Linux runner and Windows target architecture, packaged artifacts use bounded retention without redundant recompression, site-only validation avoids installing the full app dependency tree, and source text uses consistent LF line endings across platforms.
- **Dependency hardening**: updated `anyhow` to 1.0.103 to resolve its `Error::downcast_mut()` soundness advisory.

### Documentation

- Updated the README, FFmpeg setup guide, website copy, structured data, and AI grounding files for package-manager FFmpeg setup and selectable encoder behavior.
- Corrected Discord tier, update-networking, package-size, trim-precision, retry-order, Linux compatibility, and encoder-selection claims across the README and website.
- Updated the README, website, structured data, AI grounding files, and contributor guidance to document Linux preview limitations and the FFmpeg-generated scrub-preview fallback.
- Aligned the public and maintainer documentation with bounded compression retries, race-safe cancellation, collision-safe output reservation, verified update downloads, and website network behavior.

## v6.6

**Released:** 2026-07-04

### Preview

- **Reimplemented video preview**: the preview system has been rebuilt around source-shaped playback, live scrub updates, display-sized thumbnails and filmstrips, and a more accurate trim playback loop.
- **Sharper preview frames and filmstrips**: trim previews now request images sized to the rendered preview pane, including HiDPI displays, instead of using fixed low-resolution thumbnails.
- **More reliable preview generation**: preview frames and filmstrips try FFmpeg hardware decode first and automatically retry with software decode when hardware acceleration fails.
- **Faster long-video filmstrips**: videos over 10 minutes now use sparse frame seeks and lower frame counts so loading long clips does less upfront thumbnail work.
- **Hardware-accelerated preview clips**: generated scrub preview clips now try platform H.264 hardware encoders where available before falling back to `libx264`.
- **Playhead-aware fallback preview clips**: generated fallback preview clips now start from the current playhead and stay bounded to a short preview window so long selections do not generate huge in-memory clips.

### UI

- **Auto-fitting compact window**: the main window now starts at 460×690, keeps a fixed width, and automatically adjusts height to fit content and the available monitor space while saved window state restores position only.
- **Tighter settings layout**: target, FPS, and encoder controls now use fixed-width sizing where needed so the standard and advanced rows fit cleanly in the compact window.
- **Cleaner shortcut help**: the trim shortcut reference is now a hover/focus popover so it no longer expands the timeline layout.
- **Safer encoder warning tooltip**: the H.265 compatibility tooltip now opens above the encoder row and layers over neighboring controls reliably.

### Documentation

- Refreshed the website screenshots with corrected compact-window captures.
- Updated the README, website copy, structured data, and AI grounding files for scrub preview and preview-from-playhead behavior.

### Internal

- Preview frame cache keys now include requested output dimensions, and preview clip cache keys include the source file path and bounded time window to avoid stale preview reuse across files or display sizes.
- Rust audit ignores now include the current upstream `quick-xml` advisories that are blocked on the Tauri/plist dependency chain.

## v6.5

**Released:** 2026-07-01

### Compression

- **Output FPS controls**: standard mode can leave frame rate unchanged or cap output at 24, 30, or 60 FPS, with options above the source frame rate hidden. Advanced mode accepts a custom FPS value or an empty field shown as Off for no change.
- **Updated output metadata**: compressed video comments now point to `vidcord.app`.

### UI

- **Compact H.265 warning**: the H.265 compatibility warning now appears behind a hover/focus warning icon instead of taking up space as inline text.

### Documentation

- Updated the README, website copy, structured data, and AI grounding files for the new FPS controls.

---

## v6.4

**Released:** 2026-06-23

### Compression

- **Strict target-size verification**: finished outputs are measured against the selected size limit. Oversized results are removed and retried automatically.
- **Smarter retry order**: if the first attempt misses the target, vidcord now tries `libx264` CPU encoding at the original bitrate before stepping down through 80%, 70%, and lower safety levels with the original encoder and CPU fallback.
- **Clearer progress and results**: progress now shows the current attempt number, encoder, bitrate, and ETA. Success reports the final output size; failure reports the smallest oversized result.

### Encoders

- **Advanced encoder autocomplete**: replaced the browser datalist with a keyboard-friendly menu that filters installed encoders, keeps inline completion, and avoids horizontal overflow in the fixed-size window.
- **H.265 grouping**: normal-mode encoder choices now group H.264 and H.265 options separately, with a compatibility warning when an HEVC encoder is selected.

### Preview

- Fixed preview race conditions so stale frame loads are ignored when switching files or scrubbing quickly.

### Build

- Tightened TypeScript and CI configuration for cleaner release checks.
- Updated frontend and Rust transitive dependencies to clear release audit advisories.

---

## v6.3

**Released:** 2026-04-25

### Encoders

- **H.265 / HEVC support**: `libx265` (CPU) and the hardware variants `hevc_nvenc`, `hevc_amf`, `hevc_qsv`, `hevc_vaapi`, and `hevc_videotoolbox` now appear directly in the normal-mode encoder dropdown. Hardware encoders are gated on the same vendor / VAAPI-device detection as their H.264 counterparts and are only listed when the installed FFmpeg actually exposes them.

### Visual

- **Dropdown readability on Windows**: option lists in the encoder, target, snap, and resolution dropdowns now render with an explicit opaque background and text colour. The native popup ignores `backdrop-filter`, so on Windows the transparent select previously fell back to system colours and rendered options as white-on-white.
- **Solid window background**: `--bg` is now fully opaque and the body no longer carries a transparent background, eliminating desktop bleed-through after the v6.2 transparency fix.

### Update checker

- The 6-hour throttle now advances on update-check failure as well as success, so a transient network error no longer causes every subsequent app launch to refire the request immediately.
- Banner dismissal persists across launches: dismissing the "Version X available" banner skips it until a newer release appears.
- Update-check failures are routed through the rotating log so opaque "no banner" reports are diagnosable.
- The GitHub API request now includes `CARGO_PKG_VERSION` in its User-Agent.

### Documentation

- Rewrote `README.md` to production standards: badges, table of contents, hero screenshot, feature list grouped by capability, per-platform install table, FFmpeg setup, usage walkthrough, keyboard shortcuts, hardware-encoder matrix, build-from-source and CI notes, troubleshooting, and contributing guidelines.
- README also tuned for search and LLM retrieval: keyword-rich H1, "At a glance" facts block, supported-input-formats list, FAQ section, and descriptive screenshot alt text.
- Added MIT license at the repo root with a corresponding README section noting that FFmpeg remains a separate system dependency under its own terms.

---

## v6.2

**Released:** 2026-04-23

### Trim UX improvements

- **Draggable playhead**: the playhead can now be grabbed and dragged directly on the timeline in addition to click-to-seek.
- **Free-roam playhead**: playhead is no longer clamped to the trim range — it moves freely across the full clip duration, matching Premiere Pro's model. Trim handles define the export region only.
- **I / O shortcuts**: press `I` or `O` to stamp the trim start or end handle to the current playhead position; dedicated In / Out buttons flank the time labels for mouse users.
- **Shortcuts panel**: press `?` to open a full cheat-sheet of every keybinding; `Esc` or backdrop-click dismisses.
- Fixed ref-staleness bug where rapid undo/redo and pointer drags could read stale `startTime` / `endTime` values during scrubbing.

### Visual

- Removed `backdrop-filter` blur / saturation from the app window (`#root`). The liquid-glass Mica effect has been stripped; the window now renders with a solid background.

---

## v6.1

**Released:** 2026-04-20

### macOS Tahoe Liquid Glass UI

- Restyled the entire interface to match the macOS Tahoe liquid glass design language: semi-transparent surfaces with `backdrop-filter` blur + saturation, white glass-edge borders, inset top-highlight, and layered shadows.
- Window is now transparent so the OS desktop wallpaper shows through the frosted glass shell.
- Accent color updated to macOS blue (`#0A84FF` dark / `#007AFF` light); font switched to `-apple-system / SF Pro Text`.
- Larger border radii (12 / 8 / 6 px) throughout; toggle switches match the macOS pill style.
- Compress button gets a gradient blue fill with ambient glow; cancel state gets a red-tinted glass treatment.
- Video preview container, overlay play/stop buttons, time badges, and toast notifications all carry the glass `backdrop-filter` treatment.

### Trim UX overhaul

- **Scrubbing**: click or drag anywhere on the timeline to move the playhead; click inside the selected range without dragging seeks rather than no-ops.
- **Persistent playhead**: playhead is visible whenever a video is loaded, not only during playback. Resuming picks up from the last scrubbed position.
- **Handle polish**: handles bumped to 18 px with hover/active scale-up and accent glow on the focused handle. Double-click a handle to snap it to 0 % / 100 %.
- **Floating time chip**: a live timestamp floats above the handle being dragged.
- **In / Out buttons**: next to the time labels; work whether playing or paused since I / O operate on the persistent playhead.
- **Snap tick marks**: render on the track when snap is active; auto-hide when the view is too dense to be useful.
- **Minimap**: appears above the main timeline when zoomed in — shows the full video with trim range, viewport window, and playhead. Click or drag to pan.
- **Shortcuts overlay**: press `?` or click the footer button to open a cheat-sheet of every keybinding; `Esc` or backdrop-click dismisses.
- Timeline zoom up to 20×; Shift + `,` / `.` nudges the active handle by one frame.

### Keyboard shortcuts (new / expanded)

| Key             | Action                                |
| --------------- | ------------------------------------- |
| `Space`         | Toggle play / stop                    |
| `,` / `.`       | Step 1/30 second backward / forward   |
| `J` / `K`       | Jump playhead to trim start / end     |
| `[` / `]`       | Nudge trim start / end                |
| `I` / `O`       | Set trim in / out to current playhead |
| `Shift + Arrow` | Fine-nudge active handle by one frame |
| `R`             | Reset trim to full duration           |
| `?`             | Open shortcuts overlay                |

### Performance

- **Filmstrip pre-generation**: on file load a single FFmpeg pass extracts ~60 evenly-spaced JPEG frames. Scrubbing shows the nearest filmstrip frame instantly (0 ms) instead of spawning a new FFmpeg process per seek; the exact frame is fetched as a refinement after 80 ms.
- **Frame cache**: 20-entry LRU cache in the backend so scrubbing back over recently-seen positions returns immediately.
- **Hardware decode for previews**: `-hwaccel auto` added to single-frame extraction and filmstrip generation, activating VideoToolbox / DXVA2 / VAAPI where available.
- **Encoder presets**: encoder-specific `-preset` flags now set at compression time (`libx264/libx265 → fast`, `nvenc → p4/hq`, `qsv → veryfast`, `amf → quality=speed`). Previously the backend used encoder defaults (medium / slow), which was slower than necessary at a fixed target bitrate.
- **Encoder detection cache**: `get_available_encoders()` is now memoised behind a `Mutex<Option<Vec>>`. Skips re-running `ffmpeg -encoders` on every call; invalidated automatically after a successful FFmpeg install.
- **Playhead polling eliminated**: replaced the 80 ms `setInterval` poll with a `PreviewPane → onTimeUpdate` callback driven by the media element's native `timeupdate` event, stopping the main thread from waking ~12.5× / s while paused.
- **IPC parallelism**: `resolve_output_path` and `get_vaapi_device` now run in `Promise.all` on compression start, saving one round-trip.
- **Probe caching**: FFmpeg probe results are cached per file path to avoid redundant re-probes.
- **Window state persistence**: window position and size are restored between launches via `tauri-plugin-window-state`.

### Dependencies

- `rustls-webpki` bumped; Tauri-upstream advisories added to audit ignore list.

---

## v6.0

**Released:** 2026-04-12

vidcord has been fully rewritten from Python + PyQt6 to **Tauri (Rust + React)**. This is a ground-up rebuild — not an incremental update.

### Core changes

- **New runtime**: Replaced PyInstaller + Python with a native Tauri binary. No Python interpreter, no PyQt6, no bundled runtime.
- **Smaller installer**: ~10 MB vs ~80 MB — Tauri uses the OS WebView (Edge on Windows, WebKit on macOS/Linux) instead of bundling one.
- **Faster startup**: Near-instant launch; hardware detection and settings load happen in the background.
- **Rust backend**: All FFmpeg orchestration, file I/O, GPU detection, settings, and update checking are now in Rust.
- **React frontend**: UI rebuilt in React + TypeScript with a Fluent Design stylesheet.

### New features

- **Video playback preview**: Play the trimmed segment in-app before compressing (Windows + macOS; disabled on Linux due to WebKit limitations).
- **Linux VAAPI hardware acceleration**: Added `h264_vaapi` encoder support alongside NVIDIA, AMD, Intel, and Apple Silicon.
- **Apple Silicon VideoToolbox**: Native `h264_videotoolbox` encoder on M-series Macs.
- **ARM64 support**: New aarch64 installers for Windows (NSIS) and Linux (AppImage); macOS ships as a universal binary.
- **Single-instance enforcement**: Opening a second instance forwards the file to the existing window instead of launching a duplicate.
- **Settings persistence**: Remove Audio, advanced mode values, and encoder selection are saved across sessions.
- **Auto-increment output**: Output is saved to `Downloads/<name>-vidcord.mp4`; if that name is taken, `-1`, `-2`, etc. are appended instead of overwriting.
- **Trim frame preview**: Live thumbnail updates as you drag the trim sliders.
- **File associations**: `.mp4`, `.avi`, `.mov`, `.mkv`, `.flv`, `.wmv`, and `.webm` registered with the OS so "Open with vidcord" works from Explorer/Finder.
- **Update checker**: Background GitHub release check with proper semver comparison, respecting a user-configurable cadence.
- **Error boundary & toasts**: Frontend crashes surface as a recoverable error instead of a blank window, and notifications use a non-blocking toast system.

### Installers

- **Windows**: NSIS installer (x86_64 + aarch64), replacing the previous Inno Setup script.
- **macOS**: Universal `.dmg` containing both aarch64 and x86_64 slices.
- **Linux**: `.AppImage` for x86_64 and aarch64.

### Platform fixes

- **Windows**: `CREATE_NO_WINDOW` on every FFmpeg/probe invocation (no console flash); fixed WebView2 `AbortError` on seek; `explorer /select` handles paths with spaces and the `\\?\` extended-length prefix.
- **macOS**: Fixed "Open With" cold-launch race condition; Apple Events file delivery via `RunEvent::Opened`; installer hard-locked to `/Applications`.
- **Linux**: Fixed GStreamer/GIO module errors in the AppImage; KDE Plasma white-window rendering; LXQt/minimal-WM startup; Wayland + X11 compatibility.

### Removed

- Python source (`vidcord.py`), `requirements.txt`, PyInstaller specs, and all legacy build scripts.
- Old Linux platform scripts (`build_appimage.sh`, Debian/Fedora/Arch packaging).
- `verify_bitrate.py`, `benchmark_startup.py`, `debug_encoders.py`, and other `tools/` debug scripts.

## v5.6

**Released:** 2026-02-10

### Highlights

- Added Advanced Mode for custom target size, resolution, and encoder settings.
- Added in-app playback preview for the selected trim region with audio and play/stop controls.
- Improved preview documentation, advanced-settings layout, and release/update fixes.

## v5.5

**Released:** 2026-01-21

### Highlights

- Added Windows ARM64 build support and hardened installer filename and release-build handling.
- Improved Linux VAAPI discovery, device selection, AMD memory handling, AMF support, logging, and FFmpeg path detection.
- Optimized startup and fixed preview reliability issues.

## v5.4

**Released:** 2026-01-13

### Highlights

- Improved Linux hardware-encoder detection and release reliability.

## v5.3

**Released:** 2026-01-13

### Highlights

- Added Linux hardware acceleration and improved Linux build support.
- Added macOS Finder "Open With" integration and fixed macOS encoder/context-menu behavior.
- Refreshed the cross-platform build and documentation workflow.

## v5.2

**Released:** 2025-12-20

### Highlights

- Added Linux x86_64 and ARM64 build outputs.
- Fixed GPU detection and continued the cross-platform packaging and release workflow.

## v5.1

**Released:** 2025-12-18

### Highlights

- Migrated the desktop UI from PyQt5 to PyQt6 and expanded native builds to Windows, macOS, and Linux.
- Added lazy startup, background hardware detection, GPU-aware encoder selection, and platform-specific packaging.
- Improved output naming, macOS encoder handling, Linux build support, and release automation.

## v5.0

**Released:** 2025-12-02

### Highlights

- Added macOS support and a Fluent Design interface across the desktop app.
- Added asynchronous preview generation to keep the UI responsive.
- Improved settings persistence, packaging, and the five Discord-oriented size presets.

## v4.9

**Released:** 2025-11-21

### Highlights

- Added the modern Fluent Design interface.
- Added audio removal, trimming, hardware encoder support, progress/ETA reporting, and Windows Explorer integration.

## v4.8

**Released:** 2025-05-21

### Highlights

- Refined the Discord target presets, including the 10 MB free tier, legacy 25 MB option, 50 MB, 100 MB, and 500 MB targets.
- Improved context-menu integration, packaging, screenshots, and documentation.

## v4.7

**Released:** 2025-05-06

### Highlights

- Tightened bitrate limiting for target-size exports.
- Updated release packaging and product documentation.

## v4.6

**Released:** 2025-04-20

### Highlights

- Added the 10 MB target and support for the 100 MB Clips Bypass preset.
- Improved bitrate calculation, target-size handling, and preview suggestions.

## v4.5

**Released:** 2025-02-28

### Highlights

- Fixed platform compatibility issues and improved output-location handling.
- Updated the Windows packaging and release workflow.

## v4.4

**Released:** 2025-01-23

### Highlights

- Improved startup and post-import window focus behavior.
- Refined target-size encoding and Windows release metadata.

## v4.3

**Released:** 2025-01-10

### Highlights

- Refreshed screenshots and documentation.
- Updated release metadata and packaging.

## v4.2

**Released:** 2024-12-07

### Highlights

- Added automatic hardware-encoder selection with CPU fallback.
- Reworked preview-frame extraction around FFmpeg and improved encoder labels and output controls.
- Added PyInstaller packaging metadata and cleaned up runtime dependencies.

## v4.1

**Released:** 2024-09-03

### Highlights

- Fixed process-launch flags across platforms to prevent console flashes.
- Improved the release packaging workflow.

## v4.0

**Released:** 2024-08-15

### Highlights

- Added slider-based trimming with a live preview of the selected segment.
- Added stronger duration/error handling and FFmpeg setup guidance.
- Improved the Windows installer and context-menu packaging.

## v3.9

**Released:** 2024-08-14

### Highlights

- Fixed Windows context-menu registration and installer packaging.

## v3.8

**Released:** 2024-08-13

### Highlights

- Refined Windows context-menu assets and release packaging.
- Updated documentation and added the context-menu screenshot.

## v3.7

**Released:** 2024-08-13

### Highlights

- Added an icon to the Windows context-menu entry.
- Refreshed screenshots and installer metadata.

## v3.6

**Released:** 2024-08-13

### Highlights

- Fixed application behavior and updated the Windows installer configuration.

## v3.5

**Released:** 2024-08-13

### Highlights

- Refined the Windows installer script and release packaging.

## v3.4

**Released:** 2024-08-13

### Highlights

- Added visible encoding progress and ETA reporting.
- Added the first Windows installer script and refreshed the application icon/documentation.

## v3.3

**Released:** 2024-08-12

### Highlights

- Added ETA reporting during compression.

## v3.2

**Released:** 2024-08-12

### Highlights

- Added an encoding progress bar.
- Improved the Windows context-menu import workflow and documentation.

## v3.1

**Released:** 2024-08-12

### Highlights

- Fixed application behavior and added Windows context-menu registration.
- Refreshed screenshots and release assets.

## v3.0

**Released:** 2024-08-12

### Highlights

- Expanded the app to four Discord-oriented quality presets, including 100 MB/1080p and 500 MB/native output.
- Added improved context-menu support, hardware/software encoder choices, trimming, and packaging updates.

## v2.0

**Released:** 2024-08-09

### Highlights

- Refined the encoder-selection workflow and hardware/software encoder support.

## v1.9

**Released:** 2024-08-09

### Highlights

- Expanded encoder support and stabilized overwrite behavior for output files.

## v1.8

**Released:** 2024-08-09

### Highlights

- Added encoder selection and safer output overwrite handling.

## v1.7

**Released:** 2024-08-09

### Highlights

- Added bitrate improvements and refined hardware/software encoder choices.

## v1.6

**Released:** 2024-08-07

### Highlights

- Added Windows Explorer "Compress with vidcord" integration.
- Refined file-import behavior so the app regains focus after opening a video.

## v1.5

**Released:** 2024-08-07

### Highlights

- Added system-argument handling for opening files through the operating system.

## v1.3

**Released:** 2024-08-07

### Highlights

- Added the application window icon.

## v1.2

**Released:** 2024-08-07

### Highlights

- Added editable trim start and end times.
- Added an encoder dropdown and updated the application documentation.

## v1.1

**Released:** 2024-08-07

### Highlights

- Added duration editing for the output clip.

## v1.0

**Released:** 2024-08-06

### Highlights

- Initial public release: a Python/PyQt5 desktop app for compressing videos under Discord's size limits with FFmpeg.
- Added drag-and-drop and file-dialog imports, 25 MB/480p and 50 MB/720p presets, and output-file reveal in File Explorer.
