# AGENTS.md

Guidance for AI assistants working in this repository. Read this before making changes.
For a source-linked tour of the app, browser editor, services, packaging, and verification, see
[docs/ARCHITECTURE.md](docs/ARCHITECTURE.md). Treat executable source and workflow definitions as
the authority for behavior; historical changelog entries describe their release, not current policy.

## Native desktop and browser edition

8.0 replaces the desktop WebView with a Rust 2021 executable. The active
8.0 replacement branch is `8.0`. Keep the release candidate there
until explicitly authorized to publish. The [architecture map](docs/ARCHITECTURE.md)
links the code. [Upgrade instructions](docs/UPGRADING.md) describe the 7.9 handoff.

- `native/src/main.rs` starts the native event loop. Keep the egui interface
  flat, readable, keyboard accessible and usable on scaled or short monitors.
  The software rasterizer lives in `native/renderer`. Keep its upstream license
  and compare rendered pixels with the reference backend in release tests.
- `app.rs`, `ui.rs`, `services.rs` and `events.rs` coordinate application state,
  rendering, background work and results. Use worker threads or Tokio blocking
  tasks for subprocesses, filesystem scans and hardware discovery. Reject stale events.
- `preview.rs` owns decoding and frame caching. Windows can use Media Foundation
  and D3D11. Preserve the FFmpeg fallback, audio clock, timestamp stepping,
  accurate final frame after a drag, source isolation and bounded cache use.
  On Windows, the optional FFmpeg launch image is a temporary hint. Keep it
  out of exact history and retire it on a seek, replacement or hardware result.
- `media.rs` and `commands/compression.rs` prepare and execute exports. The
  system supplies FFmpeg and FFprobe. Preserve CPU fallback and job ownership.
- `desktop.rs`, `integration.rs` and `macos.rs` handle OS integration. Verify
  initial CLI arguments, second-instance delivery, files, folders and drag/drop.
  Never change the default player. Update only vidcord-owned AppImage entries.
- `SettingsManager` reads the previous profile for migration. New preferences
  use `dirs::config_dir()/vidcord-native/settings.json`. Add defaults and
  validation for new fields. Preserve existing profiles, custom destinations
  and preset encoder resolution from the 7.9 shared cache.
- `src/web` is the React/TypeScript browser editor and site. Node and Vite
  build the browser edition. Cargo builds the desktop executable.

## Development workflows

Use stable Rust, system FFmpeg and Node matching the package engines.
See [native verification](native/README.md) and [browser tests](scripts/e2e/README.md).

```sh
cargo run --manifest-path native/Cargo.toml --locked
npm ci
npm run dev
```

### Quality gates

```sh
npm run lint               # eslint src
npm run typecheck          # tsc --noEmit
npm test                   # vitest run
npm run build              # browser production bundle
npm run web:build          # build the hosted browser bundle into the site/ root
npm run bundle:check       # enforce JS/CSS bundle-size budgets after build
npm run version:check      # align package/locks/Tauri config/site version references
npm run assets:check       # canonical assets + matching video extension allowlists
npm ci --prefix tools/tauri-cli --prefer-offline --no-audit --fund=false
npm run build-tools:check  # locked Tauri CLI integrity against root lockfile
npm run site:check         # formatting, structured data, sitemap, assets, size, versions
# After web:build, also inspect generated site diffs; CI compares non-WASM files exactly.
node scripts/check-site-generated.mjs # compares decompressed WASM with HEAD
node --test workers/feedback/test/index.test.js # standalone feedback Worker tests
npm run format             # prettier --write src
cargo fmt --check --manifest-path native/Cargo.toml
cargo clippy --manifest-path native/Cargo.toml --release --locked --features e2e --all-targets -- -D warnings
cargo test --manifest-path native/Cargo.toml --release --locked --features e2e
cargo audit --file native/Cargo.lock
```

CI treats any clippy warning as an error and also runs npm/Rust audit, version,
asset, lint, typecheck, test, and build checks — keep new Rust code
warning-clean.

