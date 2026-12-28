//! Remove only known, private WebKit stores belonging to the 7.9 editor.
use std::{fs, os::unix::fs::MetadataExt, path::Path};

fn owned_directory(path: &Path) -> bool {
    // SAFETY: geteuid takes no arguments and reads the process identity.
    let uid = unsafe { libc::geteuid() };
    path.symlink_metadata()
        .is_ok_and(|m| m.is_dir() && m.uid() == uid && m.mode() & 0o022 == 0)
}

fn clear(base: &Path, relative: &str) {
    let mut path = base.to_owned();
    if !owned_directory(base) {
        return;
    }
    for part in relative.split('/') {
        path.push(part);
        if !owned_directory(&path) {
            return;
        }
    }
    if fs::remove_dir_all(path).is_err() {
        crate::log::vidcord_log("Could not remove a retired vidcord WebKit cache");
    }
}

pub fn retire() {
    let Some(data) = dirs::data_local_dir().filter(|p| p.is_absolute()) else {
        return;
    };
    if !data
        .join("vidcord/settings.json")
        .symlink_metadata()
        .is_ok_and(|m| m.is_file())
    {
        return;
    }
    #[cfg(target_os = "linux")]
    {
        // Wry 0.54 uses Tauri's local data directory for both WebKitGTK
        // stores. The parent can contain other files, including user data.
        let profile = data.join("com.cyroz1.vidcord");
        for name in ["WebKitCache", "CacheStorage", "localstorage", "mediakeys"] {
            clear(&profile, name);
        }
    }
    #[cfg(target_os = "macos")]
    if let Some(home) = dirs::home_dir().filter(|p| p.is_absolute()) {
        let library = home.join("Library");
        clear(&library, "WebKit/com.cyroz1.vidcord");
        clear(&library, "Caches/com.cyroz1.vidcord/WebKit");
    }
}

#[test]
fn cleanup_is_scoped_and_skips_links() {
    use std::os::unix::fs::symlink;
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    fs::create_dir_all(root.join("profile/WebKitCache")).unwrap();
    fs::write(root.join("profile/WebKitCache/old"), b"cache").unwrap();
    fs::write(root.join("profile/settings.json"), b"keep").unwrap();
    symlink(root.join("profile"), root.join("other")).unwrap();
    clear(root, "other/WebKitCache");
    assert!(root.join("profile/WebKitCache/old").exists());
    clear(root, "profile/WebKitCache");
    assert!(!root.join("profile/WebKitCache").exists());
    assert!(root.join("profile/settings.json").is_file());
}
