# Source map and verification guide

This guide describes the current implementation on the `8.0` development branch.
Use [AGENTS.md](../AGENTS.md) for contribution rules, [README.md](../README.md)
for product usage, and [package.json](../package.json) for runnable commands.
Historical release notes are preserved in [CHANGELOG.md](../CHANGELOG.md).

## Runtime entry points

[main.tsx](../src/main.tsx) checks for `__TAURI_INTERNALS__`, lazily mounts the
native `App` or browser `WebApp`, and wraps either in `ErrorBoundary` and
`Suspense`. [Desktop builds](../scripts/build-desktop.mjs) exclude the browser import
at compile time. [Postprocessing](../scripts/prune-desktop-dist.mjs) still
guards against browser assets and prepares the desktop HTML.

| Area                        | Implementation and responsibility                                                                                                                                                                           |
| --------------------------- | ----------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| Native UI                   | [App.tsx](../src/App.tsx): import ownership, modes, output preparation, batch orchestration, completion actions, updates, presets, and dialogs; [useDesktopWindowSizing.ts](../src/hooks/useDesktopWindowSizing.ts): monitor-aware layout sizing |
| Native compression hook     | [useCompression.ts](../src/hooks/useCompression.ts): command/event boundary, progress state, cancellation, bitrate/dimension helpers                                                                        |
| Native settings             | [useSettings.ts](../src/hooks/useSettings.ts), [settingsPresets.ts](../src/settingsPresets.ts), [settings.rs](../src-tauri/src/settings.rs): normalization, migration, debounced saves, durable replacement |
| Native capability discovery | [useEncoders.ts](../src/hooks/useEncoders.ts), [encoders.rs](../src-tauri/src/ffmpeg/encoders.rs), [gpu.rs](../src-tauri/src/gpu.rs): cached discovery and bounded hardware validation                      |
| Desktop host                | [main.rs](../src-tauri/src/main.rs) initializes X11 threading before GTK on Linux; [lib.rs](../src-tauri/src/lib.rs) handles platform setup, plugins, commands, file-open delivery, theme, and page-load cleanup |
| Browser shell               | [WebApp.tsx](../src/web/WebApp.tsx): product page, deferred editor, drop forwarding, feedback, and support                                                                                                  |
| Download story              | [DesktopUpgrade.tsx](../src/web/DesktopUpgrade.tsx), [desktopDownloads.ts](../src/web/desktopDownloads.ts): platform/architecture/distribution selection, GitHub assets, Linux install dialog, Shields download count |
| Browser editor              | [WebEditor.tsx](../src/web/WebEditor.tsx), [WebTrimTimeline.tsx](../src/web/WebTrimTimeline.tsx): file/metadata ownership, mode controls, preview, trim history, queue, export delivery                     |
| Browser export              | [exportPlan.ts](../src/web/exportPlan.ts), [webExporter.ts](../src/web/webExporter.ts), [ffmpegEngine.ts](../src/web/ffmpegEngine.ts): arguments, adaptive passes, owned worker sessions                    |

## Desktop media lifecycle

1. File picker, folder picker, drops, CLI arguments, macOS and Linux file-manager
   Open With, and second-instance launches converge on import expansion. Linux
   packages install video/folder associations; AppImages register them per user
   on first launch through [desktop_integration.rs](../src-tauri/src/desktop_integration.rs). The
   backend scans the MP4/MOV/MKV/AVI/WebM/FLV/WMV extension allowlist
   recursively, deduplicates videos, skips discovered directory links, and
   reports unreadable/skipped items. A scan stops at
   100,000 entries; `truncated` and `superseded` results must remain visible as
   incomplete. See [files.rs](../src-tauri/src/commands/files.rs) and
   [importSummary.ts](../src/importSummary.ts). Paste Video also routes through
   import expansion. It opens copied file paths directly and stages clipboard
   video data up to 512 MiB in a temporary file. Each transfer uses ordered
   chunks of up to 4 MiB. For single and batch exports, Clip folder uses Downloads
   for paths owned by `StagedClipboardVideos`. Copied files keep their original
   directory. Latest Recording searches dedicated capture folders,
   then the system video folder and its immediate subfolders. On macOS, the
   final fallback scans the top level of Pictures and Desktop.