### Packaging

Run `npm run native:package -- <target>` on the matching host. Use the
[build matrix](.github/workflows/build.yml) for dependencies and targets.
Windows and macOS use the locked Tauri CLI only for packaging. Windows
setup retains per-user installation and offers optional WinGet FFmpeg
installation. Silent upgrades must not prompt or install FFmpeg. Remove
only known retired app files. Keep shared runtimes, settings and videos.
macOS ships a universal, ad-hoc signed DMG. Linux uses
`scripts/package-linux.sh` for DEB, RPM and AppImage. Arch repacks the DEB.
Keep the package IDs and filenames compatible with 7.9. Run the isolated
upgrade checks and verify all 13 artifacts. Never publish a branch build.

### Website (`/site`) deployment

The public website lives in `site/` and uses the existing GitHub-connected Cloudflare deployment
when changes are pushed to `main`. The site Actions workflows validate output; they do not deploy it.
Do not run Wrangler for normal site deploys.

The hosted browser edition is built with `npm run web:build` and published at `/` from the generated
site root. The home page is desktop-first: the native desktop app is the headline experience with
its feature tour, setup notes, and download links, followed by the integrated browser demo for
quick no-install exports. After import metadata is ready, `WebEditor` warms the deferred
encoder; export and Lossless Trim discovery also load it when needed. Do not describe the encoder
as loading exclusively on the first export. The build stages the browser output separately so it preserves the root
crawler files and shared desktop marketing assets. The browser edition uses FFmpeg WebAssembly, keeps selected videos local,
and downloads exports through the browser. It is intentionally a lighter alternative to the desktop
app: browser input support and performance depend on the user's browser, encoding is fixed to
`libx264` in WASM, browser Batch uses one shared full-duration Compress profile, and native folders,
GPU encoder discovery, Open With, saved settings presets, native completion actions, OS
notifications, taskbar or Dock progress, and desktop updater flows remain desktop-only. Keep the
generated root entries in sync with the source browser code when publishing a browser change.

The WebAssembly binary is larger than Cloudflare's 25 MiB per-file static-asset limit. `web:build`
therefore publishes the generated `.wasm` as `.wasm.gz`, and `src/web/ffmpegEngine.ts` decompresses it as a stream before loading the encoder.

The browser preview command stages a separate build under `site/.browser-build`.
The site checks enforce the same per-file limit on future output.


On isolated pages the browser limits FFmpeg decoding and filtering to four threads each and x264
to eight, capped by reported hardware concurrency. Browser encoder loads are abortable and bounded to two minutes. Worker requests also have a four-minute
silence watchdog that tears down a stalled worker, with one automatic export retry.
Inputs are capped at 512 MiB (shown as 512 MB), browser queues at 12 files, and exports estimated
over 256 MiB require a memory-use confirmation. Single Advanced, Lossless Trim, and GIF/WebP
exports attempt a best-effort browser clipboard write only up to 8 MiB with a two-second deadline;
Compress and Batch skip it. Browser downloads remain the delivery path in every mode. Each session mounts its input
read-only with WORKERFS, keeps generated filenames independent of user filenames, and unmounts
inputs and removes intermediate palettes on disposal. GIF palette generation and rendering use
separate passes to avoid retaining a whole decoded clip. Keep session ownership across cancellation
so stale cleanup cannot unlock or clear callbacks for a newer operation. Keyframe discovery is
bounded to 60 seconds and 100,000 keyframes; metadata/keyframe caches use File identity and weak
references so different selections with identical names, sizes, and timestamps never share data.
Browser batch failures are isolated per file; cancellation aborts metadata work before another
encoder can start. Trim controls and history remain locked for the whole export.

