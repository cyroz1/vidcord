# Third-party notices

## FFmpeg WebAssembly

The hosted browser bundle serves `@ffmpeg/core` version `0.12.10` or later, a WebAssembly
build of FFmpeg licensed under the GNU General Public License version 2 or
later. The package is published from the [ffmpeg.wasm repository](https://github.com/ffmpegwasm/ffmpeg.wasm).

The browser runtime also uses `@ffmpeg/ffmpeg`, an MIT-licensed package from
that repository. Its notices and source are available
through the package distribution and repository.

## Native desktop

The Rust editor uses [egui](https://github.com/emilk/egui), [winit](https://github.com/rust-windowing/winit)
and [CPAL](https://github.com/RustAudio/cpal). See the [Cargo manifest](../native/Cargo.toml)
and [lockfile](../native/Cargo.lock) for the dependency set. The desktop editor
runs the host FFmpeg and FFprobe programs. Linux AppImages contain the native
executable, desktop integration files, icons and AppImage runtime. The browser
WebAssembly distribution described above is separate.