2. [ffmpeg.rs](../src-tauri/src/ffmpeg.rs) probes media through generation-owned,
   bounded FFprobe children. Batch probing runs at most two children together.
   Imported metadata includes display dimensions, bitrate, frame rate, audio
   streams, pixel format, and color transfer. Stale work cannot update a new
   selection.
3. [PreviewPane.tsx](../src/components/PreviewPane.tsx) uses HTML video on all
   platforms. Windows and most macOS sources use scoped Tauri asset URLs. Linux uses
   [preview_source.rs](../src-tauri/src/preview_source.rs) to serve original
   bytes over loopback with range requests, exact Host validation, scope checks,
   random capability URLs, and file identity checks. Registrations are revoked
   on release/reload, capped at 16, and requests at eight concurrently. This is
   also used on macOS for supported MKV inputs, where FFmpeg copies video to a temporary MP4 and retries with AAC if audio stream
   copy fails. Export uses the original file. The player retains the latest request
   while the decoder is busy, including across repeated drags. Drag updates can use an approximate
   media seek when supported. Pointer release queues the exact final time.
4. [compression.rs](../src-tauri/src/commands/compression.rs) owns the encode
   job, its children, output reservation, retries, size measurements, and native
   taskbar/Dock progress. Cancelling retains ownership until child termination;
   it must not free the UI to start a conflicting job prematurely.
5. Direct output paths are advisory until an atomic create-new reservation
   succeeds. Ask when done uses staged output and a later save dialog; Batch
   asks for one destination directory. Publication validates staged paths,
   flushes output, and cleans partial files. User-approved single-file save
   publication and collision-safe batch publication have separate paths. Unix
   staging directories are per-user, mode `0700`, and created relative to held
   directory handles with no-follow opens after ancestor ownership/permission
   checks; symlinked path components are rejected without changing the target.
   Windows staging uses the per-user temporary directory ACL.
6. Completion can copy, reveal, or leave files saved. Copy failures fall back
   to reveal. Windows uses native shell/CF_HDROP APIs; macOS uses NSWorkspace
   and NSPasteboard; Linux uses FileManager1 with folder-opening fallback and
   a dedicated GTK clipboard-owner process that can continue serving copied files after
   the app exits. Close after export is independent and requires success.

### Encoding modes and boundaries

Compress and Advanced re-encode into MP4; normal output includes a vidcord
metadata comment and faststart. Audio selections map to separate AAC streams
at 128 kbps each, with each stream included in the video bitrate budget. The
track picker can instead mix the selected tracks into one stream with an
`amix` filter graph (`normalize=0`, `duration=longest`), which
budgets as a single 128 kbps stream. Peak normalization measures all selected
tracks in one pass over the export range, then adjusts each gain before mixing.
Every mix applies `volume=1/N` after summing N tracks, even when normalization
is off. The divisor stays fixed when a shorter track ends. Preview enables
only the first selected track when the platform exposes track selection.
[Audio selection helpers](../src/audioTracks.ts) prefer the first track unless
a later track's estimated data score is at least 20% greater.

Target-size exports measure results and use bounded oversize and underfill
correction. Desktop single and batch video encodes under 30 seconds skip
the preliminary sample. The full-output checks and retry limits still apply.
Animated exports have separate sampling rules. Hardware validation uses one
320×240 frame because some AMF drivers reject 64×64 inputs.
Sampling, hardware-decode fallback, CPU fallback, and private
candidate outputs are implemented in `compression.rs`. Keep the best fitting
result if refinement fails. Temporary candidates use private directories;
Windows uses the per-user cache, and Unix validates ancestor ownership,
permissions, and applicable macOS ACLs before staging. Do not replace these
rules with predictable writable sibling paths or unchecked cross-volume moves.

Deep-color video is converted to `yuv420p` for normal video encoding. PQ/HLG
sources are tone-mapped to SDR BT.709 only if both `tonemap` and `zscale` are
available. Plain format conversion preserves source color tags. When a known source
frame rate is reduced, FFmpeg drops frames before color conversion. Filter availability
probes are cached and invalidated after FFmpeg installation.
This does not imply browser HDR parity or HDR preservation.

Lossless Trim discovers keyframes, snaps trim bounds outward, and stream-copies
all source streams (or drops audio with `-an`). Desktop tries MP4, then a
validated source container, then normal compression. It does not add the
re-encoding metadata comment or apply crop/FPS/color filters. Browser copy
uses MP4/MOV/MKV/WebM according to the source extension, or MP4 otherwise;
it has no matching desktop container-fallback sequence.

