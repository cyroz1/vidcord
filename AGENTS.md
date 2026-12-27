# AGENTS.md

Guidance for AI assistants working in this repository. Read this before making changes.
For a source-linked tour of the app, browser editor, services, packaging, and verification, see
[docs/ARCHITECTURE.md](docs/ARCHITECTURE.md). Treat executable source and workflow definitions as
the authority for behavior; historical changelog entries describe their release, not current policy.

## Project overview

**vidcord** is a cross-platform desktop video compressor with a quick browser edition for no-install use. The desktop app is the headline product for faster encoding, GPU support, and OS integrations. The desktop app is built with **Tauri 2** (Rust backend + React/TypeScript frontend), uses the HTML video player for preview and playback, and shells out to the system **FFmpeg** binary for native probing and encoding. It does **not** bundle system FFmpeg — the desktop app requires `ffmpeg`/`ffprobe` on `PATH`; the hosted browser edition uses its separate FFmpeg WebAssembly build instead.

- **App version**: kept in sync across `package.json`, `src-tauri/Cargo.toml`, `src-tauri/tauri.conf.json`, and any `vX.Y` references in source/docs (see "Bumping the version" below)
- **Native window**: automatically fitted to the rendered desktop controls, user non-resizable/non-maximizable, opaque window background with macOS Tahoe "liquid glass" styling inside the app surface
- **Supported runtimes**: native desktop builds target Windows (x86_64 + aarch64), macOS (universal), and Linux (x86_64 + aarch64); the browser edition targets modern WebAssembly-capable browsers
- **Node**: `^20.19.0 || >=22.13.0` (see `package.json` engines)
- **Rust**: stable toolchain, edition 2021

## Repository layout

