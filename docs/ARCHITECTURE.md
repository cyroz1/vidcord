# vidcord 8.0 architecture

The desktop editor runs from [native/src/main.rs](../native/src/main.rs). See the [native guide](../native/README.md) for the decoder, GPU export paths, controls and verification.

- [app.rs](../native/src/app.rs) owns editor state and job lifetimes. [ui.rs](../native/src/ui.rs) renders the window.
- [media.rs](../native/src/media.rs) handles import, export preparation and output publication. [compression.rs](../native/src/commands/compression.rs) owns FFmpeg processes, output reservations, cancellation and retries.
- [preview.rs](../native/src/preview.rs) manages the frame cache and portable decoder. [mf.rs](../native/src/preview/mf.rs) handles Windows hardware decoding.
- [updates.rs](../native/src/commands/updates.rs) verifies release assets. [package-native.mjs](../scripts/package-native.mjs) uses the locked installer generator to package the native binary.
- [WebApp.tsx](../src/web/WebApp.tsx) and [WebEditor.tsx](../src/web/WebEditor.tsx) run the independent hosted editor. [ffmpegEngine.ts](../src/web/ffmpegEngine.ts) owns the browser worker and WebAssembly filesystem.
- [build.yml](../.github/workflows/build.yml) runs release checks and packaging. Publication requires a release tag.

For the previous desktop architecture see the [7.9 source guide](https://github.com/cyroz1/vidcord/blob/v7.9/docs/ARCHITECTURE.md).
