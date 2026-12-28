# vidcord software renderer

This is a local copy of [egui_software_backend 0.0.3](https://crates.io/crates/egui_software_backend/0.0.3)
under the included MIT or Apache 2.0 licenses. The application owns its winit
event loop, so this package enables only the upstream std feature by default.

Changes to the upstream source are confined to two files.

- `src/lib.rs` copies the opaque client surface directly, skips composition
  on clean frames and skips hidden layers beneath fully opaque tiles.
- `src/raster/rect.rs` checks the final source span before copying a scaled
  rectangle. Opaque linear previews reuse horizontal sample coordinates and
  two normalized source rows. Translucent images keep the general sampler.

The native test target also builds the unmodified crate as `reference_renderer`.
When changing the renderer, run these commands from the repository root.

```sh
cargo test --manifest-path native/Cargo.toml --locked --release --features e2e
cargo test --manifest-path native/Cargo.toml --locked --release --features e2e native_frame_cost -- --ignored --nocapture
```

The benchmark alternates the two renderers on identical 925 × 1390 paint jobs.
It includes shared UI and tessellation time and measures 200 frames after 20
warmups per case. It excludes OS presentation, video decoding and input delivery.