```
.
├── src/                       # React frontend (TypeScript)
│   ├── App.tsx                # Root component — wires hooks, UI, trim timeline, compression
│   ├── App.css                # App styling (dark/light via prefers-color-scheme)
│   ├── ErrorBoundary.tsx      # Top-level crash recovery UI
│   ├── ipc.ts                 # Typed wrappers around Tauri invoke() commands
│   ├── main.tsx               # ReactDOM entry + native macOS title-bar theme sync
│   ├── index.css              # Global CSS vars (--accent, --surface, --blur…)
│   ├── web/                   # Browser editor, WebAssembly FFmpeg engine, and export helpers
│   ├── ffmpegErrors.ts        # Shared FFmpeg-missing error detection/copy
│   ├── importScanId.ts        # Page-session-unique IDs for folder import progress events
│   ├── importSummary.ts       # Import result and incomplete-scan messaging
│   ├── audioTracks.ts         # Track selection and per-track audio bitrate budgeting
│   ├── batchProcessing.ts     # Batch queue state, retry selection, and trim normalization
│   ├── queueReordering.ts     # Shared queue move helpers
│   ├── gifPresets.ts          # GIF/WebP targets and legacy settings migration
│   ├── gifOutputFormat.ts     # Animated output format normalization
│   ├── previewFrame.ts        # HTML-frame pause overlays and full-resolution PNG capture
│   ├── feedback.ts            # Shared explicit feedback submission and email fallback URL
│   ├── donate.ts              # Shared donation destinations
│   ├── e2eDialog.ts           # Test-only native dialog bridge
│   ├── previewScrub.ts        # Pure preview-seek and native-context-menu helpers
│   ├── timelineZoom.ts        # Pure trim-timeline zoom/view calculations
│   ├── updateChannel.ts       # Package-manager update-channel resolution for the footer
│   ├── videoMetadata.ts       # Pure source-metadata formatting helpers
│   ├── windowSizing.ts        # Pure native-window sizing calculations
│   ├── losslessTrim.ts         # Pure lossless-fit, keyframe-snap, and keyframe-normalization helpers
│   ├── settingsPresets.ts      # Preset schema, normalization, equality, and parsing helpers
│   ├── components/
│   │   ├── BatchQueue.tsx     # Queue details, trims, reorder/remove/retry controls, pagination
│   │   ├── ExportSection.tsx  # Shared export settings surface
│   │   ├── AudioTrackPicker.tsx # Advanced source-track selection and paging
│   │   ├── PreviewCrop.tsx    # Shared preview crop geometry
│   │   ├── FeedbackDialog.tsx # Explicit desktop report submission and fallback
│   │   ├── useDialogFocusTrap.tsx # Shared dialog focus/escape handling
│   │   ├── PreviewPane.tsx    # HTML video preview + Tauri-controlled playback and seeking
│   │   ├── ProgressSection.tsx# Compression progress bar + ETA
│   │   ├── TrimTimeline.tsx   # Memoized trim controls, shortcuts, zoom, playhead UI
│   │   ├── Toast.tsx          # Single toast row
│   │   ├── SettingsPresets.tsx # Autosave and named preset save/restore/delete controls
│   │   └── EncodersDialog.tsx # Lazy-loaded FFmpeg encoder list dialog
│   ├── hooks/
│   │   ├── useDesktopWindowSizing.ts # Measures controls and fits native window to monitor/layout
│   │   ├── useTightWindow.ts  # Reads the very-short-display layout state
│   │   ├── useCompression.ts  # Event listeners + pure bitrate/dimension helpers (tested)
│   │   ├── useEncoders.ts     # detect_encoders + FFmpeg-missing tracking
│   │   ├── useSettings.ts     # persisted compression/output prefs, presets, and debounced saves
│   │   └── useToasts.ts       # Toast queue with per-id timer cleanup
│   ├── __tests__/             # Vitest tests (node env, Tauri APIs mocked)
│   └── __mocks__/@tauri-apps/ # Invoke/listen stubs so pure helpers run in Node
├── src-tauri/                 # Rust backend
│   ├── src/
│   │   ├── main.rs            # Initializes X11 threading before GTK on Linux, then calls lib::run()
│   │   ├── lib.rs             # Tauri builder, platform shims/theme, file-open routing
│   │   ├── preview_source.rs  # Scoped loopback delivery for Linux and macOS MKV previews
│   │   ├── desktop_integration.rs # Linux AppImage per-user video/folder Open With registration
│   │   ├── ffmpeg.rs          # probe / VAAPI discovery + caches
│   │   ├── ffmpeg/
│   │   │   └── encoders.rs    # FFmpeg encoder detection + encoder cache invalidation
│   │   ├── gpu.rs             # Vendor detection (lspci / system_profiler / Get-CimInstance)
│   │   ├── log.rs             # Rotating ~/…/vidcord/vidcord.log (5 MB cap)
│   │   ├── settings.rs        # Typed settings persisted via atomic replacement and durable flushes
│   │   └── commands/          # #[tauri::command] handlers
│   │       ├── app.rs         # Application-level actions
│   │       ├── compression.rs # compression jobs/retries/reservations + preview/probe commands
│   │       ├── encoders.rs    # detect/install/list FFmpeg; platform install flows
│   │       ├── files.rs       # output locations/staging, file reveal/clipboard, get_os, PendingFile
│   │       ├── feedback.rs    # Private report collection, retention, and validated deletion
│   │       └── updates.rs     # Semver checks + verified installer download/publication
│   ├── capabilities/default.json  # Tauri permissions (dialog, opener, core)
│   ├── windows/
│   │   └── ffmpeg-hooks.nsh   # Interactive NSIS post-install FFmpeg/winget offer
│   ├── build.rs               # Tauri build entry
│   ├── tauri.conf.json        # Product config, CSP, associations, targets, installer hook
│   ├── Cargo.toml             # release/ci/dev profiles (see "Build profiles")
│   └── .cargo/audit.toml      # RUSTSEC ignore list for Tauri upstream advisories
├── public/
│   └── icon.png               # Vite-served app logo
├── site/                      # Static deployment output for vidcord.app
│   ├── index.html             # Generated browser editor entry point at the domain root
│   ├── icon.png               # Generated browser editor app icon
│   ├── assets/                # Generated browser JavaScript, CSS, and FFmpeg WebAssembly assets
│   ├── marketing.css          # Shared desktop marketing story styling loaded by the root app
│   ├── marketing-assets/      # Canonical logo and uncropped product / file-manager screenshots
│   ├── site.webmanifest       # Root-site install manifest
│   ├── robots.txt             # Allows search crawlers and AI agents
│   ├── sitemap.xml            # Canonical sitemap for vidcord.app
│   ├── llms.txt               # Short AI-agent grounding summary
│   ├── llms-full.txt          # Expanded AI-agent grounding context
│   ├── _headers                # Static response headers for crawler grounding files
│   └── _redirects              # Static redirects for historical entry-point aliases
├── wrangler.jsonc             # Cloudflare Worker static-assets deployment config
├── .github/workflows/build.yml# Multi-platform CI + release workflow
├── .github/workflows/site.yml # Static site validation workflow
├── .github/workflows/site-build.yml # Browser bundle regeneration and parity workflow
├── .github/workflows/e2e.yml # Browser + Linux x64/ARM64, macOS, Windows, and scaled Wayland desktop UI checks
├── .github/workflows/feedback-worker.yml # Syntax and request-handling checks for the feedback Worker
├── e2e/                       # Browser Playwright and desktop Selenium scenarios
├── workers/feedback/          # Separate Cloudflare feedback-to-Resend service and tests
├── packaging/arch/            # vidcord-bin PKGBUILD template and install hooks
├── tools/tauri-cli/           # Minimal locked CLI install for platform CI builds
├── scripts/                   # Bundle, version, asset, sitemap, and structured-data checks
├── index.html                 # Vite entry
├── vite.config.ts             # React plugin, manual chunks (react / tauri / tauri-opener)
├── vitest.config.ts           # Node env + Tauri-api mock aliases
├── eslint.config.js           # ESLint flat config (TS + react-hooks)
├── .prettierrc                # 100-col, 2-space, double-quote, ES5 trailing commas
├── tsconfig.json              # Strict TS, ES2021 target, react-jsx
├── docs/                      # End-user and contributor guides
│   ├── ARCHITECTURE.md        # Source map, runtime boundaries, and verification matrix
│   ├── FFMPEG_SETUP.md        # End-user FFmpeg install guide (per platform)
│   ├── LINUX_INSTALL.md       # Linux package and repository install guide
│   ├── RELEASE_SIGNING.md     # Release signing-key contract
│   └── THIRD_PARTY_NOTICES.md # Third-party license notices
├── CHANGELOG.md               # User-facing release notes
├── .env.example               # Optional Vite/Tauri development build variables
└── README.md                  # Public overview
```