Keep browser editor state in `WebEditor`, below the page shell and `DesktopUpgrade`, so playback
and export progress do not re-render the marketing page. The page-wide drop handler is forwarded
through a ref without lifting editor state into the shell.
The hosted build uses Vite's manifest to preload only the browser root's static JS/CSS dependencies
and its responsive hero image. Keep dynamically imported FFmpeg modules deferred.
Only content-hashed `/assets/` files receive immutable cache headers; HTML and
unversioned marketing files must stay revalidatable.

- **Production domain**: `https://vidcord.app/`
- **Workers.dev URL**: `https://vidcord-site.cyrz.workers.dev/`
- **Cloudflare Worker name**: `vidcord-site`
- **Deployment config**: `wrangler.jsonc` → `assets.directory = "./site"`,
  `workers_dev = true`
- **Custom domain**: `vidcord.app` (configured externally; not declared in root `wrangler.jsonc`)
- **Deployment trigger**: push the committed site changes to `origin/main`; the
  GitHub-connected deployment handles publishing.

Site behavior and content:

- The generated `site/index.html` carries the static title, canonical URL, social metadata, and
  JSON-LD for `WebSite`, `SoftwareApplication`, and `FAQPage`. Keep important product claims
  visible in HTML metadata/structured data as well as in the React-rendered page.
- `src/web/DesktopUpgrade.tsx` and `desktopDownloads.ts` detect Windows/macOS/Linux and call
  GitHub's latest-release API. Windows/macOS link to matching binary assets; the main Linux CTA
  opens the repository install guide, with architecture-specific DEB/RPM/pacman/AppImage links. If x64 vs ARM64 cannot be determined with high confidence, prompt the user to choose an
  architecture; each architecture option should link directly to the matching latest-release
  binary. It falls back to `https://github.com/cyroz1/vidcord/releases/latest` when release
  metadata cannot be fetched or the expected asset is missing. Mobile devices must not receive a
  desktop installer recommendation. It also fetches the aggregate release download count from Shields.io
  with a bounded timeout and strict response validation; failure must leave the count unavailable
  without affecting download links.
- The root social/link embed image uses the app logo at `https://vidcord.app/icon.png` via
  `og:image` and `twitter:image`.
- Discord and other chat clients may cache old embeds. Use a temporary query string such as `https://vidcord.app/?v=2` when checking a changed preview image.
- Product screenshots should not be cropped in CSS. Keep `width: 100%` and `height: auto` for screenshot images unless the user explicitly asks for a cropped composition.
- The root site documents browser-local WebAssembly processing and browser downloads alongside the
  desktop app's system FFmpeg dependency, Discord target sizes, Open With integration, and
  selectable native output destinations (Downloads by default).

SEO and crawler/agent files:

- `robots.txt` should allow normal web crawlers and AI agents, and point at `https://vidcord.app/sitemap.xml`.
- `sitemap.xml` should include the home page and any other canonical HTML pages intended for search;
  do not list the plain-text `llms.txt` or `llms-full.txt` agent grounding files as search pages.
  Keep those files crawlable for agents and update each changed public URL's `lastmod` date when its
  page changes.
- `llms.txt` is the concise grounding file for AI agents.
- `llms-full.txt` is the expanded grounding context. Keep it factual and aligned with the app and README; do not invent hosted compression, bundled FFmpeg, accounts, or telemetry.
- `index.html` contains the source JSON-LD for `WebSite`, `SoftwareApplication`, and `FAQPage`,
  and `site/index.html` is its generated deployment copy. If site facts change, update visible
  copy, JSON-LD, `llms.txt`, and `llms-full.txt` together.

Local website preview:

```sh
python3 -m http.server 4174 --bind 127.0.0.1 -d site
```

Website validation:

```sh
npm run site:check
```

The site check runs Prettier, JSON-LD / manifest parsing, semantic sitemap validation,
asset organization and video-extension parity checks, the 25 MiB asset limit, and version alignment.
It does not rebuild the browser bundle or syntax-check every script. The separate Site Browser
Build workflow rebuilds the bundle, compares non-WASM output with Git, and compares decompressed
WASM bytes (gzip bytes can differ across Node/zlib versions). If you need to run the structured-data or sitemap parsers directly:

```sh
node scripts/check-site-structured-data.mjs
node scripts/check-sitemap.mjs
```

Deploy the website:

```sh
git push origin main
```

Post-deploy checks:

```sh
curl -I https://vidcord.app/
curl -I https://vidcord.app/icon.png
curl -I https://vidcord.app/marketing-assets/window.png
curl -L https://vidcord.app/robots.txt
curl -L https://vidcord.app/sitemap.xml
curl -L https://vidcord.app/llms.txt
curl -L https://vidcord.app/llms-full.txt
curl -L https://vidcord.app/site.webmanifest
```

For browser QA, use the in-app browser when available and check:

- page title and canonical URL
- no blank page or framework overlay
- no relevant console warnings/errors
- the desktop-first root page and browser editor load at `/`
- JSON-LD types are present in the root document
- FAQ and download sections render on desktop and mobile
- screenshot aspect ratios remain uncropped

For browser-edition QA, also open `/`, select a local video, switch through each mode, and
confirm import metadata starts encoder warmup, export reports progress/ETA, and completion triggers a
browser download. Confirm that the browser UI does not expose desktop-only encoder, native output,
completion-action, or saved-preset controls. Do not describe the browser route as hosted/cloud
compression: selected video files must not be uploaded.

Site-only changes should not trigger the multi-platform app CI: `.github/workflows/build.yml` runs on `push` and `pull_request` only when app source changes (`src/**`, `native/**`, `index.html`, `public/**`, packaging/config files, the build scripts it runs, and the workflow itself). Docs, site, and repo-metadata pushes skip it.

## Native services

Keep dialogs and long jobs off the render thread. Preserve the owner of
each import, preview request and export until its worker finishes. Notify
only when appropriate for the completion action and window focus. Keep
feedback user-initiated and never log credentials, PATH or SHELL.

### Compression and output lifecycle

Lossless Trim is a dedicated mode beside Advanced. Its settings area hides unrelated controls while
keeping audio-track removal available; removing audio uses stream-copy with `-an` and does not
re-encode the video. Size-based compression also compares the selected duration and source average
bitrate against the target capacity and offers the same stream-copy path when it is estimated to
fit. Accepting that offer must explain that keyframe trimming is less precise, switch the UI into
Lossless Trim, and let the user choose the trim points again before export. It discovers source
keyframes through a bounded, generation-owned FFprobe command, snaps visible trim boundaries outward
(start backward and end forward), and attempts `-map 0 -c copy` without media filters or injected
metadata. It prefers an MP4 stream-copy output, then the validated source container, and finally
falls back to normal compression if both copy attempts are incompatible. Keyframe discovery failure
blocks the selected Lossless Trim export; hidden resolution, crop, FPS, encoder, and audio
normalization controls must remain non-destructive to their saved values.

FFprobe returns source codec, frame rate, bitrate, dimensions, display dimensions, and duration.
The native UI formats those values for the import summary. The editor derives the initial
target bitrate from the selected size and trimmed duration, then caps it at the probed source
bitrate so compression does not request a higher bitrate than the input. On success, the backend
includes the input file size in `compress-done` so the editor can report the actual percentage
reduction.

Output handling has two paths:

- **Downloads / clip folder / custom folder**: `resolve_output_path` chooses a collision-free
  `<stem>-vidcord[-N].<extension>` candidate (`.mp4` for compression, or the validated source
  video extension for Lossless Trim fallback). Before FFmpeg starts, `OutputReservation::create` atomically
  creates that exact path and owns it across every adaptive retry. Treat path resolution as
  advisory; do not replace the create-new reservation with a check-then-write flow or allow
  FFmpeg's `-y` to overwrite an unrelated file.
