#![cfg_attr(all(windows, not(debug_assertions)), windows_subsystem = "windows")]
// Build the same media and file ownership code as Tauri, without linking a WebView.
mod app;
#[cfg(feature = "e2e")]
mod bench;
#[allow(dead_code)]
#[path = "../../src-tauri/src/commands/compression.rs"]
mod compression;
mod desktop;
#[cfg(not(target_os = "macos"))]
mod integration;
#[cfg(target_os = "macos")]
mod macos;
#[cfg(target_os = "linux")]
use desktop as files;
mod events;
static INSTANCE: std::sync::Mutex<Option<desktop::Instance>> = std::sync::Mutex::new(None);
mod commands {
    pub(crate) use crate::compression;
}
#[allow(dead_code)]
#[path = "../../src-tauri/src/commands/encoders.rs"]
mod encoders;
#[allow(dead_code)]
#[path = "../../src-tauri/src/commands/feedback.rs"]
mod feedback;
#[allow(dead_code)]
#[path = "../../src-tauri/src/commands/updates.rs"]
mod updates;
#[allow(deprecated)] // Same ring provider as the desktop backend.
fn install_default_crypto_provider() {
    let _ = rustls::crypto::ring::default_provider().install_default();
}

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
mod services;
#[allow(dead_code)]
#[path = "../../src-tauri/src/settings.rs"]
mod settings;
mod ui;
fn main() {
    #[cfg(target_os = "macos")]
    {
        let path = std::env::var_os("PATH").unwrap_or_default();
        let search = std::env::split_paths(&path).chain(
            [
                "/opt/homebrew/bin",
                "/usr/local/bin",
                "/opt/homebrew/opt/ffmpeg-full/bin",
                "/usr/local/opt/ffmpeg-full/bin",
            ]
            .map(std::path::PathBuf::from),
        );
        if let Ok(p) = std::env::join_paths(search) {
            std::env::set_var("PATH", p)
        }
    }
    #[cfg(target_os = "linux")]
    if std::env::args_os()
        .nth(1)
        .is_some_and(|s| s == "--clipboard-owner")
    {
        if integration::serve_clipboard().is_err() {
            std::process::exit(1)
        }
        return;
    }
    if !cfg!(feature = "e2e") {
        match desktop::Instance::acquire() {
            Ok(None) => return,
            Ok(Some(instance)) => *INSTANCE.lock().unwrap() = Some(instance),
            Err(e) => log::vidcord_log(&format!("Instance forwarding unavailable: {e}")),
        }
    }
    install_default_crypto_provider();
    #[cfg(target_os = "macos")]
    let _documents = macos::listen();
    ui::run()
}

#[cfg(test)]
mod tests;