## Development workflows

### Run the app locally

```sh
npm install
npm run tauri dev          # starts Vite on :5173, launches the Tauri window
```

System FFmpeg must be on `PATH` for the desktop app to probe videos or compress. The browser edition runs its fixed WebAssembly encoder in the page and does not use the host's FFmpeg installation.

### Quality gates

```sh
npm run lint               # eslint src
npm run typecheck          # tsc --noEmit
npm test                   # vitest run
npm run build              # production frontend bundle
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
cargo fmt --check --manifest-path src-tauri/Cargo.toml
cargo clippy --manifest-path src-tauri/Cargo.toml --tests -- -D warnings
cargo test --manifest-path src-tauri/Cargo.toml
(cd src-tauri && cargo audit) # respects .cargo/audit.toml
```

CI treats any clippy warning as an error and also runs npm/Rust audit, version,
asset, lint, typecheck, test, and build checks — keep new Rust code
warning-clean.

### Build a release binary

```sh
npm run tauri build        # outputs to src-tauri/target/release/bundle/
```

For local iteration, build a single bundle format instead of every configured target:
`npm run tauri -- build --bundles <format>` (for example `deb` or `appimage` on Linux).

### Windows installer FFmpeg offer

The NSIS bundle loads `src-tauri/windows/ffmpeg-hooks.nsh` through
`bundle.windows.nsis.installerHooks`. On an interactive install, the post-install hook checks for
both `ffmpeg` and `ffprobe`; if either is missing and `winget` exists, it asks the user before
installing the exact `Gyan.FFmpeg` package. Silent installs never prompt, declining is supported,
and failure falls back to the app's first-launch FFmpeg setup UI. Keep this explicitly opt-in and
do not describe FFmpeg as bundled with vidcord.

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
therefore publishes the generated `.wasm` as `.wasm.gz`, and `src/web/ffmpegEngine.ts` decompresses
it as a stream in the browser before loading FFmpeg. The desktop build excludes the browser route at compile time
(`scripts/build-desktop.mjs`) and keeps the asset prune as a fallback.
The uncompressed asset remains the fallback when the browser app runs outside the hosted site. `npm run preview` therefore builds
the browser edition into the `site/.browser-build` staging directory and serves that, never the
pruned desktop `dist/`. `npm run site:check` enforces the same per-file limit for future
generated output.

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
and its responsive hero image. Never traverse dynamic imports here: FFmpeg and the native app must
remain deferred. The desktop-only prune step adds a module preload and stylesheet
for the native route to its own copy of the HTML. Only content-hashed `/assets/` files receive immutable cache headers; HTML and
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

Site-only changes should not trigger the multi-platform app CI: `.github/workflows/build.yml` runs on `push` and `pull_request` only when app source changes (`src/**`, `src-tauri/**`, `index.html`, `public/**`, packaging/config files, the build scripts it runs, and the workflow itself). Docs, site, and repo-metadata pushes skip it.

### Build profiles (src-tauri/Cargo.toml)

- `release` — LTO, `codegen-units=1`, `strip`, `panic=abort`. Used for tagged releases.
- `ci` — inherits release with `lto=false`, `codegen-units=4`, `opt-level=1`. Used by non-tag CI builds for speed.
- `dev.package."*"` — deps built at `opt-level=1` so FFmpeg stderr parsing / regex stay responsive in `tauri dev` while our crate stays unoptimised for fast incremental compiles.

CI picks the profile based on whether the ref is a `v*` tag (see `build.yml`).

## Architecture notes

### IPC boundary (Tauri commands)

Frontend requests use `#[tauri::command]` functions registered in `src-tauri/src/lib.rs`'s `invoke_handler!` macro. When you add a new command:

1. Define it in the appropriate file under `src-tauri/src/commands/` (or a new module).
2. Re-export it from `commands/mod.rs` if needed and import it in `lib.rs`.
3. Add it to the `tauri::generate_handler![…]` list in `lib.rs` — otherwise `invoke()` from the frontend throws at runtime.
4. Heavy/blocking work (`ffmpeg`, `ffprobe`, `lspci`, `winget`, etc.) must run inside `tokio::task::spawn_blocking` — Tauri's command runtime uses a small async pool and blocking work there stalls the UI.