GIF and WebP have shared 5/10/20 MB presets at 15/30/50 FPS. GIF creates its
palette in a separate pass; WebP uses `libwebp_anim` without a palette. Native
Batch supports Compress MP4 only, at most two encodes concurrently, and switches
to serial scheduling on recognized hardware/session contention.

## Browser engine and delivery

The page renders before loading FFmpeg. After readable metadata is available,
`WebEditor` warms the encoder; export and keyframe discovery also ensure it is
loaded. The installed `@ffmpeg/core` package supplies the fixed WASM build;
no system FFmpeg is used. Normal video encoding uses `libx264` (`superfast`
on mobile and `veryfast` otherwise).

Inputs are capped at 512 MiB each, displayed as “512 MB”; Batch accepts up to
12 files, processes them sequentially with a shared full-duration Compress
profile, and isolates failures. Browser metadata depends on the media decoder;
[webMedia.ts](../src/web/webMedia.ts) estimates bitrate and reads exposed audio
tracks. Exact codecs and frame rates may be unavailable. Standard FPS options
are filtered only when the source rate is known; Advanced accepts positive FPS
up to 240. [webSettings.ts](../src/web/webSettings.ts) normalizes current
settings under `vidcord.browser.settings.v2`, with a v1 fallback. There are no
named browser presets.

The hosted page requests cross-origin isolation through its response headers.
The engine selects the multithreaded WASM core when isolation is available and
the single-threaded core otherwise.

Engine sessions mount input read-only using WORKERFS and use generated internal
names. Load cancellation has a generation token and a two-minute deadline.
Worker requests have a four-minute silence watchdog covering encoding, input
mounts, and output reads. A stalled worker is torn down, with one automatic
export retry shared across phases. The hosted gzip payload decompresses as it
streams into a WASM blob. Keyframe discovery is limited to 60
seconds and 100,000 keyframes. File-identity weak caches avoid sharing metadata
between distinct files with matching names and sizes.

Browser audio compatibility retries can skip normalization or remove unsupported
audio, reporting that outcome. All successful outputs trigger browser downloads.
Single-file Advanced, Lossless Trim, and GIF/WebP additionally attempt a browser
clipboard write for blobs up to 8 MiB with a two-second deadline. Compress and
Batch skip this convenience; it is not the native file-copy completion setting.
Exports estimated above 256 MiB ask for confirmation because of browser memory
pressure. Structured FFmpeg reports supply output time, frame count, speed, and
bytes. Phases without a usable measurement show elapsed time and indeterminate
progress. The first encode receives most of the bar, with the rest reserved
for size retries, checks, and delivery. Trims starting eight seconds or later
use input seeking when the WASM probe identifies H.264, HEVC, or VP9. Other codecs decode
from the start where accurate re-encoding depends on initial stream headers.
Mobile exports limit optional quality-fill passes within the chosen size cap.

## Feedback, notifications, and network use

Compression never uploads selected video. Network operations include loading
site assets, public GitHub release metadata/downloads, the Shields count, and
feedback explicitly submitted by the user.

The desktop [FeedbackDialog](../src/components/FeedbackDialog.tsx) collects a
report through [feedback.rs](../src-tauri/src/commands/feedback.rs): app/system
information, a description capped at 8 KiB, and 100 log lines in the submitted
body. Its private local copy includes up to 500 log lines. Successful endpoint
submission triggers best-effort deletion; failure retains the copy for the
user-selected email fallback. Copies older than seven days are swept when
another report is collected. Logs can contain local filenames and diagnostics.

The website [feedback form](../src/web/FeedbackSection.tsx) accepts up to 5,000
characters and adds the page URL, user agent, and language. Both frontends use
[feedback.ts](../src/feedback.ts); the website posts through browser fetch, while
desktop submissions use the native HTTP client. The separate
[Worker](../workers/feedback/README.md) forwards text through Resend; its public
shared token is not a private credential. Website failures display an error;
the desktop dialog also provides a manual mail-app fallback.