- **Ask when done**: compression writes only beneath a per-user temporary staging directory
  (`vidcord-<uid>/staged-output` on Unix, `vidcord/staged-output` on Windows), then the editor
  opens a save dialog. Unix validates ancestor ownership, write permissions, and macOS ACLs, then
  creates each staging component relative to held directory handles with `O_NOFOLLOW`; reject
  symlinks without changing permissions on their targets. `%TEMP%` uses the per-user ACL on
  Windows. `publish_staged_output` canonicalizes and accepts only a direct file child of that staging
  directory, first tries a same-filesystem hard link to a unique temporary path beside the
  destination, falls back to a create-new copy when linking is unavailable, syncs the temporary
  file, atomically publishes it via `settings::replace_file`, and removes the staged file.
  Cancelling the save dialog or failing finalization must call `discard_staged_output`; retain the
  backend validation and partial-file cleanup.

The persisted completion action is `copy` (default), `reveal`, or `none`. Clipboard copy
validates that the output is still a file, then uses CF_HDROP on Windows, native NSPasteboard file URLs on macOS, and
a dedicated arboard clipboard-owner process on Linux, which can serve files after the app exits. A copy failure falls back to revealing the saved file. `none` leaves
the output saved without copying, revealing, or sending a system notification; in-app completion
feedback may remain visible. The separate `close_app_after_export` setting defaults to false; when
enabled, it exits the app after a successful export, including a completed batch or saved snapshot,
and flushes pending settings before exit. Failed and cancelled exports must not trigger it. A
completion-action failure must not be reported as a compression failure.

Native preferences persist output location, completion action and the
close-after-export choice. A clipboard or reveal failure must not turn
a completed export into a failure. Do not auto-close on failure or cancellation.

### Audio, color, and adaptive encoding

Audio-track selection retains separate AAC streams at 128 kbps each by default. The opt-in
`audio_merge_tracks` setting instead mixes the selected tracks into one 128 kbps stream through an
`amix` filter graph with `normalize=0` (tracks retain their relative levels) and `duration=longest`; the
merged stream budgets as one track (`effectiveAudioTrackCount` in `audioTracks.ts`), and peak
normalization measures all selected tracks in one pass over the export range before mixing.
Every mix applies fixed 1/N headroom for the combined signal. Merging applies only to re-encodes with two or more
selected tracks, in both the desktop (`run_ffmpeg_pass` in `compression.rs`) and browser
(`buildCompressionArgs` in `exportPlan.ts`) paths. `audioTracks.ts` chooses the first track unless a later track has at least 20% more estimated
data, and budgets every selected stream. Preview plays only the first selected track when the
platform exposes track switching. GIF has no audio; Lossless Trim can remove all audio with `-an`.

Normal desktop encoding converts deep-color sources to `yuv420p`. PQ/HLG HDR is tone-mapped to SDR
BT.709 only when FFmpeg exposes both `tonemap` and `zscale`; plain format conversion keeps source
color tags. If the requested output frame rate is lower than the probed source rate, run
the FPS filter before color conversion. Preserve cached, bounded filter discovery and
invalidate it after FFmpeg installation.
Do not advertise browser HDR parity or general HDR preservation.

Target-size sampling and bounded underfill/oversize correction retain the best fitting output.
Encoding candidates and GIF palettes use private temporary directories, including Unix ancestor
permission/ownership checks and macOS ACL validation; Windows uses the per-user cache. Preserve
cleanup and fail-closed publication rather than weakening checks for cross-volume destinations.

### Update downloads

The app checks the fixed `cyroz1/vidcord` GitHub Releases API endpoint and only downloads an
installer after explicit user approval. The update check uses only a valid GitHub `tag_name`, and
the install command refuses a release that is not strictly newer than the compiled app version.
Resolve and download the exact release tag approved in the update prompt; do not switch to a newer
release if one appears while installation is underway.
Preserve all of these controls when changing the updater:

1. Select only the expected `vidcord_` asset suffix for the current OS/architecture and validate
   the asset filename before using it locally.