Events flow the other direction via `AppHandle::emit` → `listen()` in the frontend:

- `compress-progress` — percent, eta, status, attempt number, encoder, bitrate (emitted per FFmpeg stderr `time=` line and at retry boundaries)
- `compress-done` — success/cancelled/message/output_path plus input/output/target size metadata when available
- `batch-progress` / `batch-done` — per-item and aggregate native batch progress/results
- `import-scan-progress` — scan ID and discovered item/video/folder counts
- `open-file` — path from single-instance forwarding, macOS Apple Events, or CLI args
- `tauri://drag-drop` — built-in Tauri event for drops on the window

System notifications are initiated by `useToasts`: every in-app toast queues the exact same title
and body for the backend `send_system_notification` command. The backend rechecks main-window focus
immediately before delivery and suppresses the OS notification while focused. All three platforms
use the synchronous `notify-rust` API so delivery acceptance or failure is returned to the
frontend; macOS uses its modern `UNUserNotificationCenter` backend. A detached response listener
waits for activation without blocking later notification delivery, then shows, restores, and
focuses the main window when the notification is clicked. Dismissal is a no-op, and macOS response
waiting is bounded because Notification Center's "Clear All" does not yield a response. Delivery
failures are logged without logging notification contents, and the in-app toast remains visible as
the fallback. macOS bundles use Tauri's `"-"` ad-hoc signing identity so Notification Center can
associate permission with the app's bundle identifier; this is not authenticated Developer ID
signing or notarization. Unbundled `tauri dev` processes have no bundle identifier and use the
bounded AppleScript notification fallback instead. Keep notification delivery serialized so related
banners retain their in-app order, preserve the non-blocking response listener, respect an explicit
macOS notification-permission denial, register Linux's default action, and escape Linux notification
markup so errors render as literal text.

Single-file export preparation owns an abort signal while output paths and GPU discovery resolve. Cancelling in that phase must invalidate the pending export before it can invoke the backend, without allowing a stale preparation result to clear a newer operation.

Native GIF exports generate a palette into an owned temporary PNG in a separate pass before rendering. Both passes retain the same compression job and cancellation ownership. Keep the decoded-frame path free of a split waiting for an end-of-stream palette.

Compression uses a single owned backend job ID. Cancellation keeps that job active until its FFmpeg
process exits; do not clear frontend compression state before the matching `compress-done` event or
replace the job-specific state with an unowned global PID. Cancellation gives the owned process a
short graceful-exit window, then force-terminates it only while the same job still owns that PID.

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
`videoMetadata.ts` formats those values for the import summary. The frontend derives the initial
target bitrate from the selected size and trimmed duration, then caps it at the probed source
bitrate so compression does not request a higher bitrate than the input. On success, the backend
includes the input file size in `compress-done` so the frontend can report the actual percentage
reduction.

Output handling has two paths:

- **Downloads / clip folder / custom folder**: `resolve_output_path` chooses a collision-free
  `<stem>-vidcord[-N].<extension>` candidate (`.mp4` for compression, or the validated source
  video extension for Lossless Trim fallback). Before FFmpeg starts, `OutputReservation::create` atomically
  creates that exact path and owns it across every adaptive retry. Treat path resolution as
  advisory; do not replace the create-new reservation with a check-then-write flow or allow
  FFmpeg's `-y` to overwrite an unrelated file.
- **Ask when done**: compression writes only beneath a per-user temporary staging directory
  (`vidcord-<uid>/staged-output` on Unix, `vidcord/staged-output` on Windows), then the frontend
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
a dedicated GTK clipboard-owner process on Linux, which can serve files after the app exits. A copy failure falls back to revealing the saved file. `none` leaves
the output saved without copying, revealing, or sending a system notification; in-app completion
feedback may remain visible. The separate `close_app_after_export` setting defaults to false; when
enabled, it exits the app after a successful export, including a completed batch or saved snapshot,
and flushes pending settings before exit. Failed and cancelled exports must not trigger it. A
completion-action failure must not be reported as a compression failure.

`useSettings` persists `output_destination` (`downloads`, `source`, `ask`, or `custom`), the custom
directory, `completion_action` (`copy`, `reveal`, or `none`), and
`close_app_after_export` (boolean). Keep the frontend's allowlist validation when loading action
values; invalid or older persisted values must fall back to safe defaults.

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

### File-open routing (tricky)

Open-with / right-click → Open must work across three delivery mechanisms:

- **Windows/Linux CLI arg**: handled in `setup()` → stored in `PendingFile`.
- **macOS Apple Events**: `RunEvent::Opened` in the top-level `.run(|app, event| …)` handler — fires after `setup()`, may fire hot or cold.
- **Second instance launched while running**: `tauri_plugin_single_instance::init` focuses the existing window and emits `open-file` directly.