[useToasts.ts](../src/hooks/useToasts.ts) serializes matching native notifications.
The backend checks window focus before delivery and handles activation without
blocking the delivery queue. macOS development has an AppleScript fallback;
bundled builds use Notification Center with ad-hoc signing. This does not claim
Developer ID signing or notarization.

## Website source, generated output, and deployment

Edit product content in `src/web/`, metadata/JSON-LD in root `index.html`, and
static marketing/crawler resources under `site/`. Run `npm run web:build` to
stage a Vite manifest build, add browser static dependency and hero-image hints,
compress WASM as `.wasm.gz`, and replace only `site/assets`, `site/icon.png`,
and `site/index.html`. It preserves the marketing and crawler files and removes
the historical `site/app` output. Generated assets must accompany relevant
source changes; do not hand-edit hashed files.

[wrangler.jsonc](../wrangler.jsonc) serves `site/`; the existing GitHub-connected
site deploy publishes from `main`. The Actions site workflows validate output;
they do not contain a deployment command. Custom-domain configuration is outside
the root config. Feedback has its own Worker config and deployment.

[site/\_headers](../site/_headers) applies CSP, allows only required external
connections, and gives content-hashed assets immutable cache headers. It marks
`llms.txt` and `llms-full.txt` as noindex/follow while leaving them crawlable.
[site/\_redirects](../site/_redirects) maps `/index.html`, `/index`, `/app`, and
`/app/` to `/`. `#download` and `#web-editor` are anchors on the same page.
The manifest is not an offline service worker; a cold browser visit still needs
the site and encoder assets to load.

## Packaging, releases, and updates

[tauri.conf.json](../src-tauri/tauri.conf.json) defines the initial native window,
CSP, scoped media, associations, package dependencies, and NSIS FFmpeg offer. The desktop
[window sizing hook](../src/hooks/useDesktopWindowSizing.ts) keeps Compress at its traditional
size when the display permits and fits it to smaller work areas. Other modes measure a hidden
copy of the controls and adjust their layout and height for scaling and native decorations.
Each sizing pass reads the window size, position, and monitor in one
[window_geometry call](../src-tauri/src/commands/app.rs) on the UI thread so that GTK
work-area queries stay on the owning thread.
Stable sizing resets when the native work area changes; if native monitor lookup is unavailable,
the fallback screen dimensions also identify the sizing area. Each sizing pass clamps the outer
window position to the known work area even when the current size is already settled. If neither
layout fits vertically, the root scroll area keeps the remaining controls reachable.
The sizing hook measures the compact arrangement only when needed and uses resize
observations for layout changes caused by trim readouts. The desktop HTML preloads
the desktop route and its stylesheet. Encoder discovery waits for an initial quiet
period and runs once per mount, with an explicit refresh after FFmpeg installation.
[build.yml](../.github/workflows/build.yml) builds Windows x64/ARM64 NSIS, macOS
universal DMG, and Linux x64/ARM64 AppImage, DEB, and RPM. Tag builds additionally
repack the two DEBs as native Arch/Arch Linux ARM `vidcord-bin` packages with
[the packaging templates](../packaging/arch/PKGBUILD.template).

`vX.Y` tags use the optimized release profile. Branch, PR, and manual builds
use the CI profile, upload installers for seven days, and do not publish a
release. A separate permissioned job generates provenance for tag and manual
platform builds; Arch tag builds attest their packages in the Arch job. Tagged
publication verifies provenance, checks the Ed25519 key, signs the installer
formats, extracts `## vX.Y` notes, and publishes immediately.
Linux repository publication follows, and skips with a summary if its separate
GPG secret is absent. See [RELEASE_SIGNING.md](RELEASE_SIGNING.md) for format and
key contracts and [LINUX_INSTALL.md](LINUX_INSTALL.md) for repository activation.