2. Require GitHub's `sha256:` release-asset digest, hash the response incrementally, and reject
   missing, malformed, or mismatched digests before the file becomes visible or executable.
3. Require the detached `<installer filename>.sig` release asset. Verify its Ed25519 signature
   with the committed public key over the release tag, installer filename, and lowercase SHA-256
   digest; reject invalid or missing signatures before publication or execution.
4. Enforce the 512 MB limit and response completeness while streaming to a create-new temporary
   file; never buffer a full installer in memory.
5. Publish under a collision-safe Downloads filename without replacing an existing file. Keep the
   hard-link path and create-new copy fallback for FAT, exFAT, and network filesystems. In the
   copy fallback, hash the published file again against GitHub's expected digest before handoff.
6. Hand off only after verification and publication, using `spawn_blocking` for the platform
   action. Windows/macOS open the installer; Linux makes the AppImage executable and reveals it
   so the user can quit the old copy, replace it, and relaunch. Remove temporary or partial files
   on every failure path. At startup, sweep only updater temp files whose recorded owner PID is no
   longer running; never remove an active transfer from another instance. Installer and signature
   transfers have 60-second response-header and per-chunk idle deadlines, without a whole-download
   timeout that would reject a slow but progressing transfer. Release metadata fetches use bounded
   header and JSON-body waits too.


For standalone Linux packages, select the matching signed DEB, RPM or Arch
file. Reveal verified files for local installation. Keep AppImage replacement
separate from managed package updates. See [release signing](docs/RELEASE_SIGNING.md).

The Ed25519 update signature is separate from platform code signing or notarization. Documentation
may describe GitHub digest verification, independent release-signature verification, and release
artifact provenance checks. Do not claim OS code signing or notarization unless the workflow adds
and verifies those controls.

On Linux, update routing depends on how the running copy was installed. When APT, DNF, or pacman
has the vidcord package installed AND the vidcord repository is present in that manager's
active configuration (the official HTTPS `/vidcord/apt` source for APT, an enabled `[vidcord]`
section with an official `/vidcord/rpm` `baseurl`, `metalink`, or `mirrorlist` for DNF, or an
active `[vidcord]` section with an official `/vidcord/pacman` server directly or through one of
its `Include` mirrorlists), `check_for_updates` reports
`updates_managed_by_package_manager` with the manager's name and the installer download command
refuses to run, so upgrades arrive through the package manager. Detection uses the bounded
`spawn_captured_command` probe pattern plus config-file reads, and runs inside `spawn_blocking`.
AppImages and native installs without the repository configured keep the GitHub Releases flow.
Flatpak installs (detected via `FLATPAK_ID` or `/.flatpak-info`) likewise report as
platform-managed with `package_manager: "flatpak"`, since the platform delivers their updates.

### FFmpeg invocations

Every `std::process::Command::new("ffmpeg"|"ffprobe")` in Rust must:

1. Call `configure_ffmpeg_command(&mut cmd)` after setting its arguments and stdio. On Linux this sets `LIBVA_DRIVER_NAME=radeonsi` for AMD systems and removes AppImage-internal `LD_LIBRARY_PATH` entries that would make the system FFmpeg load incompatible bundled libraries.
2. On Windows, set `creation_flags(0x08000000)` (CREATE_NO_WINDOW) to avoid a console flash. The pattern in use:
   ```rust
   #[allow(unused_mut)]
   let mut cmd = std::process::Command::new("ffmpeg");
   cmd.args([…]);
   #[cfg(target_os = "windows")]
   {
       use std::os::windows::process::CommandExt;
       cmd.creation_flags(0x08000000);
   }
   ```
3. Validate any string interpolated into arguments. Encoder names are validated with `c.is_ascii_alphanumeric() || c == '_'` before being passed as `-c:v`; extend that pattern when adding new user-string args.
4. Short discovery/version commands must use `spawn_captured_command()` plus `wait_for_output()` with a finite deadline, output cap, and kill/reap cleanup. Do not use unbounded `.status()` or `.output()` on startup-facing FFmpeg, FFprobe, GPU, or package-manager probes. Long compression jobs keep their existing generation/job cancellation paths instead.