The frontend registers its `open-file` listener and then invokes `frontend_ready`; that command marks the listener ready and drains `PendingFile` under the same mutex used by event delivery. `on_page_load` resets readiness at `PageLoadEvent::Started` so a WebView reload cannot emit into a stale React listener. Do **not** collapse these paths into one — each handles a real race that exists on at least one platform.

Paste Video opens paths directly. For raw video data, the frontend sends ordered chunks of up
to 4 MiB with a transfer ID, offset and total length. Native staging accepts one incomplete
transfer at a time and publishes the temporary path only after all bytes arrive (512 MiB limit).
For Clip folder, route each input owned by `StagedClipboardVideos` to Downloads in single
and batch exports, including snapshots and lossless fallbacks. Preserve the original folder
for copied file paths. Check ownership rather than matching temporary filenames.

Supported video extensions are registered in desktop metadata for Linux file managers' **Open With** menus. Folder imports are also registered as an alternate `public.folder` handler in the macOS app bundle and as `inode/directory` in Linux metadata. Linux packages install both associations; a directly launched AppImage writes the same video and folder MIME types into a per-user desktop entry on first launch without requiring an AppImage integration utility. Linux file-manager arguments may arrive as `file://` URLs; normalize them before checking paths and forwarding them to the frontend. Recursive imports are capped at 100,000 selected roots and discovered entries; return `truncated` and make the frontend identify incomplete results instead of treating them as complete. Keep scan generations backend-owned and monotonic across WebView reloads, and ignore progress/results from a stale selection. Do not make vidcord the default handler for all folders.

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

AppImage downloads are revealed rather than launched because the single-instance handler would
otherwise send the new copy back to the old running instance. Native Linux installs without a
repository also download AppImages; this does not upgrade their installed native package.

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

### Caches

- `ENCODER_CACHE` (`src-tauri/src/ffmpeg/encoders.rs`) — memoised encoder list plus the H.264 hardware encoders that passed a bounded one-frame initialization test. Only validated hardware is eligible for first-run auto-selection; listed-but-unusable encoders remain available for an explicit choice. Call `invalidate_encoder_cache()` after a successful FFmpeg install. The frontend also persists the last validated capability list in `encoder_capabilities` so startup can restore it immediately, then refreshes discovery after a quiet idle window that resets while a video probe is active.
- `VAAPI_CACHE` (`src-tauri/src/ffmpeg.rs`) — probes `/dev/dri/renderD*` once per session.
- The compression filter cache in `commands/compression.rs` memoizes bounded FFmpeg filter probes;
  a successful fresh FFmpeg availability check invalidates it alongside encoder discovery.
- `FFMPEG_AVAIL_CACHE` (`src-tauri/src/commands/encoders.rs`) — 30 s TTL on `ffmpeg`/`ffprobe -version` probes, with `ffmpeg_available_fresh()` for post-install bypass.

On Windows, encoder detection and fresh availability probes also recover a standard WinGet
`Gyan.FFmpeg` install from its portable aliases or package directory and prepend that directory to
the current process PATH. This handles PATH registry updates that cannot propagate into an already
running vidcord process. Keep the lookup constrained to the WinGet roots and the one manual
location the user explicitly configured: the folder picked in the FFmpeg-missing banner, persisted
as the `ffmpeg_manual_directory` setting and searched to depth 3. Do not re-add auto-discovery of
shared drive-root folders (`<SystemDrive>\ffmpeg`, `C:\ffmpeg`): any local account can populate
them, and the availability probe executes the binaries it finds. Require both `ffmpeg.exe` and
`ffprobe.exe` plus a successful version probe before using a directory.

FFprobe child PIDs have a separate generation token and a six-second deadline. Starting a newer
import must terminate older probes so stale metadata work cannot consume the full timeout. Desktop
batch import uses the `probe_batch` IPC command to run at most two FFprobe jobs concurrently under
one generation; preserve generation-wide cancellation when that batch is superseded.

Desktop preview uses the HTML `<video>` element on every platform. The Tauri UI controls its playback and seek position directly. Do not use FFmpeg to generate preview frames, filmstrips, or playback clips. Frame snapshots are captured from the current HTML video frame and saved through a Tauri file command.

Linux WebKitGTK rejects custom asset URLs for media. `preview_source.rs` serves the original selected
file through a loopback-only HTTP endpoint with byte-range support and bounded request concurrency,
headers, and socket timeouts. Opening a source validates Tauri's asset scope and creates an
unguessable capability URL; HTTP requests cannot name filesystem paths. Keep exact Host validation,
source-specific revocation, and stale frontend preparation cleanup. On macOS, H.264 and HEVC MKV
inputs use the same server for a private temporary MP4 made by copying the video stream. FFmpeg attempts to copy the audio streams
and retries with AAC audio when copying fails. Export and trim still use the original path. Other desktop sources retain their scoped
asset protocol URLs.