[updates.rs](../src-tauri/src/commands/updates.rs) routes installed Linux packages
with configured vidcord repositories to APT/DNF/pacman before a GitHub lookup.
DNF recognizes official `baseurl`, `metalink`, or `mirrorlist` entries; pacman
recognizes a direct official server or one in an `Include` mirrorlist declared
inside `[vidcord]`.
Flatpak environments (`FLATPAK_ID` or `/.flatpak-info`) bypass GitHub checks and
installer downloads in favor of platform-managed updates. This repository does not
build a Flatpak package. AppImages bypass package-repository detection; native packages without the repository retain
GitHub checks. Installer approval binds an exact validated `tag_name`, and the
backend refuses a tag that is not newer than the installed version. Release
metadata requests have bounded header and body waits. Downloads require
a GitHub SHA-256 digest and the pinned Ed25519 signature, enforce a 512 MiB cap
and 60-second response-header and per-chunk idle deadlines, and publish without
overwriting a file. Filesystems without hard-link support use a create-new copy
that is hashed again against the expected digest before handoff. Startup cleanup
removes only partial downloads whose recorded owner process has exited, so it
does not delete an active transfer from another vidcord instance. Linux reveals
the executable AppImage for manual replacement; Windows/macOS open the verified
installer/DMG. These checks do not automatically replace native Linux packages
or authenticate platform code signing.

## Verification and workflow scope

| Change                          | Relevant local verification                                                                                                                                                             |
| ------------------------------- | --------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| Frontend behavior               | `npm run lint`, `npm run typecheck`, `npm test`, `npm run build`, `npm run bundle:check`                                                                                                |
| Native behavior                 | `cargo fmt --check --manifest-path src-tauri/Cargo.toml`, `cargo clippy --manifest-path src-tauri/Cargo.toml --tests -- -D warnings`, `cargo test --manifest-path src-tauri/Cargo.toml` |
| Browser/site source or metadata | `npm run web:build`, inspect generated diffs, `npm run site:check`; after committing generated output, `node scripts/check-site-generated.mjs` verifies its WASM against HEAD           |
| Versions/assets/build tooling   | `npm run version:check`, `npm run assets:check`, `npm run build-tools:check`                                                                                                            |
| Feedback service                | `node --check workers/feedback/src/index.js`, `node --test workers/feedback/test/index.test.js`                                                                                         |
| Full media UI flows             | `npm run e2e:web`, `npm run e2e:desktop`; see [E2E prerequisites](../scripts/e2e/README.md)                                                                                             |

The five workflow files have distinct responsibilities:

- **Multi-Platform Build**: app/packaging/config/workflow paths on `main` and
  `X.Y` pushes/PRs, all `v*` tags, and manual dispatch. Frontend quality/audit
  runs once; Rust checks run on Linux with explicit target and CI profile;
  five platform builds reuse the frontend artifact and locked minimal Tauri CLI.
  Install it with `npm ci --prefix tools/tauri-cli` before running
  `npm run build-tools:check` locally.
  Signing, publication, Arch repacking, and repository publication are tag-only.
- **End-to-End UI Tests**: matching app/test/runner/config/workflow paths on
  `main` and `X.Y` pushes/PRs, or manual dispatch. One Chromium browser job and
  five desktop jobs (Linux x64, Linux ARM64, macOS, Windows, and scaled short-
  screen Wayland on Linux x64) run for up to 60 minutes (browser) or 20 minutes (desktop) and upload
  evidence for seven days.
- **Site Checks**: matching site/metadata/config/workflow paths on `main`
  and `X.Y` pushes/PRs, plus manual dispatch. Formatting, structured
  data, sitemap, assets/extensions, size limits, and versions; no bundle rebuild.
- **Site Browser Build**: matching browser/site/build/workflow paths on `main`
  and `X.Y` pushes/PRs, plus manual dispatch. It watches all `src/**` because
  browser code shares helpers and components with the desktop app. Rebuilds and
  compares all non-WASM output exactly, then compares decompressed WASM against
  HEAD because gzip bytes can vary across Node/zlib versions. All `site/**`
  changes, including marketing and crawler files, match this workflow.
- **Feedback Worker Tests**: Worker source, tests, or workflow changes on `main`
  and `X.Y` pushes/PRs, plus manual dispatch. Runs the Worker syntax check and
  Node request-handling tests.

Vitest defaults to Node with Tauri invoke/listen mocks; component suites opt
into happy-dom. Worker tests use Node's test runner separately and are outside
Vitest's `src/**` include. E2E uses real FFmpeg and media checks, with native
file dialogs mocked and an isolated app-data directory. The E2E feature exposes
an embedded WebDriver/global Tauri bridge absent in production; application
code must keep using imported Tauri APIs.

Pure Markdown maintenance does not need platform packaging tests. Run the
checks for any site metadata/output touched and validate relative documentation
links. Do not rewrite old release notes as current behavior or add a release
note for documentation-only corrections.