## Coding conventions

### TypeScript / React

- Prettier: double quotes, 2-space indent, semicolons, 100-column print width, ES5 trailing commas.
- Text source files are normalized to LF by `.gitattributes` so Prettier checks behave consistently on Windows and CI.
- Strict TS — no `any` without a `// eslint-disable-next-line @typescript-eslint/no-explicit-any` and a reason.
- Unused args must be prefixed with `_` (when the interface requires an intentionally unused argument).
- No comment churn for removed code — delete it. Don't add "// removed" breadcrumbs.

### Rust

- `rustfmt` default config; CI runs `cargo fmt --check`.
- Prefer `OnceLock<Mutex<…>>` over `lazy_static` / `once_cell` — the codebase uses stdlib sync primitives exclusively.
- When locking a mutex that might be poisoned by a previous panic: `.lock().unwrap_or_else(|e| e.into_inner())`. This pattern is used consistently for cache mutexes; keep it.
- Logging: call `vidcord_log("…")` (writes to the rotating log). Never log `PATH` or `SHELL` — they can contain sensitive substrings.

### Commits / PRs

- The 8.0 native replacement release uses the `8.0` branch for application changes.
  For subsequent versions follow the normal version branch procedure below.
- **Branching and worktree strategy**: Application development for an active WIP release must use
  a branch named exactly `X.Y` (for example, `7.0` or `7.1`). The version branch itself is the WIP
  branch; `CHANGELOG.md` may use either a top-level `## WIP` section or the matching `## vX.Y`
  section while that release is under development. Do not develop application code on `main`, a
  detached HEAD, `feature/...`, or `vX.Y` branches. Site-only changes may be made directly on
  `main` when they are limited to `site/**`, `wrangler.jsonc`, the site validator scripts,
  `scripts/build-web-site.mjs`, `.github/workflows/site.yml`, or
  `.github/workflows/site-build.yml`; run `npm run site:check` for those changes. For application work,
  verify the branch name and that the changelog's leading release section matches the active work;
  if either check fails, stop and ask the user to switch to or create the appropriate `X.Y`
  branch/worktree. Merge the completed `X.Y` branch into `main` only after all quality gates pass
  and version references are aligned. This keeps application WIP commits isolated while allowing
  the GitHub-connected site deployment to continue from `main`.
- **Run the relevant quality gates before every commit.** If Rust changed: `cargo fmt --check --manifest-path native/Cargo.toml`, `cargo clippy --manifest-path native/Cargo.toml --release --locked --features e2e --all-targets -- -D warnings`, `cargo test --manifest-path native/Cargo.toml --release --locked --features e2e`. If browser code changed: `npm run lint`, `npm run typecheck`, `npm test`, then `npm run build` and `npm run bundle:check` — the bundle-size budgets are enforced in CI, so never push editor changes without a local bundle check. Fix failures before committing — never push and let CI catch it.
- Document significant changes where future users and agents will look for them. Update `AGENTS.md` for workflow, architecture, release, or repository-practice changes; update `README.md` for public product behavior, install/setup, supported-platform, or development changes; and update the root website (`index.html`, generated `site/index.html`, JSON-LD, `llms.txt`, `llms-full.txt`, and related site assets) when public-facing product facts or download behavior change.
- Keep a WIP changelog in `CHANGELOG.md` for meaningful user-visible changes made after the latest release. Use the latest `vX.Y` tag as the baseline, keep notes concise and release-note-ready, and exclude pure refactors, tests, chores, internal-only work, and iterative refinements of an already-documented change within the current WIP version. Consolidate those iterations into the broader release note when appropriate.
- Don't bump the version casually. A version bump implies a release; only do it when explicitly requested. Follow the "Bumping the version" steps below — partial bumps cause CI/release mismatches.
- Add CHANGELOG entries under a new `## vX.Y` heading — the release workflow extracts that section as the GitHub release body.