### Settings

`settings.rs` deserializes into a typed `Settings` struct and re-serializes to drop unknown keys — this silently migrates away from removed fields. When adding a field:

1. Add an `Option<T>` field to `Settings` (always optional for forward/backward compatibility).
2. Read it in the frontend's `useSettings.ts`.
3. Call `saveSettings({ your_key: … })`; writes are debounced 250 ms and flushed on unmount.

Persisted to `~/.local/share/vidcord/settings.json` (Linux), `~/Library/Application Support/vidcord/settings.json` (macOS), or `%LOCALAPPDATA%\vidcord\settings.json` (Windows) via `dirs::data_local_dir()`.
Writes use a flushed temporary file plus atomic replacement. Unix also syncs the containing directory after every replacement so the directory entry is durable even when replacing an existing file. Windows must use `MoveFileExW` with replace/write-through flags because `std::fs::rename` cannot replace an existing destination there; do not regress repeated settings saves to a plain rename.

Named presets are stored in the optional `presets` array as `{ id, name, settings }` records. The
frontend parses and normalizes them through `settingsPresets.ts`, accepts at most 20 presets, limits
names to 40 characters, replaces an existing preset case-insensitively when the name matches, and
ignores malformed or duplicate records on load. Presets capture compression and mode settings,
including the selected encoder identity, but intentionally do not capture output destination,
custom output folder, completion action, or the close-after-export preference. The footer shows Autosave whenever the current captured
settings no longer equal the selected preset; keep that comparison behavior when adding a new
preset-backed setting. This is desktop-only: `src/web/webSettings.ts` persists the browser editor's
current lightweight compression settings in browser storage but intentionally has no named preset
controls or preset records.

### Feedback and support

`feedback.ts` is shared by the desktop `FeedbackDialog` and website `FeedbackSection`. Explicit
submissions POST to `https://vidcord.app/api/feedback` using browser fetch on the website and
the native HTTP client on desktop; the separate `workers/feedback` Worker
forwards text through Resend to the developer. The public shared token is not a private credential.
Worker deployment is separate from the static site; see [its README](workers/feedback/README.md).

`commands/feedback.rs` caps descriptions at 8 KiB, includes app/system details and 100 log lines
in the submitted body, and saves a private local copy with up to 500 log lines. Confirmed endpoint
success triggers best-effort deletion; failure retains the copy for the user-selected mail fallback.
Seven-day cleanup runs when another report is collected, not on an automatic timer. Website reports
cap descriptions at 5,000 characters and include URL, user agent, and language; failures show an
error with no automatic mail-app launch. Never describe explicit feedback as automatic telemetry.

`donate.ts` supplies donation links to both frontends. The optional secondary link is hidden while
its URL is empty. Keep shared destinations here rather than duplicating URLs in UI components.

### Native window theme

`main.tsx` watches `prefers-color-scheme` and invokes `sync_native_window_theme`. The command is a
no-op outside macOS; on macOS it sets the native `NSWindow` background behind the transparent title
bar. Its light/dark RGB values must stay aligned with the corresponding opaque `--bg` values in
`src/index.css`, or the title bar and web content visibly split at the seam.

### Native window sizing

