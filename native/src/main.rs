#![cfg_attr(all(windows, not(debug_assertions)), windows_subsystem = "windows")]
// Build the same media and file ownership code as Tauri, without linking a WebView.
mod app;
#[cfg(feature = "e2e")]
mod bench;
#[allow(dead_code)]
#[path = "../../src-tauri/src/commands/compression.rs"]
mod compression;
mod events;
#[allow(dead_code, unused_imports)]
#[path = "../../src-tauri/src/ffmpeg.rs"]
mod ffmpeg;
#[allow(dead_code)]
#[path = "../../src-tauri/src/gpu.rs"]
mod gpu;
#[allow(dead_code)]
#[path = "../../src-tauri/src/log.rs"]
mod log;
mod media;
mod preview;
#[allow(dead_code)]
#[path = "../../src-tauri/src/settings.rs"]
mod settings;
mod ui;
fn main() {
    ui::run()
}

#[cfg(test)]
mod tests;