### Bumping the version

When the user asks to change the version, update **every current-version** reference in one commit so semver and `vX.Y` references stay aligned. There is no single source of truth — these all need to match:

1. **Packaging / source**:
   - `package.json` (`version`, full semver)
   - `package-lock.json` (run `npm install` after editing `package.json` so the lockfile picks up the new version — don't hand-edit)
   - `native/Cargo.toml` (`version`, full semver)
   - `native/Cargo.lock` (run `cargo check --manifest-path native/Cargo.toml` so the lockfile updates)
   - `native/tauri.conf.json` (`version`, full semver)
2. **Source code**: grep for the **previous** full semver and `vX.Y` short form across the repo (`README.md`, `src/**`, `native/src/**`, docs). Update inline copy and any hard-coded version strings that declare or display the current app version. The desktop build reads its version from Cargo. **Skip** test fixtures that use semver strings as arbitrary inputs (e.g. `native/src/commands/updates.rs` semver-comparison tests) — those exercise comparison invariants, not the current version.
3. **Website and verification**: update source `index.html` JSON-LD `softwareVersion` and
   `site/llms-full.txt` current-version declaration, then run `npm run web:build` to regenerate
   `site/index.html` and assets. Run `npm run version:check`, and search for the previous full
   semver and short version. Review each match: historical CHANGELOG entries, migration notes,
   dependency versions, and arbitrary semver test fixtures must retain their historical values.
   Only references declaring the current app version should change.
4. Run the relevant quality gates (above) before committing.

### Tagging and pushing a release

When the user asks to tag and push `vX.Y`:

1. **Confirm version alignment**: every reference listed under "Bumping the version" must already match the requested version. If anything lags, fix it in a preparatory commit first — never tag a tree where the source disagrees with the tag.
2. **Update `CHANGELOG.md`**: convert the WIP notes into a `## vX.Y` section at the top with all user-visible changes since the previous tag. Cross-check against `git log <previous-tag>..HEAD --no-merges --pretty=format:"%s"` and rewrite as user-facing release notes (drop refactor/chore/test-only commits unless they affect behaviour). The release workflow extracts this section verbatim as the GitHub release body, so it is the public changelog.
3. **Commit** the CHANGELOG (and any version edits, if step 1 needed them) on the matching `X.Y`
   branch.
4. **Tag with the `vX.Y` short form** (matching existing tags — see `git tag --list`): `git tag vX.Y`. Do **not** use `vX.Y.Z` — the existing tag history is short-form and the release workflow's CHANGELOG extraction matches `## vX.Y`.
5. **Merge and push** the release commit to `main`, then push the tag: `git push origin main` followed
   by `git push origin vX.Y`. Pushing the tag triggers the release workflow (`build.yml` →
   build → platform/Arch attestations and Arch package → verify/sign → `publish-release` → Linux repository jobs),
   using the `release` profile and publishing the signed GitHub release immediately so the in-app updater can see it.
6. **Start the next changelog on the next version branch**: create or switch to the next planned
   `X.Y` branch/worktree, add a fresh `## WIP` section at the top of `CHANGELOG.md`, commit it as
   the first post-release commit, and push that version branch. Do not put the new WIP commit
   directly on `main`. If the next version is not established, ask the user before creating it.

Confirm with the user before pushing the tag — tag pushes are hard to reverse and trigger the public release pipeline.


## CI reference

- `.github/workflows/build.yml` checks the browser build and native code,
  calls `native.yml` (including macOS window captures from the e2e binary), builds the installers and verifies 7.9 upgrades.
- `site.yml` validates static output. `site-build.yml` rebuilds and checks
  generated files. Neither publishes. Keep 8.0 parity checks blocking.
- Feedback worker tests remain separate. Preserve read-only permissions on
  jobs that build application code and keep release credentials out of them.