`useDesktopWindowSizing` measures a hidden copy of the desktop layout in CSS pixels, keeps
the window width stable per arrangement on each monitor, selects a vertical or narrow
arrangement for the work area, and fits the window height to the WebView. The normal
arrangement's width is capped at the 16:9 preview's footprint (460 CSS px: the 432 px
preview plus the app's horizontal padding); the narrow two-column arrangement instead uses
its measured min-content width, since it trades width for height on short displays. It corrects against actual viewport resize events because some Linux window
managers report client-side decorations in their native dimensions. When native monitor lookup
fails, key the retained width to the fallback screen's available dimensions so moving between
same-scale displays still recalculates the fit. Clamp the outer window position to the current
work area on every sizing pass, including passes where the requested size is already settled.
Keep the main controls in normal flow and allow their height to follow the rendered text. Long
Batch queues, audio-track lists, and encoder lists use pages so they do not make the main
interface scroll.

### Frontend performance conventions

The app re-renders on every trim-slider move. Established patterns:

- **Module-scope style objects** in components (`PreviewPane`, `Toast`, `ProgressSection`) — do not re-create `React.CSSProperties` literals per render.
- **`memo()`** on leaf components that receive many prop updates.
- **Refs for callbacks** when a hook needs an empty dependency array but must call the latest version of a caller-provided function (see `useEncoders`, `loadVideoRef` pattern in `App.tsx`).
- **`useMemo`/`useCallback`** on anything used by the trim timeline.
- The import/settings subtree is memoized behind an explicit dependency list so trim-only updates do not rebuild it. Keep that dependency list complete when adding values captured by the subtree render callback.
- **Playhead updates** come from the `<video>` element's `timeupdate` event via `onTimeUpdate`, not a `setInterval`. The callback updates the compositor-owned playhead transform through a ref; only derived button-enabled booleans enter React state.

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
- Platform-specific code goes behind `#[cfg(target_os = "…")]`. The Linux env setup in `lib.rs::run()` sets a dozen GTK/GIO/Wayland shims — do not reorder or remove without replicating on every DE listed in comments (KDE Plasma, LXQt, Sway, Hyprland).
- Logging: call `vidcord_log("…")` (writes to the rotating log). Never log `PATH` or `SHELL` — they can contain sensitive substrings.

### Commits / PRs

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
- **Run the relevant quality gates before every commit.** If Rust changed: `cargo fmt --check --manifest-path src-tauri/Cargo.toml`, `cargo clippy --manifest-path src-tauri/Cargo.toml --tests -- -D warnings`, `cargo test --manifest-path src-tauri/Cargo.toml`. If frontend changed: `npm run lint`, `npm run typecheck`, `npm test`, then `npm run build` and `npm run bundle:check` — the bundle-size budgets are enforced in CI, so never push frontend changes without a local bundle check. Fix failures before committing — never push and let CI catch it.
- Document significant changes where future users and agents will look for them. Update `AGENTS.md` for workflow, architecture, release, or repository-practice changes; update `README.md` for public product behavior, install/setup, supported-platform, or development changes; and update the root website (`index.html`, generated `site/index.html`, JSON-LD, `llms.txt`, `llms-full.txt`, and related site assets) when public-facing product facts or download behavior change.
- Keep a WIP changelog in `CHANGELOG.md` for meaningful user-visible changes made after the latest release. Use the latest `vX.Y` tag as the baseline, keep notes concise and release-note-ready, and exclude pure refactors, tests, chores, internal-only work, and iterative refinements of an already-documented change within the current WIP version. Consolidate those iterations into the broader release note when appropriate.
- Don't bump the version casually. A version bump implies a release; only do it when explicitly requested. Follow the "Bumping the version" steps below — partial bumps cause CI/release mismatches.
- Add CHANGELOG entries under a new `## vX.Y` heading — the release workflow extracts that section as the GitHub release body.

### Bumping the version

When the user asks to change the version, update **every current-version** reference in one commit so semver and `vX.Y` references stay aligned. There is no single source of truth — these all need to match:

1. **Packaging / source**:
   - `package.json` (`version`, full semver)
   - `package-lock.json` (run `npm install` after editing `package.json` so the lockfile picks up the new version — don't hand-edit)
   - `src-tauri/Cargo.toml` (`version`, full semver)
   - `src-tauri/Cargo.lock` (run `cargo check --manifest-path src-tauri/Cargo.toml` so the lockfile updates)
   - `src-tauri/tauri.conf.json` (`version`, full semver)
2. **Source code**: grep for the **previous** full semver and `vX.Y` short form across the repo (`README.md`, `src/**`, `src-tauri/src/**`, docs). Update inline copy and any hard-coded version strings that declare or display the current app version. The frontend's `DISPLAY_VERSION` is derived from `package.json` and does not need a manual edit. **Skip** test fixtures that use semver strings as arbitrary inputs (e.g. `src-tauri/src/commands/updates.rs` semver-comparison tests) — those exercise comparison invariants, not the current version.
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

`.github/workflows/build.yml` has eight jobs:

1. **frontend** (ubuntu-latest) — `npm ci`, audit (high), version and asset checks, lint, typecheck, test, build, and bundle-size budget; uploads `dist/` as an artifact for every platform matrix job to download.
2. **rust-compile-checks** (ubuntu-22.04) — `cargo fmt --check`, `cargo audit`, `cargo clippy -D warnings`, and `cargo test`; a report-only step also prints `cargo tree --duplicates` (same as `npm run duplicates:report`) so dependency duplication stays visible without gating on it. Clippy and tests use the `ci` profile and explicit Linux x86_64 target, sharing the `rust-linux-ubuntu-22.04-v1` `Swatinem/rust-cache` key and compatible artifacts with the Linux x86_64 build job.
3. **build** (5-way matrix) — Windows x86_64/aarch64, macOS universal, Linux x86_64/aarch64. Builds NSIS installers for both Windows architectures, a universal macOS DMG, and AppImage, `.deb`, and `.rpm` bundles for both Linux architectures. App-source pushes and pull requests build, stage, and upload CI-profile installers for inspection; tagged `v*` refs build release-profile installers; explicit manual runs build CI-profile installers for testing. Build jobs have read-only repository permissions and their artifacts are retained for seven days.
4. **attest-platform-builds** — on tags and manual runs, downloads the platform artifacts and attests them in a separate job with OIDC/attestation permissions. The build matrix does not receive those permissions while it executes repository source.
5. **arch-package-build** (only on tags) — repacks the matching `.deb` into the `vidcord-bin` pacman package for x86_64 (Arch Linux) and aarch64 (Arch Linux ARM), each on a native runner in the matching Arch container image; attests and uploads both packages.
6. **sign-release-artifacts** (ubuntu-latest, only on tags) — verifies platform and Arch provenance attestations and Ed25519-signs the installable release artifacts; uploads the signed bundle.
7. **publish-release** (ubuntu-latest, only on tags) — downloads the signed artifacts, extracts the matching CHANGELOG section, and publishes the signed GitHub release.
8. **publish-linux-package-repositories** (ubuntu-latest, only on tags, after publish-release) — generates signed APT, RPM, and pacman repositories (both Linux architectures) from the signed packages and pushes them to the `linux-packages` branch served by GitHub Pages. Skips with a step-summary note when the repository GPG key secret is not configured.

`.github/workflows/e2e.yml` runs the browser end-to-end suite and the native desktop suite on Linux,
macOS, and Windows for app-source changes; the suites upload screenshots, logs, traces, and reports
as workflow artifacts. The desktop matrix includes Ubuntu 22.04 x86_64, Ubuntu 24.04 ARM64, macOS,
and Windows; an additional scaled, short-screen Wayland layout job uses headless Weston. That is
five desktop jobs plus one browser job. The browser deadline is 60 minutes and desktop deadlines
are 20 minutes. Linux test runners need the
GStreamer base, good, bad, and libav plugins for HTML video decoding, matching the packaged app's
media dependencies. See `scripts/e2e/README.md` for local prerequisites and commands.

`.github/workflows/feedback-worker.yml` runs `node --check` and the Worker request-handling suite
for feedback Worker source, test, or workflow changes on `main` and `X.Y` branches, plus manual
dispatch.

Build and E2E supersede older runs per branch or PR. Push and PR checks stay separate.
Release tags and manual packaging runs stay isolated and are never cancelled.

The app workflow runs only when app source changes — `src/**`, `src-tauri/**`, `index.html`,
`public/**`, packaging and config files, `tools/tauri-cli/**`, the validator scripts the build runs,
and `.github/workflows/build.yml`. Pushes that only touch docs, the site, or repo metadata do not trigger a
platform build.
Each platform build installs the locked Tauri CLI from `tools/tauri-cli/package-lock.json` instead
of installing the full frontend toolchain again; `scripts/check-build-tools.mjs` verifies that its
package integrity matches the root lockfile. Site changes run Site Checks. Browser source and
generated browser-asset changes also run Site Browser Build, which rebuilds and checks the committed
browser output. Each workflow watches its own definition. Both site workflows cover `main` and `X.Y` version branches, plus manual runs.
Site Browser Build watches all `src/**` because the browser bundle shares source with the desktop
app, and all `site/**`, so marketing-only and crawler-file changes also rebuild the browser bundle. It reuses
the installed prebuilt FFmpeg core; it does not compile FFmpeg from source.

## Known pitfalls

- `npm audit` is run in CI; high-severity advisories fail the frontend job on PRs as well as pushes. Add a frontend advisory to an ignore-list only when upstream is the blocker.
- Rust audit ignores live in `src-tauri/.cargo/audit.toml` and are almost all Tauri/GTK transitives. If a new advisory appears for code we actually control, fix it.
- The Tauri window is opaque (`transparent: false`), while inner app surfaces still use glass-style translucency. Keep `--bg` fully opaque so WebView/Desktop compositor quirks cannot bleed through.
- `convertFileSrc` is required for local file URLs in the video preview; paths fed directly to `<video src>` will fail under the asset-protocol CSP. The CSP lives in `src-tauri/tauri.conf.json` → `app.security.csp`.
- Linux uses the same HTML `<video>` scrubbing and Tauri-controlled Play/Stop trim controls as other platforms. AppImage builds must enable `bundleMediaFramework` and install the GStreamer base, good, bad (including the H.264 parser), and libav plugins before packaging. Do not add an FFmpeg preview-rendering fallback for sources WebKitGTK cannot load; surface the HTML player error instead.
- The asset protocol's static scope (`assetProtocol.scope` in `tauri.conf.json`) is empty by design; access is granted at runtime per selected file via `app.asset_protocol_scope()` at the file-open routes in `lib.rs`, the probe/preview/compression commands in `commands/compression.rs`, and folder import in `commands/files.rs`. If a user reports a path refused by the asset protocol, check that one of those routes granted the path before preview.
- EncodersDialog is `React.lazy` + `Suspense` — don't import it eagerly in `App.tsx`, that re-grows the entry bundle.
- Tests default to a **Node** environment, and the Tauri runtime APIs are mocked in `src/__mocks__/@tauri-apps/api/*`. Browser component tests opt into the existing **happy-dom** environment; mock metadata, encoder, and external download requests at their boundaries. Keep pure helpers in Node and native behavior in Rust unit tests; do not add another DOM test environment.
