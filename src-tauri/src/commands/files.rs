use std::collections::{HashMap, HashSet};
#[cfg(target_os = "linux")]
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering};
use std::sync::Mutex;
#[cfg(any(target_os = "linux", target_os = "macos"))]
use std::time::Duration;
use std::time::Instant;

use crate::log::vidcord_log;
use tauri::{AppHandle, Emitter, Manager};

#[cfg(any(target_os = "linux", target_os = "macos"))]
const DESKTOP_COMMAND_TIMEOUT: Duration = Duration::from_secs(4);
#[cfg(any(target_os = "linux", target_os = "macos"))]
const DESKTOP_COMMAND_POLL_INTERVAL: Duration = Duration::from_millis(20);

#[cfg(any(target_os = "linux", target_os = "macos"))]
fn wait_for_desktop_child(
    mut child: std::process::Child,
) -> std::io::Result<Option<std::process::ExitStatus>> {
    let deadline = Instant::now() + DESKTOP_COMMAND_TIMEOUT;
    loop {
        if let Some(status) = child.try_wait()? {
            return Ok(Some(status));
        }
        if Instant::now() >= deadline {
            let _ = child.kill();
            let _ = child.wait();
            return Ok(None);
        }
        std::thread::sleep(DESKTOP_COMMAND_POLL_INTERVAL);
    }
}

#[cfg(any(target_os = "linux", target_os = "macos"))]
fn run_desktop_command(command: &mut std::process::Command) -> std::io::Result<bool> {
    command
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null());
    wait_for_desktop_child(command.spawn()?).map(|status| status.is_some_and(|s| s.success()))
}

#[cfg(any(target_os = "linux", test))]
fn without_appimage_library_paths(appdir: &str, library_path: &str) -> String {
    let appdir = appdir.trim_end_matches('/');
    if appdir.is_empty() {
        return library_path.to_string();
    }

    library_path
        .split(':')
        .filter(|entry| {
            *entry != appdir
                && !entry
                    .strip_prefix(appdir)
                    .is_some_and(|suffix| suffix.starts_with('/'))
        })
        .collect::<Vec<_>>()
        .join(":")
}

#[cfg(target_os = "linux")]
pub(crate) fn configure_desktop_command(command: &mut Command) {
    if let (Ok(appdir), Ok(library_path)) =
        (std::env::var("APPDIR"), std::env::var("LD_LIBRARY_PATH"))
    {
        // AppRun prepends bundled libraries needed by vidcord itself. Host
        // desktop helpers must use host libraries or file managers can fail to
        // start with GLib symbol/version errors.
        let library_path = without_appimage_library_paths(&appdir, &library_path);
        command.env_remove("LD_LIBRARY_PATH");
        if !library_path.is_empty() {
            command.env("LD_LIBRARY_PATH", library_path);
        }
    }
}

/// State bucket for files received via Apple Events or CLI args before the
/// frontend listener is registered.
pub struct PendingFile(pub std::sync::Mutex<Option<Vec<String>>>);

#[derive(serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ExpandedImportPaths {
    pub video_paths: Vec<String>,
    pub skipped_non_video_files: usize,
    pub skipped_folder_links: usize,
    pub unreadable_items: usize,
    pub folders_scanned: usize,
    /// True when the scan stopped at `MAX_IMPORT_SCAN_ENTRIES` instead of
    /// walking the whole selection, so the result is knowingly incomplete.
    pub truncated: bool,
    /// True when the scan stopped early because a newer selection
    /// superseded it, so the result is knowingly incomplete.
    pub superseded: bool,
}

/// Hard bound on one folder-import scan (root paths plus every directory
/// entry discovered). Without it, dropping a drive root walks the whole
/// volume; at the cap the scan stops and reports `truncated`.
const MAX_IMPORT_SCAN_ENTRIES: usize = 100_000;

/// The desktop video extensions, kept in sync with the picker filters and
/// file associations by `scripts/check-video-extensions.mjs`.
const VIDEO_EXTENSIONS: &[&str] = &["mp4", "avi", "mov", "mkv", "flv", "wmv", "webm"];

#[derive(serde::Serialize, Clone)]
#[serde(rename_all = "camelCase")]
struct ImportScanProgress {
    scan_id: String,
    items_discovered: usize,
    videos_found: usize,
    folders_scanned: usize,
}

struct ImportScanReporter {
    app: AppHandle,
    scan_id: String,
    generation: u64,
    items_discovered: usize,
    videos_found: usize,
    folders_scanned: usize,
    last_emitted_at: Instant,
}

impl ImportScanReporter {
    fn emit_if_due(&mut self, force: bool) {
        let now = Instant::now();
        if !force
            && now.duration_since(self.last_emitted_at) < std::time::Duration::from_millis(500)
        {
            return;
        }
        if import_scan_superseded(self.generation) {
            return;
        }

        let progress = ImportScanProgress {
            scan_id: self.scan_id.clone(),
            items_discovered: self.items_discovered,
            videos_found: self.videos_found,
            folders_scanned: self.folders_scanned,
        };
        let _ = self.app.emit("import-scan-progress", progress);
        self.last_emitted_at = now;
    }
}

/// Monotonic backend generations identify scans independently of the opaque
/// caller IDs, which change when the WebView reloads. Keeping the high-water
/// mark after a scan finishes prevents a late worker from becoming current
/// again when a caller ID is reused.
struct ImportScanState {
    latest_generation: u64,
}

impl ImportScanState {
    fn claim_next(&mut self) -> u64 {
        self.latest_generation = self.latest_generation.saturating_add(1);
        self.latest_generation
    }

    fn is_superseded(&self, generation: u64) -> bool {
        self.latest_generation != generation
    }
}

static IMPORT_SCAN_STATE: std::sync::Mutex<ImportScanState> =
    std::sync::Mutex::new(ImportScanState {
        latest_generation: 0,
    });

fn lock_import_scan_state() -> std::sync::MutexGuard<'static, ImportScanState> {
    IMPORT_SCAN_STATE
        .lock()
        .unwrap_or_else(|error| error.into_inner())
}

fn claim_import_scan_generation() -> u64 {
    lock_import_scan_state().claim_next()
}

fn import_scan_superseded(generation: u64) -> bool {
    lock_import_scan_state().is_superseded(generation)
}

/// Grants the user-selected roots to Tauri's runtime asset-protocol scope,
/// so videos reached through a folder import can be previewed later without
/// a broad static scope in `tauri.conf.json`. Selected folders are granted
/// recursively; selected files are granted individually.
fn grant_import_paths_to_asset_scope(app: &AppHandle, paths: &[String]) {
    use tauri::Manager;

    let scope = app.asset_protocol_scope();
    for raw_path in paths {
        let path = std::path::PathBuf::from(raw_path);
        match std::fs::metadata(&path) {
            Ok(metadata) if metadata.is_dir() => {
                let _ = scope.allow_directory(&path, true);
            }
            Ok(metadata) if metadata.is_file() => {
                let _ = scope.allow_file(&path);
            }
            _ => {}
        }
    }
}

#[tauri::command]
pub async fn expand_import_paths(
    app: AppHandle,
    paths: Vec<String>,
    scan_id: String,
) -> Result<ExpandedImportPaths, String> {
    // The scan walk stops at MAX_IMPORT_SCAN_ENTRIES, so more roots than
    // that can never produce a complete result; reject the request
    // instead of granting scope for roots that will never be reached.
    if paths.len() > MAX_IMPORT_SCAN_ENTRIES {
        return Err(format!(
            "Too many items in one import ({} maximum).",
            MAX_IMPORT_SCAN_ENTRIES
        ));
    }
    // Claim at command entry, before path grants can block. Otherwise an
    // older request with a slow grant could claim after a newer selection
    // and supersede the user's latest scan.
    let generation = claim_import_scan_generation();
    tokio::task::spawn_blocking(move || {
        // The scan walk stops at MAX_IMPORT_SCAN_ENTRIES, so roots past the
        // cap can never be reached; granting them anyway would do unbounded
        // metadata and scope work for a superseded or oversized selection.
        if !import_scan_superseded(generation) {
            let grant_count = paths.len().min(MAX_IMPORT_SCAN_ENTRIES);
            grant_import_paths_to_asset_scope(&app, &paths[..grant_count]);
        }
        expand_import_paths_blocking(app, paths, scan_id, generation)
    })
    .await
    .map_err(|error| error.to_string())
}

fn expand_import_paths_blocking(
    app: AppHandle,
    paths: Vec<String>,
    scan_id: String,
    generation: u64,
) -> ExpandedImportPaths {
    let mut reporter = ImportScanReporter {
        app,
        scan_id,
        generation,
        items_discovered: paths.len(),
        videos_found: 0,
        folders_scanned: 0,
        last_emitted_at: Instant::now(),
    };
    reporter.emit_if_due(true);

    let mut pending = paths
        .into_iter()
        .rev()
        .map(|path| (std::path::PathBuf::from(path), true))
        .collect::<Vec<_>>();
    let mut visited_directories = HashSet::new();
    let mut seen_videos = HashSet::new();
    let mut video_paths = Vec::new();
    let mut skipped_non_video_files = 0;
    let mut skipped_folder_links = 0;
    let mut unreadable_items = 0;
    let mut folders_scanned = 0;
    let mut superseded = false;
    let mut truncated = false;

    while let Some((path, is_selected_root)) = pending.pop() {
        // Supersede and cap checks run once per pending item and once per
        // read_dir batch below, not on a 256-item cadence keyed off a
        // counter that also counts root paths.
        if import_scan_superseded(generation) {
            superseded = true;
            break;
        }
        if reporter.items_discovered >= MAX_IMPORT_SCAN_ENTRIES {
            truncated = true;
            break;
        }
        let metadata_result = if is_selected_root {
            std::fs::metadata(&path)
        } else {
            std::fs::symlink_metadata(&path)
        };
        let entry_metadata = match metadata_result {
            Ok(metadata) => metadata,
            Err(_) => {
                unreadable_items += 1;
                continue;
            }
        };
        let entry_is_symlink = entry_metadata.file_type().is_symlink();
        let metadata = if entry_is_symlink {
            match std::fs::metadata(&path) {
                Ok(metadata) if metadata.is_dir() => {
                    skipped_folder_links += 1;
                    continue;
                }
                Ok(metadata) => metadata,
                Err(_) => {
                    unreadable_items += 1;
                    continue;
                }
            }
        } else {
            entry_metadata
        };

        if metadata.is_dir() {
            let directory = std::fs::canonicalize(&path).unwrap_or_else(|_| path.clone());
            if !visited_directories.insert(import_path_key(&directory)) {
                continue;
            }
            folders_scanned += 1;
            reporter.folders_scanned = folders_scanned;

            let entries = match std::fs::read_dir(&path) {
                Ok(entries) => entries,
                Err(_) => {
                    unreadable_items += 1;
                    continue;
                }
            };
            let mut children = Vec::new();
            for entry in entries {
                match entry {
                    Ok(entry) => {
                        if reporter.items_discovered >= MAX_IMPORT_SCAN_ENTRIES {
                            truncated = true;
                            break;
                        }
                        children.push(entry.path());
                        reporter.items_discovered += 1;
                        reporter.emit_if_due(false);
                    }
                    Err(_) => unreadable_items += 1,
                }
            }
            // One supersede check per read_dir batch: a superseded scan
            // drops its pending queue here, and the payload's `superseded`
            // flag accounts for the work it did not finish.
            if import_scan_superseded(generation) {
                superseded = true;
                break;
            }
            if truncated {
                break;
            }
            children.sort();
            pending.extend(children.into_iter().rev().map(|child| (child, false)));
            continue;
        }

        if !metadata.is_file() {
            continue;
        }

        let is_video = path
            .extension()
            .and_then(|extension| extension.to_str())
            .is_some_and(|extension| {
                VIDEO_EXTENSIONS
                    .iter()
                    .any(|supported| extension.eq_ignore_ascii_case(supported))
            });
        if !is_video {
            skipped_non_video_files += 1;
            continue;
        }

        // Dedupe without canonicalizing every video file (one of the most
        // expensive path syscalls on Windows and network drives): the key
        // is the lexically normalized traversal path, so the same file
        // spelled with `./`, `../`, or duplicate separators still dedupes.
        // Only selected roots and symlinked files are canonicalized, since
        // those are the spellings lexical normalization cannot reconcile
        // (a root picked directly and again through its parent folder, or
        // a file symlink and its target).
        let dedupe_key = if is_selected_root || entry_is_symlink {
            std::fs::canonicalize(&path).unwrap_or_else(|_| normalize_lexical_path(&path))
        } else {
            normalize_lexical_path(&path)
        };
        if seen_videos.insert(dedupe_key) {
            let video_path = if path.is_absolute() {
                path
            } else {
                std::fs::canonicalize(&path).unwrap_or(path)
            };
            video_paths.push(video_path.to_string_lossy().into_owned());
            reporter.videos_found = video_paths.len();
            reporter.emit_if_due(false);
        }
    }

    if !superseded {
        reporter.emit_if_due(true);
    }
    ExpandedImportPaths {
        video_paths,
        skipped_non_video_files,
        skipped_folder_links,
        unreadable_items,
        folders_scanned,
        truncated,
        superseded,
    }
}

/// Lexically resolves `.` and `..` components without touching the
/// filesystem, so path spellings of the same file compare equal. `..` at
/// the root is dropped, matching how the OS resolves it there; a leading
/// `..` on a relative path is preserved, since it climbs above the base.
fn normalize_lexical_path(path: &std::path::Path) -> std::path::PathBuf {
    use std::path::Component;

    let mut rooted = false;
    let mut normalized = std::path::PathBuf::new();
    for component in path.components() {
        match component {
            Component::CurDir => {}
            Component::ParentDir => {
                // Only a normal component can be cancelled out. A leading
                // `..` on a relative path climbs above the base, so it
                // must be preserved: dropping it would make different
                // files (a/../x and ../x) compare equal.
                let can_pop = normalized
                    .components()
                    .next_back()
                    .is_some_and(|last| matches!(last, Component::Normal(_)));
                if can_pop {
                    normalized.pop();
                } else if !rooted {
                    normalized.push("..");
                }
            }
            Component::RootDir => {
                rooted = true;
                normalized.push(std::path::MAIN_SEPARATOR.to_string());
            }
            Component::Prefix(prefix) => {
                rooted = true;
                normalized.push(prefix.as_os_str());
            }
            Component::Normal(part) => normalized.push(part),
        }
    }
    if normalized.as_os_str().is_empty() {
        normalized.push(".");
    }
    normalized
}

fn import_path_key(path: &std::path::Path) -> String {
    let path = path.to_string_lossy().into_owned();
    #[cfg(target_os = "windows")]
    {
        path.to_lowercase()
    }
    #[cfg(not(target_os = "windows"))]
    {
        path
    }
}

#[tauri::command]
pub async fn show_in_file_explorer(path: String) -> Result<(), String> {
    show_files_in_file_explorer(vec![path]).await
}

#[tauri::command]
pub async fn show_files_in_file_explorer(paths: Vec<String>) -> Result<(), String> {
    tokio::task::spawn_blocking(move || show_files_in_file_explorer_blocking(paths))
        .await
        .map_err(|e| e.to_string())?
}

fn show_files_in_file_explorer_blocking(paths: Vec<String>) -> Result<(), String> {
    if paths.is_empty() {
        return Err("No output files are available to reveal.".to_string());
    }

    let files = paths
        .into_iter()
        .map(|path| std::fs::canonicalize(&path).unwrap_or_else(|_| std::path::PathBuf::from(path)))
        .collect::<Vec<_>>();

    #[cfg(target_os = "windows")]
    return show_files_in_file_explorer_windows(&files);

    #[cfg(target_os = "macos")]
    return show_files_in_file_explorer_macos(&files);

    #[cfg(target_os = "linux")]
    return show_files_in_file_explorer_linux(&files);

    #[allow(unreachable_code)]
    Err("Revealing files is not supported on this platform.".to_string())
}

#[cfg(target_os = "windows")]
struct WindowsItemIdList(*mut windows_sys::Win32::UI::Shell::Common::ITEMIDLIST);

#[cfg(target_os = "windows")]
impl Drop for WindowsItemIdList {
    fn drop(&mut self) {
        if !self.0.is_null() {
            unsafe {
                windows_sys::Win32::UI::Shell::ILFree(self.0);
            }
        }
    }
}

#[cfg(target_os = "windows")]
struct WindowsComGuard {
    initialized: bool,
}

#[cfg(target_os = "windows")]
impl WindowsComGuard {
    fn initialize() -> Self {
        let initialized =
            unsafe { windows_sys::Win32::System::Com::CoInitialize(std::ptr::null()) >= 0 };
        Self { initialized }
    }
}

#[cfg(target_os = "windows")]
impl Drop for WindowsComGuard {
    fn drop(&mut self) {
        if self.initialized {
            unsafe {
                windows_sys::Win32::System::Com::CoUninitialize();
            }
        }
    }
}

#[cfg(target_os = "windows")]
fn show_files_in_file_explorer_windows(files: &[std::path::PathBuf]) -> Result<(), String> {
    use std::collections::HashMap;
    use std::os::windows::ffi::OsStrExt;
    use windows_sys::Win32::UI::Shell::Common::ITEMIDLIST;
    use windows_sys::Win32::UI::Shell::{ILCreateFromPathW, SHOpenFolderAndSelectItems};

    let _com = WindowsComGuard::initialize();
    let files = files
        .iter()
        .map(|file| normalize_windows_shell_path(file.as_path()))
        .collect::<Vec<_>>();
    let mut grouped = HashMap::<std::path::PathBuf, Vec<&std::path::Path>>::new();
    for file in &files {
        let parent = file.parent().ok_or_else(|| {
            format!(
                "Could not determine the output folder for {}.",
                file.display()
            )
        })?;
        grouped.entry(parent.to_path_buf()).or_default().push(file);
    }

    for (parent, files) in grouped {
        let parent_wide = parent
            .as_os_str()
            .encode_wide()
            .chain(std::iter::once(0))
            .collect::<Vec<_>>();
        let parent_item = unsafe { ILCreateFromPathW(parent_wide.as_ptr()) };
        if parent_item.is_null() {
            return Err(format!(
                "Could not open the output folder {}.",
                parent.display()
            ));
        }
        let _parent_item = WindowsItemIdList(parent_item);

        let mut item_lists = Vec::with_capacity(files.len());
        for file in files {
            let file_wide = file
                .as_os_str()
                .encode_wide()
                .chain(std::iter::once(0))
                .collect::<Vec<_>>();
            let item = unsafe { ILCreateFromPathW(file_wide.as_ptr()) };
            if item.is_null() {
                return Err(format!(
                    "Could not select the output file {}.",
                    file.display()
                ));
            }
            item_lists.push(WindowsItemIdList(item));
        }
        let item_pointers = item_lists
            .iter()
            .map(|item| item.0 as *const ITEMIDLIST)
            .collect::<Vec<_>>();
        let result = unsafe {
            SHOpenFolderAndSelectItems(
                parent_item as *const ITEMIDLIST,
                item_pointers.len() as u32,
                item_pointers.as_ptr(),
                0,
            )
        };
        if result != 0 {
            return Err(format!(
                "Could not reveal the output files in {} (HRESULT 0x{:08X}).",
                parent.display(),
                result as u32
            ));
        }
    }
    Ok(())
}

#[cfg(any(target_os = "windows", test))]
fn normalize_windows_shell_path(path: &std::path::Path) -> std::path::PathBuf {
    let path = path.to_string_lossy();
    if let Some(unc_path) = path.strip_prefix(r"\\?\UNC\") {
        return std::path::PathBuf::from(format!(r"\\{unc_path}"));
    }
    if let Some(path) = path.strip_prefix(r"\\?\") {
        return std::path::PathBuf::from(path);
    }
    path.into_owned().into()
}

#[cfg(target_os = "macos")]
fn show_files_in_file_explorer_macos(files: &[std::path::PathBuf]) -> Result<(), String> {
    use objc2_app_kit::NSWorkspace;
    use objc2_foundation::{NSArray, NSString, NSURL};

    let urls = files
        .iter()
        .map(|file| {
            let path = NSString::from_str(&file.to_string_lossy());
            NSURL::fileURLWithPath(&path)
        })
        .collect::<Vec<_>>();
    let urls = NSArray::from_retained_slice(&urls);
    NSWorkspace::sharedWorkspace().activateFileViewerSelectingURLs(&urls);
    Ok(())
}

#[cfg(target_os = "linux")]
pub(crate) fn show_files_in_file_explorer_linux(
    files: &[std::path::PathBuf],
) -> Result<(), String> {
    let uris = files
        .iter()
        .map(|file| {
            url::Url::from_file_path(file)
                // A comma in a file name is legal in a URI, but the
                // array:string argument below is comma-separated, so an
                // unencoded comma splits one file into two bogus URIs.
                .map(|url| url.to_string().replace(',', "%2C"))
                .map_err(|_| format!("Could not create a file URL for {}.", file.display()))
        })
        .collect::<Result<Vec<_>, _>>()?;
    let uri_array = format!("array:string:{}", uris.join(","));

    // Use the org.freedesktop.FileManager1 DBus interface to reveal and select
    // every requested file. This works with Nautilus, Dolphin, Thunar, Nemo, etc.
    let mut dbus_command = Command::new("dbus-send");
    dbus_command.args([
        "--session",
        "--print-reply",
        "--dest=org.freedesktop.FileManager1",
        "/org/freedesktop/FileManager1",
        "org.freedesktop.FileManager1.ShowItems",
        &uri_array,
        "string:",
    ]);
    configure_desktop_command(&mut dbus_command);
    let dbus_ok = run_desktop_command(&mut dbus_command).unwrap_or(false);

    if !dbus_ok {
        let parent = files
            .first()
            .and_then(|file| file.parent())
            .map(|path| path.to_string_lossy().into_owned())
            .unwrap_or_else(|| files[0].to_string_lossy().into_owned());
        let mut open_command = Command::new("xdg-open");
        open_command.arg(&parent);
        // This helper outlives the command that launches it. Keep its inherited
        // stdio from holding the app's log pipes open during shutdown.
        open_command
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null());
        configure_desktop_command(&mut open_command);
        // Wait with the same bounded deadline as the other desktop helpers
        // so the child is reaped instead of dropped unwaited; the exit
        // status of xdg-open carries no reveal verdict, so only a spawn
        // failure is an error here.
        run_desktop_command(&mut open_command).map_err(|e| e.to_string())?;
    }
    Ok(())
}

pub(crate) fn validated_clipboard_file(path: String) -> Result<std::path::PathBuf, String> {
    let file = std::fs::canonicalize(path)
        .map_err(|_| "The completed output file is no longer available.".to_string())?;
    if !file.is_file() {
        return Err("The completed output file is no longer available.".to_string());
    }
    Ok(file)
}

#[cfg(target_os = "windows")]
pub(crate) fn copy_files_to_clipboard_platform(
    _app: &AppHandle,
    files: &[std::path::PathBuf],
) -> Result<(), String> {
    use std::os::windows::ffi::OsStrExt;
    use windows_sys::Win32::Foundation::{GlobalFree, POINT};
    use windows_sys::Win32::System::DataExchange::{
        CloseClipboard, EmptyClipboard, OpenClipboard, SetClipboardData,
    };
    use windows_sys::Win32::System::Memory::{
        GlobalAlloc, GlobalLock, GlobalUnlock, GMEM_MOVEABLE,
    };
    use windows_sys::Win32::System::Ole::CF_HDROP;
    use windows_sys::Win32::UI::Shell::DROPFILES;

    if files.is_empty() {
        return Err("No output files are available to copy.".to_string());
    }
    let mut wide_paths = Vec::new();
    for file in files {
        wide_paths.extend(file.as_os_str().encode_wide());
        wide_paths.push(0);
    }
    wide_paths.push(0);
    let header_size = std::mem::size_of::<DROPFILES>();
    let allocation_size = header_size + wide_paths.len() * std::mem::size_of::<u16>();

    unsafe {
        let memory = GlobalAlloc(GMEM_MOVEABLE, allocation_size);
        if memory.is_null() {
            return Err(format!(
                "Could not allocate clipboard data: {}",
                std::io::Error::last_os_error()
            ));
        }

        let locked = GlobalLock(memory);
        if locked.is_null() {
            let error = std::io::Error::last_os_error();
            GlobalFree(memory);
            return Err(format!("Could not prepare clipboard data: {error}"));
        }

        let header = DROPFILES {
            pFiles: header_size as u32,
            pt: POINT { x: 0, y: 0 },
            fNC: 0,
            fWide: 1,
        };
        std::ptr::copy_nonoverlapping(
            (&header as *const DROPFILES).cast::<u8>(),
            locked.cast::<u8>(),
            header_size,
        );
        std::ptr::copy_nonoverlapping(
            wide_paths.as_ptr().cast::<u8>(),
            locked.cast::<u8>().add(header_size),
            wide_paths.len() * std::mem::size_of::<u16>(),
        );
        GlobalUnlock(memory);

        let mut opened = false;
        for _ in 0..5 {
            if OpenClipboard(std::ptr::null_mut()) != 0 {
                opened = true;
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(20));
        }
        if !opened {
            let error = std::io::Error::last_os_error();
            GlobalFree(memory);
            return Err(format!("Could not open the system clipboard: {error}"));
        }

        if EmptyClipboard() == 0 {
            let error = std::io::Error::last_os_error();
            CloseClipboard();
            GlobalFree(memory);
            return Err(format!("Could not clear the system clipboard: {error}"));
        }

        if SetClipboardData(CF_HDROP as u32, memory).is_null() {
            let error = std::io::Error::last_os_error();
            CloseClipboard();
            GlobalFree(memory);
            return Err(format!("Could not copy the file to the clipboard: {error}"));
        }

        // SetClipboardData owns the allocation after a successful call.
        CloseClipboard();
    }
    Ok(())
}

#[cfg(target_os = "windows")]
pub(crate) fn copy_file_to_clipboard_platform(
    app: &AppHandle,
    file: &std::path::Path,
) -> Result<(), String> {
    copy_files_to_clipboard_platform(app, &[file.to_path_buf()])
}

#[cfg(any(target_os = "macos", test))]
fn macos_clipboard_filename(file: &std::path::Path) -> String {
    file.file_name()
        .map(|name| name.to_string_lossy().into_owned())
        .unwrap_or_else(|| file.to_string_lossy().into_owned())
}

#[cfg(target_os = "macos")]
pub(crate) fn copy_files_to_clipboard_platform(
    _app: &AppHandle,
    files: &[std::path::PathBuf],
) -> Result<(), String> {
    if files.is_empty() {
        return Err("No output files are available to copy.".to_string());
    }

    use objc2::rc::Retained;
    use objc2::runtime::ProtocolObject;
    use objc2_app_kit::{NSPasteboard, NSPasteboardItem, NSPasteboardWriting};
    use objc2_foundation::{NSArray, NSString, NSUTF8StringEncoding, NSURL};

    let pasteboard = NSPasteboard::generalPasteboard();
    let file_url_type = NSString::from_str("public.file-url");
    let utf8_type = NSString::from_str("public.utf8-plain-text");
    let utf16_type = NSString::from_str("public.utf16-external-plain-text");
    let filenames = files
        .iter()
        .map(|file| macos_clipboard_filename(file))
        .collect::<Vec<_>>();
    let combined_filenames = filenames.join("\r");
    let mut items: Vec<Retained<ProtocolObject<dyn NSPasteboardWriting>>> =
        Vec::with_capacity(files.len());

    for (index, file) in files.iter().enumerate() {
        let url = NSURL::from_file_path(file)
            .ok_or_else(|| "Could not create a file URL for the clipboard.".to_string())?;
        let file_reference_url = url.fileReferenceURL().ok_or_else(|| {
            "Could not create a file reference URL for the clipboard.".to_string()
        })?;
        let file_reference = file_reference_url.absoluteString().ok_or_else(|| {
            "Could not read the file reference URL for the clipboard.".to_string()
        })?;
        let file_url_data = file_reference
            .dataUsingEncoding(NSUTF8StringEncoding)
            .ok_or_else(|| "Could not encode the file URL for the clipboard.".to_string())?;
        let item = NSPasteboardItem::new();
        if !item.setData_forType(&file_url_data, &file_url_type) {
            return Err("Could not prepare the file URL for the clipboard.".to_string());
        }
        if index == 0 {
            let names = NSString::from_str(&combined_filenames);
            if !item.setString_forType(&names, &utf8_type)
                || !item.setString_forType(&names, &utf16_type)
            {
                return Err("Could not prepare the file names for the clipboard.".to_string());
            }
        }
        items.push(ProtocolObject::from_retained(item));
    }

    pasteboard.clearContents();
    let items = NSArray::from_retained_slice(&items);
    if !pasteboard.writeObjects(&items) {
        return Err("Could not copy the files to the system clipboard.".to_string());
    }
    Ok(())
}

#[cfg(target_os = "macos")]
pub(crate) fn copy_file_to_clipboard_platform(
    app: &AppHandle,
    file: &std::path::Path,
) -> Result<(), String> {
    copy_files_to_clipboard_platform(app, &[file.to_path_buf()])
}

#[cfg(target_os = "linux")]
pub(crate) fn copy_files_to_clipboard_platform(
    _app: &AppHandle,
    files: &[std::path::PathBuf],
) -> Result<(), String> {
    use std::io::{BufRead, BufReader};
    if files.is_empty() {
        return Err("No output files are available to copy.".to_string());
    }
    let uris = files
        .iter()
        .map(|file| {
            url::Url::from_file_path(file)
                .map(|url| url.to_string())
                .map_err(|_| "Could not create a clipboard file URL.".to_string())
        })
        .collect::<Result<Vec<_>, _>>()?;
    let executable = std::env::current_exe().map_err(|e| e.to_string())?;
    let mut child = Command::new(executable)
        .arg("--vidcord-clipboard-owner")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .map_err(|e| format!("Could not start the clipboard owner: {e}"))?;
    let write_result = child
        .stdin
        .take()
        .ok_or("Could not open clipboard owner input.")
        .and_then(|mut input| {
            serde_json::to_writer(&mut input, &uris).map_err(|_| "Could not send clipboard data.")
        });
    if let Err(error) = write_result {
        let _ = child.kill();
        let _ = child.wait();
        return Err(error.to_string());
    }
    let stdout = child
        .stdout
        .take()
        .ok_or("Could not read clipboard owner status.")?;
    let (sender, receiver) = std::sync::mpsc::sync_channel(1);
    std::thread::spawn(move || {
        let mut line = String::new();
        let ok = BufReader::new(stdout).read_line(&mut line).is_ok() && line.trim() == "ready";
        let _ = sender.send(ok);
    });
    if receiver.recv_timeout(DESKTOP_COMMAND_TIMEOUT) == Ok(true) {
        // Reap the owner when it loses clipboard ownership, without tying its
        // lifetime to the app or leaving a zombie while the app is running.
        std::thread::spawn(move || {
            let _ = child.wait();
        });
        Ok(())
    } else {
        let _ = child.kill();
        let _ = child.wait();
        Err("Could not set the Linux system clipboard.".to_string())
    }
}

/// Run in a dedicated process so GTK can serve clipboard requests even after
/// the main window exits, including on desktops without a clipboard manager.
#[cfg(target_os = "linux")]
pub fn run_clipboard_owner() -> Result<(), String> {
    use std::io::Write;
    let uris: Vec<String> = serde_json::from_reader(std::io::stdin()).map_err(|e| e.to_string())?;
    if uris.is_empty() {
        return Err("No clipboard files.".into());
    }
    gtk::init().map_err(|e| e.to_string())?;
    struct QuitOnDrop(std::rc::Rc<std::cell::Cell<bool>>);
    impl Drop for QuitOnDrop {
        fn drop(&mut self) {
            if self.0.get() {
                gtk::main_quit();
            }
        }
    }
    let active = std::rc::Rc::new(std::cell::Cell::new(false));
    let guard = QuitOnDrop(active.clone());
    const URI_LIST_TARGET: u32 = 0;
    const GNOME_COPIED_FILES_TARGET: u32 = 1;
    const KDE_URI_LIST_TARGET: u32 = 2;
    const KDE_CUT_SELECTION_TARGET: u32 = 3;
    const PORTAL_FILETRANSFER_TARGET: u32 = 4;
    const PORTAL_FILES_TARGET: u32 = 5;
    let uri_list = format!("{}\r\n", uris.join("\r\n"));
    let gnome_copied_files = format!("copy\n{}", uris.join("\n"));
    let mut targets = vec![
        gtk::TargetEntry::new("text/uri-list", gtk::TargetFlags::empty(), URI_LIST_TARGET),
        gtk::TargetEntry::new(
            "x-special/gnome-copied-files",
            gtk::TargetFlags::empty(),
            GNOME_COPIED_FILES_TARGET,
        ),
        gtk::TargetEntry::new(
            "application/x-kde4-urilist",
            gtk::TargetFlags::empty(),
            KDE_URI_LIST_TARGET,
        ),
        gtk::TargetEntry::new(
            "application/x-kde-cutselection",
            gtk::TargetFlags::empty(),
            KDE_CUT_SELECTION_TARGET,
        ),
    ];
    let uri_targets = gtk::TargetList::new(&[]);
    uri_targets.add_uri_targets(URI_LIST_TARGET);
    for (mime, info) in [
        (
            "application/vnd.portal.filetransfer",
            PORTAL_FILETRANSFER_TARGET,
        ),
        ("application/vnd.portal.files", PORTAL_FILES_TARGET),
    ] {
        if uri_targets.find(&gtk::gdk::Atom::intern(mime)).is_some() {
            targets.push(gtk::TargetEntry::new(mime, gtk::TargetFlags::empty(), info));
        }
    }

    let clipboard = gtk::Clipboard::get(&gtk::gdk::SELECTION_CLIPBOARD);
    let has_clipboard_owner = clipboard.set_with_data(&targets, move |_, selection, target| {
        let _keep_alive = &guard;
        match target {
            URI_LIST_TARGET | PORTAL_FILETRANSFER_TARGET | PORTAL_FILES_TARGET => {
                let uri_refs = uris.iter().map(String::as_str).collect::<Vec<_>>();
                let _ = selection.set_uris(&uri_refs);
            }
            GNOME_COPIED_FILES_TARGET => {
                let atom = gtk::gdk::Atom::intern("x-special/gnome-copied-files");
                selection.set(&atom, 8, gnome_copied_files.as_bytes());
            }
            KDE_URI_LIST_TARGET => {
                let atom = gtk::gdk::Atom::intern("application/x-kde4-urilist");
                selection.set(&atom, 8, uri_list.as_bytes());
            }
            KDE_CUT_SELECTION_TARGET => {
                let atom = gtk::gdk::Atom::intern("application/x-kde-cutselection");
                selection.set(&atom, 8, b"0");
            }
            _ => {}
        }
    });
    if !has_clipboard_owner {
        return Err("Could not own clipboard.".into());
    }
    active.set(true);
    println!("ready");
    std::io::stdout().flush().map_err(|e| e.to_string())?;
    gtk::main();
    active.set(false);
    Ok(())
}

#[cfg(target_os = "linux")]
pub(crate) fn copy_file_to_clipboard_platform(
    app: &AppHandle,
    file: &std::path::Path,
) -> Result<(), String> {
    copy_files_to_clipboard_platform(app, &[file.to_path_buf()])
}

#[tauri::command]
pub async fn copy_file_to_clipboard(app: AppHandle, path: String) -> Result<(), String> {
    tokio::task::spawn_blocking(move || {
        let file = validated_clipboard_file(path)?;
        copy_file_to_clipboard_platform(&app, &file)
    })
    .await
    .map_err(|e| e.to_string())?
}

#[tauri::command]
pub async fn copy_files_to_clipboard(app: AppHandle, paths: Vec<String>) -> Result<(), String> {
    tokio::task::spawn_blocking(move || {
        let files = paths
            .into_iter()
            .map(validated_clipboard_file)
            .collect::<Result<Vec<_>, _>>()?;
        copy_files_to_clipboard_platform(&app, &files)
    })
    .await
    .map_err(|e| e.to_string())?
}

/// File paths currently on the native clipboard (files copied in Explorer,
/// Finder, or a file manager), for the paste-to-load flow. An unreadable or
/// file-free clipboard is an empty list, not an error: the frontend then
/// falls back to pasted file data and finally to a "nothing to paste" toast.
#[tauri::command]
pub async fn read_clipboard_file_paths(app: AppHandle) -> Vec<String> {
    tokio::task::spawn_blocking(move || read_clipboard_file_paths_platform(&app))
        .await
        .unwrap_or_default()
}

#[cfg(target_os = "windows")]
fn read_clipboard_file_paths_platform(_app: &AppHandle) -> Vec<String> {
    use windows_sys::Win32::System::DataExchange::{
        CloseClipboard, GetClipboardData, OpenClipboard,
    };
    use windows_sys::Win32::System::Ole::CF_HDROP;
    use windows_sys::Win32::UI::Shell::DragQueryFileW;

    let mut opened = false;
    for _ in 0..5 {
        if unsafe { OpenClipboard(std::ptr::null_mut()) } != 0 {
            opened = true;
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(20));
    }
    if !opened {
        return Vec::new();
    }
    let mut paths = Vec::new();
    unsafe {
        let handle = GetClipboardData(CF_HDROP as u32);
        if !handle.is_null() {
            let count = DragQueryFileW(handle, u32::MAX, std::ptr::null_mut(), 0);
            for index in 0..count {
                let length = DragQueryFileW(handle, index, std::ptr::null_mut(), 0);
                if length == 0 {
                    continue;
                }
                let mut buffer = vec![0u16; length as usize + 1];
                let written =
                    DragQueryFileW(handle, index, buffer.as_mut_ptr(), buffer.len() as u32);
                if written > 0 {
                    buffer.truncate(written as usize);
                    paths.push(String::from_utf16_lossy(&buffer));
                }
            }
        }
        CloseClipboard();
    }
    paths
}

#[cfg(target_os = "macos")]
fn read_clipboard_file_paths_platform(_app: &AppHandle) -> Vec<String> {
    use objc2_app_kit::NSPasteboard;
    use objc2_foundation::NSString;

    // Finder and modern apps publish one pasteboard item per file with a
    // `public.file-url` string — the same representation the copy command
    // above writes.
    let pasteboard = NSPasteboard::generalPasteboard();
    let file_url_type = NSString::from_str("public.file-url");
    let mut paths = Vec::new();
    if let Some(items) = pasteboard.pasteboardItems() {
        for item in items.iter() {
            if let Some(url_string) = item.stringForType(&file_url_type) {
                if let Some(path) = url::Url::parse(&url_string.to_string())
                    .ok()
                    .and_then(|url| url.to_file_path().ok())
                {
                    paths.push(path.to_string_lossy().into_owned());
                }
            }
        }
    }
    paths
}

#[cfg(target_os = "linux")]
fn read_clipboard_file_paths_platform(app: &AppHandle) -> Vec<String> {
    // Start the asynchronous GTK request on the main thread. Only the
    // blocking worker waits for the clipboard owner to reply.
    let (sender, receiver) = std::sync::mpsc::sync_channel(1);
    let queued = app.run_on_main_thread(move || {
        gtk::Clipboard::get(&gtk::gdk::SELECTION_CLIPBOARD).request_uris(move |_, uris| {
            let paths = uris
                .iter()
                .filter_map(|uri| url::Url::parse(uri).ok()?.to_file_path().ok())
                .map(|path| path.to_string_lossy().into_owned())
                .collect();
            let _ = sender.send(paths);
        });
    });
    if queued.is_err() {
        return Vec::new();
    }
    receiver
        .recv_timeout(Duration::from_secs(3))
        .unwrap_or_default()
}

const MAX_CLIPBOARD_VIDEO_BYTES: usize = 512 * 1024 * 1024;
const CLIPBOARD_VIDEO_TOO_LARGE_ERROR: &str = "The pasted video exceeds the 512 MB limit.";

struct ClipboardUpload {
    id: String,
    file: tempfile::NamedTempFile,
    written: usize,
    total: usize,
}

#[derive(Default)]
pub(crate) struct StagedClipboardVideos {
    pending: Mutex<Option<ClipboardUpload>>,
    completed: Mutex<HashMap<String, tempfile::TempPath>>,
}

impl StagedClipboardVideos {
    // Raw pastes have no persistent source folder. Leave real clipboard files alone.
    fn use_clip_folder(&self, requested: Option<bool>, path: &str) -> bool {
        requested.unwrap_or(false)
            && !self
                .completed
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .contains_key(path)
    }

    pub(crate) fn clear(&self) {
        let mut pending = self.pending.lock().unwrap_or_else(|e| e.into_inner());
        *pending = None;
        self.completed
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .clear();
    }

    fn release(&self, path: &str) -> Result<(), String> {
        let mut pending = self.pending.lock().unwrap_or_else(|e| e.into_inner());
        if pending.as_ref().is_some_and(|upload| upload.id == path) {
            *pending = None;
            return Ok(());
        }
        let mut videos = self.completed.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(file) = videos.get_mut(path) {
            match std::fs::remove_file(&*file) {
                Ok(()) => {}
                Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
                Err(error) => return Err(error.to_string()),
            }
            file.disable_cleanup(true);
            videos.remove(path);
        }
        Ok(())
    }
}

fn new_clipboard_file(extension: &str) -> Result<tempfile::NamedTempFile, String> {
    // The extension comes from the frontend's MIME/name mapping; validate it
    // against the supported set so the staged file always enters the normal
    // intake pipeline with a name that pipeline accepts.
    if !VIDEO_EXTENSIONS
        .iter()
        .any(|supported| extension.eq_ignore_ascii_case(supported))
    {
        return Err("The pasted data is not a supported video.".into());
    }
    let mut builder = tempfile::Builder::new();
    let suffix = format!(".{extension}");
    builder
        .prefix("pasted-video-")
        .suffix(&suffix)
        .rand_bytes(16);
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        builder.permissions(std::fs::Permissions::from_mode(0o600));
    }
    builder
        .tempfile()
        .map_err(|error| format!("Failed to prepare the pasted video: {error}"))
}

// Keep a single private, open file across chunks. A continuation can only
// write at the expected offset of its own transfer, never to a supplied path.
fn stage_clipboard_video_blocking(
    videos: &StagedClipboardVideos,
    bytes: &[u8],
    extension: &str,
    id: &str,
    offset: usize,
    total: usize,
) -> Result<Option<String>, String> {
    use std::io::Write;

    if total > MAX_CLIPBOARD_VIDEO_BYTES {
        return Err(CLIPBOARD_VIDEO_TOO_LARGE_ERROR.into());
    }
    if bytes.is_empty() || bytes.len() > total.saturating_sub(offset) {
        return Err("Invalid pasted video size.".into());
    }
    let mut pending = videos.pending.lock().unwrap_or_else(|e| e.into_inner());
    if offset == 0 {
        *pending = Some(ClipboardUpload {
            id: id.into(),
            file: new_clipboard_file(extension)?,
            written: 0,
            total,
        });
    }
    let mut upload = pending
        .take_if(|upload| upload.id == id && upload.written == offset && upload.total == total)
        .ok_or_else(|| "The pasted video was superseded.".to_string())?;
    upload
        .file
        .write_all(bytes)
        .map_err(|error| format!("Failed to write the pasted video: {error}"))?;
    upload.written += bytes.len();
    if upload.written < total {
        *pending = Some(upload);
        return Ok(None);
    }
    let file = upload.file.into_temp_path();
    let path = file.to_string_lossy().into_owned();
    videos
        .completed
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .insert(path.clone(), file);
    Ok(Some(path))
}

#[tauri::command]
pub async fn stage_clipboard_video(
    app: AppHandle,
    request: tauri::ipc::Request<'_>,
) -> Result<Option<String>, String> {
    let tauri::ipc::InvokeBody::Raw(bytes) = request.body() else {
        return Err("The pasted video must be sent as raw bytes.".into());
    };
    if bytes.len() > 4 * 1024 * 1024 {
        return Err("The pasted video chunk exceeds 4 MB.".into());
    }
    let malformed = "The pasted video request was malformed.";
    let header = |key: &str| {
        request
            .headers()
            .get(key)
            .and_then(|value| value.to_str().ok())
            .ok_or(malformed)
    };
    let extension = header("x-vidcord-extension")?.to_owned();
    let id = header("x-vidcord-id")?.to_owned();
    let offset = header("x-vidcord-offset")?.parse().map_err(|_| malformed)?;
    let total = header("x-vidcord-total")?.parse().map_err(|_| malformed)?;
    let bytes = bytes.clone();
    tokio::task::spawn_blocking(move || {
        stage_clipboard_video_blocking(
            &app.state::<StagedClipboardVideos>(),
            &bytes,
            &extension,
            &id,
            offset,
            total,
        )
    })
    .await
    .map_err(|error| error.to_string())?
}

#[tauri::command]
pub async fn release_staged_clipboard_video(app: AppHandle, path: String) -> Result<(), String> {
    tokio::task::spawn_blocking(move || app.state::<StagedClipboardVideos>().release(&path))
        .await
        .map_err(|error| error.to_string())?
}

/// Well-known subfolders of the Videos directory where game recording tools
/// save captures: Xbox Game Bar, GeForce Experience / NVIDIA App, and
/// Radeon ReLive. OBS records straight into the Videos root by default.
const RECORDING_FOLDER_NAMES: &[&str] =
    &["Captures", "NVIDIA", "GeForce Experience", "Radeon ReLive"];

/// Hard bound on directory entries examined by one latest-recording scan,
/// so a huge Videos tree cannot turn the lookup into a disk walk.
const MAX_RECORDING_SCAN_ENTRIES: usize = 20_000;

// A scan needs only the best match. Tuple ordering breaks timestamp
// ties deterministically by path, regardless of directory iteration order.
type RecordingCandidate = (std::time::SystemTime, std::path::PathBuf);

fn is_recording_video(path: &std::path::Path) -> bool {
    path.extension()
        .and_then(|extension| extension.to_str())
        .is_some_and(|extension| {
            VIDEO_EXTENSIONS
                .iter()
                .any(|supported| extension.eq_ignore_ascii_case(supported))
        })
}

fn scan_recording_directory(
    directory: &std::path::Path,
    depth: u8,
    budget: &mut usize,
    latest: &mut Option<RecordingCandidate>,
) {
    let entries = match std::fs::read_dir(directory) {
        Ok(entries) => entries,
        Err(_) => return,
    };
    for entry in entries {
        if *budget == 0 {
            return;
        }
        let Ok(entry) = entry else { continue };
        *budget -= 1;
        let Ok(file_type) = entry.file_type() else {
            continue;
        };
        if file_type.is_file() {
            let path = entry.path();
            if is_recording_video(&path) {
                if let Ok(modified) = entry.metadata().and_then(|metadata| metadata.modified()) {
                    let candidate = (modified, path);
                    if latest.as_ref().is_none_or(|current| candidate > *current) {
                        *latest = Some(candidate);
                    }
                }
            }
        } else if file_type.is_dir() && depth > 0 {
            scan_recording_directory(&entry.path(), depth - 1, budget, latest);
        }
    }
}

fn find_latest_recording_in(
    videos_dir: &std::path::Path,
    fallback_dirs: &[std::path::PathBuf],
) -> Option<std::path::PathBuf> {
    let mut budget = MAX_RECORDING_SCAN_ENTRIES;
    let mut latest = None;
    // Prefer dedicated capture folders. Fall back to the Videos root and
    // immediate subfolders for tools that save directly there, such as OBS.
    for name in RECORDING_FOLDER_NAMES {
        scan_recording_directory(&videos_dir.join(name), 1, &mut budget, &mut latest);
    }
    if latest.is_none() {
        scan_recording_directory(videos_dir, 1, &mut budget, &mut latest);
    }
    if latest.is_none() {
        // macOS can save screen recordings directly in Pictures or Desktop.
        // Give these folders their own budget and scan only their top level.
        let mut budget = MAX_RECORDING_SCAN_ENTRIES;
        for directory in fallback_dirs {
            scan_recording_directory(directory, 0, &mut budget, &mut latest);
        }
    }
    latest.map(|(_, path)| path)
}

/// Find the latest recording in capture folders, then Videos, with Pictures
/// and Desktop as a final fallback on macOS.
#[tauri::command]
pub async fn find_latest_recording(app: AppHandle) -> Result<Option<String>, String> {
    tokio::task::spawn_blocking(move || {
        // The platform video directory comes from the XDG user-dirs file on
        // Linux, which minimal installs may not have; fall back to the
        // conventional ~/Videos so the lookup still works there.
        let videos_dir = match app.path().video_dir() {
            Ok(dir) => dir,
            Err(_) => app
                .path()
                .home_dir()
                .map(|home| home.join("Videos"))
                .map_err(|error| error.to_string())?,
        };
        #[cfg(target_os = "macos")]
        let fallback_dirs: Vec<_> = [app.path().picture_dir(), app.path().desktop_dir()]
            .into_iter()
            .filter_map(Result::ok)
            .collect();
        #[cfg(not(target_os = "macos"))]
        let fallback_dirs = [];
        Ok(find_latest_recording_in(&videos_dir, &fallback_dirs)
            .map(|path| path.to_string_lossy().into_owned()))
    })
    .await
    .map_err(|error| error.to_string())?
}

#[tauri::command]
pub fn get_os() -> &'static str {
    std::env::consts::OS
}

fn deliver_notification_if_unfocused<F>(is_focused: bool, deliver: F) -> Result<bool, String>
where
    F: FnOnce() -> Result<(), String>,
{
    if is_focused {
        return Ok(false);
    }
    deliver()?;
    Ok(true)
}

fn notification_response_requests_focus(response: &notify_rust::NotificationResponse) -> bool {
    matches!(response, notify_rust::NotificationResponse::Default)
        || matches!(
            response,
            notify_rust::NotificationResponse::Action(action) if action == "default"
        )
}

#[cfg(any(target_os = "macos", test))]
fn macos_notification_arguments(title: &str, body: &str) -> Vec<String> {
    vec![
        "-e".to_string(),
        "on run argv".to_string(),
        "-e".to_string(),
        "display notification (item 2 of argv) with title (item 1 of argv)".to_string(),
        "-e".to_string(),
        "end run".to_string(),
        "--".to_string(),
        title.to_string(),
        body.to_string(),
    ]
}

#[cfg(target_os = "macos")]
fn deliver_unbundled_macos_notification(title: &str, body: &str) -> Result<(), String> {
    let mut command = std::process::Command::new("osascript");
    command.args(macos_notification_arguments(title, body));
    match run_desktop_command(&mut command) {
        Ok(true) => Ok(()),
        Ok(false) => Err(
            "macOS rejected the development notification or notification delivery timed out."
                .to_string(),
        ),
        Err(error) => Err(format!(
            "Could not start the macOS development notification service: {error}"
        )),
    }
}

fn focus_main_window(app: &tauri::AppHandle) -> Result<(), String> {
    use tauri::Manager;

    let window = app
        .get_webview_window("main")
        .ok_or_else(|| "the main window is unavailable".to_string())?;
    window
        .show()
        .map_err(|error| format!("could not show the main window: {error}"))?;
    window
        .unminimize()
        .map_err(|error| format!("could not restore the main window: {error}"))?;
    window
        .set_focus()
        .map_err(|error| format!("could not focus the main window: {error}"))
}

/// Upper bound on notification response listeners waiting at once. Each
/// listener owns an OS thread blocked in `wait_for_response`; the platform
/// response timeout (set on the notification itself) normally retires
/// them, and this cap keeps a burst of ignored notifications from
/// accumulating threads without limit in the meantime.
const MAX_NOTIFICATION_RESPONSE_LISTENERS: usize = 8;

static ACTIVE_NOTIFICATION_RESPONSE_LISTENERS: AtomicUsize = AtomicUsize::new(0);

fn listen_for_notification_activation<F>(listener: F) -> Result<(), String>
where
    F: FnOnce() -> Result<(), String> + Send + 'static,
{
    if ACTIVE_NOTIFICATION_RESPONSE_LISTENERS.fetch_add(1, Ordering::SeqCst)
        >= MAX_NOTIFICATION_RESPONSE_LISTENERS
    {
        ACTIVE_NOTIFICATION_RESPONSE_LISTENERS.fetch_sub(1, Ordering::SeqCst);
        // The notification was already delivered; only its click listener
        // is skipped, so this is log-only rather than a delivery failure.
        vidcord_log("System notification response listener skipped: too many already pending");
        return Ok(());
    }
    let spawn_result = std::thread::Builder::new()
        .name("vidcord-notification-response".to_string())
        .spawn(move || {
            if let Err(error) = listener() {
                vidcord_log(&format!(
                    "System notification response listener failed: {error}"
                ));
            }
            ACTIVE_NOTIFICATION_RESPONSE_LISTENERS.fetch_sub(1, Ordering::SeqCst);
        });
    match spawn_result {
        Ok(_) => Ok(()),
        Err(error) => {
            ACTIVE_NOTIFICATION_RESPONSE_LISTENERS.fetch_sub(1, Ordering::SeqCst);
            Err(format!(
                "Could not start the system notification response listener: {error}"
            ))
        }
    }
}

#[cfg(target_os = "macos")]
fn authorize_macos_notifications() -> Result<(), String> {
    match notify_rust::request_auth_blocking() {
        Ok(true) => Ok(()),
        Ok(false) => Err("macOS notification permission was denied.".to_string()),
        Err(error) => Err(format!(
            "macOS notification permission is unavailable: {error}"
        )),
    }
}

#[cfg(not(target_os = "macos"))]
fn authorize_macos_notifications() -> Result<(), String> {
    Ok(())
}

#[cfg(any(target_os = "linux", test))]
fn escape_xdg_notification_markup(text: &str) -> String {
    text.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
}

#[cfg(any(target_os = "windows", test))]
fn is_cargo_target_profile_directory(directory: &std::path::Path) -> bool {
    let is_profile = directory
        .file_name()
        .and_then(|name| name.to_str())
        .is_some_and(|name| name == "debug" || name == "release");
    is_profile
        && directory
            .ancestors()
            .skip(1)
            .any(|ancestor| ancestor.file_name().is_some_and(|name| name == "target"))
}

fn deliver_platform_notification(
    app: &tauri::AppHandle,
    title: &str,
    body: &str,
) -> Result<(), String> {
    #[cfg(target_os = "macos")]
    if notify_rust::check_bundle().is_err() {
        // `tauri dev` launches the executable outside a .app bundle, which
        // UNUserNotificationCenter rejects before it can request permission.
        return deliver_unbundled_macos_notification(title, body);
    }

    authorize_macos_notifications()?;

    let mut notification = notify_rust::Notification::new();
    notification.appname("vidcord").summary(title).auto_icon();

    #[cfg(target_os = "macos")]
    notification
        .body(body)
        // macOS does not resolve "Clear All" responses, so bound the
        // activation listener rather than retaining it indefinitely.
        .timeout(std::time::Duration::from_secs(60 * 60));

    #[cfg(target_os = "linux")]
    notification
        .body(&escape_xdg_notification_markup(body))
        .action("default", "Open vidcord")
        // The XDG expire timeout makes the notification server close the
        // notification after an hour, which resolves the response
        // listener with a dismissal instead of leaving its thread
        // blocked in `wait_for_response` forever.
        .timeout(std::time::Duration::from_secs(60 * 60));

    #[cfg(target_os = "windows")]
    {
        // No response timeout is set here: the WinRT toast always reports
        // activation or dismissal (including system expiry of the toast),
        // which resolves the response listener, and the listener cap in
        // `listen_for_notification_activation` bounds how many can wait.
        notification.body(body);
        if let Ok(executable) = tauri::utils::platform::current_exe() {
            if let Some(directory) = executable.parent() {
                if !is_cargo_target_profile_directory(directory) {
                    notification.app_id(&app.config().identifier);
                }
            }
        }
    }

    let handle = notification.show().map_err(|error| {
        format!("The system notification service rejected the message: {error}")
    })?;
    let response_app = app.clone();
    listen_for_notification_activation(move || {
        handle
            .wait_for_response(|response: &notify_rust::NotificationResponse| {
                if notification_response_requests_focus(response) {
                    if let Err(error) = focus_main_window(&response_app) {
                        vidcord_log(&format!(
                            "System notification activation could not focus vidcord: {error}"
                        ));
                    }
                }
            })
            .map_err(|error| error.to_string())
    })
}

#[tauri::command]
pub async fn send_system_notification(
    app: tauri::AppHandle,
    title: String,
    body: String,
) -> Result<bool, String> {
    let result =
        tokio::task::spawn_blocking(move || send_system_notification_blocking(&app, &title, &body))
            .await
            .map_err(|error| error.to_string())?;

    if let Err(error) = &result {
        vidcord_log(&format!("System notification delivery failed: {error}"));
    }
    result
}

/// Serializes OS notification delivery in the backend itself, so banners
/// retain their in-app order even if a caller invokes the command directly
/// or concurrently instead of going through the frontend toast queue.
static NOTIFICATION_DELIVERY_LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());

fn send_system_notification_blocking(
    app: &tauri::AppHandle,
    title: &str,
    body: &str,
) -> Result<bool, String> {
    use tauri::Manager;
    let _delivery_guard = NOTIFICATION_DELIVERY_LOCK
        .lock()
        .unwrap_or_else(|error| error.into_inner());
    let is_focused = app
        .get_webview_window("main")
        .and_then(|window| window.is_focused().ok())
        .unwrap_or(false);
    deliver_notification_if_unfocused(is_focused, || {
        deliver_platform_notification(app, title, body)
    })
}

const MAX_SNAPSHOT_PNG_BYTES: usize = 128 * 1024 * 1024;
const SNAPSHOT_PNG_TOO_LARGE_ERROR: &str =
    "The snapshot PNG exceeds the 128 MiB limit. Choose a smaller crop or a lower-resolution source.";
const PNG_SIGNATURE: &[u8; 8] = b"\x89PNG\r\n\x1a\n";

fn save_snapshot_image_blocking(
    output_path: String,
    png_bytes: Vec<u8>,
    overwrite: bool,
) -> Result<String, String> {
    use std::io::Write;

    if png_bytes.len() > MAX_SNAPSHOT_PNG_BYTES {
        return Err(SNAPSHOT_PNG_TOO_LARGE_ERROR.into());
    }
    if png_bytes.len() < PNG_SIGNATURE.len() {
        return Err("The snapshot image has an invalid size.".into());
    }
    if !png_bytes.starts_with(PNG_SIGNATURE) {
        return Err("The snapshot image is not a PNG file.".into());
    }

    let destination = std::path::PathBuf::from(&output_path);
    if !destination
        .extension()
        .is_some_and(|extension| extension.to_string_lossy().eq_ignore_ascii_case("png"))
    {
        return Err("Snapshot output must use the .png extension.".into());
    }

    let parent = destination
        .parent()
        .filter(|parent| !parent.as_os_str().is_empty())
        .unwrap_or_else(|| std::path::Path::new("."));
    std::fs::create_dir_all(parent)
        .map_err(|error| format!("Failed to create snapshot directory: {error}"))?;

    if overwrite {
        let file_name = destination
            .file_name()
            .ok_or_else(|| "Snapshot output path has no filename.".to_string())?
            .to_string_lossy();
        let mut temporary = None;
        let embedded_name = temp_embedded_name(&file_name);
        for attempt in 0..100u32 {
            let stamp = std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap_or_default()
                .as_nanos();
            let candidate = parent.join(format!(
                ".{embedded_name}.vidcord-snapshot-{}-{stamp}-{attempt}.tmp",
                std::process::id()
            ));
            match std::fs::OpenOptions::new()
                .write(true)
                .create_new(true)
                .open(&candidate)
            {
                Ok(file) => {
                    temporary = Some((candidate, file));
                    break;
                }
                Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => continue,
                Err(error) => {
                    return Err(format!("Failed to prepare snapshot image: {error}"));
                }
            }
        }
        let (temporary_path, mut file) = temporary
            .ok_or_else(|| "Could not reserve a temporary snapshot filename.".to_string())?;
        let write_result = (|| {
            file.write_all(&png_bytes)
                .map_err(|error| format!("Failed to write snapshot image: {error}"))?;
            file.sync_all()
                .map_err(|error| format!("Failed to flush snapshot image: {error}"))?;
            Ok(())
        })();
        drop(file);
        let result = write_result.and_then(|()| {
            crate::settings::replace_file(&temporary_path, &destination)
                .map_err(|error| format!("Failed to save snapshot image: {error}"))?;
            Ok(output_path.clone())
        });
        if result.is_err() {
            let _ = std::fs::remove_file(&temporary_path);
        }
        return result;
    }

    let mut file = std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(&destination)
        .map_err(|error| {
            if error.kind() == std::io::ErrorKind::AlreadyExists {
                "The selected output filename is already in use.".to_string()
            } else {
                format!("Failed to create snapshot image: {error}")
            }
        })?;
    let result = (|| {
        file.write_all(&png_bytes)
            .map_err(|error| format!("Failed to write snapshot image: {error}"))?;
        file.sync_all()
            .map_err(|error| format!("Failed to flush snapshot image: {error}"))?;
        Ok(output_path.clone())
    })();
    if result.is_err() {
        drop(file);
        let _ = std::fs::remove_file(&destination);
    }
    result
}

/// Percent-decodes a header value produced by `encodeURIComponent` on the
/// frontend, so an arbitrary output path (including non-ASCII characters,
/// which are not legal in raw header values) survives the raw-body request.
fn percent_decode_header_value(value: &str) -> Result<String, String> {
    fn hex_value(byte: u8) -> Option<u8> {
        match byte {
            b'0'..=b'9' => Some(byte - b'0'),
            b'a'..=b'f' => Some(byte - b'a' + 10),
            b'A'..=b'F' => Some(byte - b'A' + 10),
            _ => None,
        }
    }

    let bytes = value.as_bytes();
    let mut decoded = Vec::with_capacity(bytes.len());
    let mut index = 0;
    while index < bytes.len() {
        if bytes[index] == b'%' {
            let high = bytes
                .get(index + 1)
                .and_then(|byte| hex_value(*byte))
                .ok_or_else(|| "The snapshot request was malformed.".to_string())?;
            let low = bytes
                .get(index + 2)
                .and_then(|byte| hex_value(*byte))
                .ok_or_else(|| "The snapshot request was malformed.".to_string())?;
            decoded.push((high << 4) | low);
            index += 3;
        } else {
            decoded.push(bytes[index]);
            index += 1;
        }
    }
    String::from_utf8(decoded).map_err(|_| "The snapshot request was malformed.".to_string())
}

fn snapshot_request_header(
    request: &tauri::ipc::Request<'_>,
    name: &str,
) -> Result<String, String> {
    request
        .headers()
        .get(name)
        .and_then(|value| value.to_str().ok())
        .map(str::to_owned)
        .ok_or_else(|| "The snapshot request was malformed.".to_string())
}

/// The PNG crosses IPC as a raw binary body (`InvokeBody::Raw`), not as a
/// JSON number array: the frontend sends the `Uint8Array` directly and the
/// destination path / overwrite flag travel in request headers.
#[tauri::command]
pub async fn save_snapshot_image(request: tauri::ipc::Request<'_>) -> Result<String, String> {
    let png_bytes = match request.body() {
        tauri::ipc::InvokeBody::Raw(bytes) => {
            // Reject oversized bodies before cloning them and paying a
            // spawn_blocking hop; the blocking save re-checks the size.
            if bytes.len() > MAX_SNAPSHOT_PNG_BYTES {
                return Err(SNAPSHOT_PNG_TOO_LARGE_ERROR.to_string());
            }
            bytes.clone()
        }
        tauri::ipc::InvokeBody::Json(_) => {
            return Err("The snapshot image must be sent as raw bytes.".to_string());
        }
    };
    let output_path =
        percent_decode_header_value(&snapshot_request_header(&request, "x-vidcord-output-path")?)?;
    let overwrite = snapshot_request_header(&request, "x-vidcord-overwrite")? == "true";
    tokio::task::spawn_blocking(move || {
        save_snapshot_image_blocking(output_path, png_bytes, overwrite)
    })
    .await
    .map_err(|error| error.to_string())?
}

#[tauri::command]
pub async fn resolve_output_path(
    app: AppHandle,
    input_path: String,
    output_directory: Option<String>,
    use_input_directory: Option<bool>,
    output_extension: Option<String>,
) -> Result<String, String> {
    tokio::task::spawn_blocking(move || {
        resolve_output_path_blocking(
            &app.state::<StagedClipboardVideos>(),
            input_path,
            output_directory,
            use_input_directory,
            output_extension,
        )
    })
    .await
    .map_err(|e| e.to_string())?
}

#[tauri::command]
pub async fn resolve_batch_output_paths(
    app: AppHandle,
    input_paths: Vec<String>,
    output_directory: Option<String>,
    use_input_directory: Option<bool>,
    staging: Option<bool>,
    output_extension: Option<String>,
) -> Result<Vec<String>, String> {
    tokio::task::spawn_blocking(move || {
        resolve_batch_output_paths_blocking(
            &app.state::<StagedClipboardVideos>(),
            input_paths,
            output_directory,
            use_input_directory,
            staging,
            output_extension,
            ensure_staging_directory,
        )
    })
    .await
    .map_err(|e| e.to_string())?
}

fn resolve_batch_output_paths_blocking(
    clipboard: &StagedClipboardVideos,
    input_paths: Vec<String>,
    output_directory: Option<String>,
    use_input_directory: Option<bool>,
    staging: Option<bool>,
    output_extension: Option<String>,
    prepare_staging: impl FnOnce() -> Result<std::path::PathBuf, String>,
) -> Result<Vec<String>, String> {
    let output_extension = output_extension.unwrap_or_else(|| "mp4".into());
    if output_extension != "mp4" {
        return Err("Invalid output format".into());
    }

    let staging = staging.unwrap_or(false);
    // Batch staging gets the same privacy proof as single-file staging:
    // prepare_staging (ensure_staging_directory) creates the directory
    // with private permissions instead of a bare create_dir_all at default
    // permissions in the shared temp root, where another local user could
    // watch or pre-create it and read or swap staged outputs.
    let staging_path = if staging {
        Some(prepare_staging()?)
    } else {
        None
    };
    let mut reserved = HashSet::new();
    let mut outputs = Vec::with_capacity(input_paths.len());
    for input_path in input_paths {
        let input = std::path::PathBuf::from(&input_path);
        let directory = if let Some(staging_path) = staging_path.as_ref() {
            staging_path.clone()
        } else if clipboard.use_clip_folder(use_input_directory, &input_path) {
            input
                .parent()
                .filter(|directory| directory.is_dir())
                .ok_or_else(|| "The imported clip's folder is no longer available.".to_string())?
                .to_path_buf()
        } else if let Some(directory) = output_directory
            .as_deref()
            .filter(|path| !path.trim().is_empty())
        {
            let directory = std::path::PathBuf::from(directory);
            if !directory.is_dir() {
                return Err(
                    "The custom output folder is no longer available. Choose it again.".into(),
                );
            }
            directory
        } else {
            let downloads = dirs::download_dir()
                .or_else(|| dirs::home_dir().map(|h| h.join("Downloads")))
                .ok_or("Cannot find Downloads folder")?;
            std::fs::create_dir_all(&downloads).map_err(|e| e.to_string())?;
            downloads
        };

        let output =
            unique_output_path_with_reserved(&input, &directory, &output_extension, &reserved);
        reserved.insert(output_path_key(&output));
        outputs.push(output.to_string_lossy().into_owned());
    }
    Ok(outputs)
}

fn unique_output_path(
    input_path: &std::path::Path,
    directory: &std::path::Path,
    output_extension: &str,
) -> std::path::PathBuf {
    let stem = input_path
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or("video");

    let suffix = if output_extension == "png" {
        "snapshot"
    } else {
        "vidcord"
    };

    let mut candidate = directory.join(format!("{stem}-{suffix}.{output_extension}"));
    let mut counter = 1u32;
    while candidate.exists() {
        candidate = directory.join(format!("{stem}-{suffix}-{counter}.{output_extension}"));
        counter += 1;
    }
    candidate
}

fn unique_output_path_with_reserved(
    input_path: &std::path::Path,
    directory: &std::path::Path,
    output_extension: &str,
    reserved_keys: &HashSet<String>,
) -> std::path::PathBuf {
    let stem = input_path
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or("video");
    let suffix = if output_extension == "png" {
        "snapshot"
    } else {
        "vidcord"
    };

    let mut candidate = directory.join(format!("{stem}-{suffix}.{output_extension}"));
    let mut counter = 1u32;
    while candidate.exists() || reserved_keys.contains(&output_path_key(&candidate)) {
        candidate = directory.join(format!("{stem}-{suffix}-{counter}.{output_extension}"));
        counter += 1;
    }
    candidate
}

fn output_path_key(path: &std::path::Path) -> String {
    #[cfg(target_os = "windows")]
    {
        path.to_string_lossy()
            .replace('\\', "/")
            .to_ascii_lowercase()
    }
    #[cfg(target_os = "macos")]
    {
        path.to_string_lossy().to_ascii_lowercase()
    }
    #[cfg(not(any(target_os = "windows", target_os = "macos")))]
    {
        path.to_string_lossy().into_owned()
    }
}

fn valid_output_extension(extension: &str) -> bool {
    matches!(
        extension,
        "mp4" | "mov" | "mkv" | "webm" | "avi" | "flv" | "wmv" | "gif" | "webp" | "png"
    )
}

fn resolve_output_path_blocking(
    clipboard: &StagedClipboardVideos,
    input_path: String,
    output_directory: Option<String>,
    use_input_directory: Option<bool>,
    output_extension: Option<String>,
) -> Result<String, String> {
    let output_extension = output_extension.unwrap_or_else(|| "mp4".into());
    if !valid_output_extension(&output_extension) {
        return Err("Invalid output format".into());
    }
    let p = std::path::Path::new(&input_path);
    let directory = if clipboard.use_clip_folder(use_input_directory, &input_path) {
        p.parent()
            .filter(|directory| directory.is_dir())
            .ok_or_else(|| "The imported clip's folder is no longer available.".to_string())?
            .to_path_buf()
    } else if let Some(directory) = output_directory.filter(|path| !path.trim().is_empty()) {
        let directory = std::path::PathBuf::from(directory);
        if !directory.is_dir() {
            return Err("The custom output folder is no longer available. Choose it again.".into());
        }
        directory
    } else {
        let downloads = dirs::download_dir()
            .or_else(|| dirs::home_dir().map(|h| h.join("Downloads")))
            .ok_or("Cannot find Downloads folder")?;
        std::fs::create_dir_all(&downloads).map_err(|e| e.to_string())?;
        downloads
    };

    Ok(unique_output_path(p, &directory, &output_extension)
        .to_string_lossy()
        .into_owned())
}

fn staging_directory() -> std::path::PathBuf {
    #[cfg(unix)]
    let directory = format!("vidcord-{}", unsafe { libc::geteuid() });
    #[cfg(not(unix))]
    let directory = "vidcord";
    std::env::temp_dir().join(directory).join("staged-output")
}

/// Create the staging directory and prove it is private before any
/// finished encode is written there. Without this, the directory sits in
/// the shared temp root with default permissions: another local user
/// could pre-create or watch the path and read or swap a staged file
/// before it is published. Mirrors the compression candidates' bar: the
/// directory itself is 0700, and every ancestor must be owned by the
/// user or root and not group/world-writable unless sticky (like /tmp).
#[cfg(unix)]
fn ensure_staging_directory() -> Result<std::path::PathBuf, String> {
    let staging = staging_directory();
    let root = staging
        .parent()
        .and_then(std::path::Path::parent)
        .ok_or_else(|| "The temporary output folder is unavailable.".to_string())?;
    ensure_staging_directory_in(root, staging.parent().unwrap().file_name().unwrap())
}

#[cfg(unix)]
fn ensure_staging_directory_in(
    root: &std::path::Path,
    directory_name: &std::ffi::OsStr,
) -> Result<std::path::PathBuf, String> {
    use std::os::fd::{AsRawFd, FromRawFd};
    use std::os::unix::ffi::OsStrExt;
    use std::os::unix::fs::{MetadataExt, OpenOptionsExt, PermissionsExt};

    let resolved = std::fs::canonicalize(root).map_err(|e| e.to_string())?;
    if !super::compression::parent_protects_entries(&resolved) {
        return Err("The temporary output folder is not private.".to_string());
    }
    // Open each new component relative to a held directory descriptor.
    // Never follow a pre-existing symlink or change permissions before
    // confirming the directory belongs to this user.
    fn private_child(
        parent: &std::fs::File,
        name: &std::ffi::OsStr,
    ) -> Result<std::fs::File, String> {
        let name = std::ffi::CString::new(name.as_bytes()).map_err(|e| e.to_string())?;
        let result = unsafe { libc::mkdirat(parent.as_raw_fd(), name.as_ptr(), 0o700) };
        if result != 0 {
            let error = std::io::Error::last_os_error();
            if error.kind() != std::io::ErrorKind::AlreadyExists {
                return Err(error.to_string());
            }
        }
        let fd = unsafe {
            libc::openat(
                parent.as_raw_fd(),
                name.as_ptr(),
                libc::O_RDONLY | libc::O_DIRECTORY | libc::O_NOFOLLOW | libc::O_CLOEXEC,
            )
        };
        if fd < 0 {
            return Err("The temporary output folder is not private.".to_string());
        }
        let file = unsafe { std::fs::File::from_raw_fd(fd) };
        let metadata = file.metadata().map_err(|e| e.to_string())?;
        if metadata.uid() != unsafe { libc::geteuid() } {
            return Err("The temporary output folder is not private.".to_string());
        }
        file.set_permissions(std::fs::Permissions::from_mode(0o700))
            .map_err(|e| e.to_string())?;
        Ok(file)
    }

    let root_file = std::fs::OpenOptions::new()
        .read(true)
        .custom_flags(libc::O_DIRECTORY | libc::O_NOFOLLOW | libc::O_CLOEXEC)
        .open(&resolved)
        .map_err(|e| e.to_string())?;
    let parent = private_child(&root_file, directory_name)?;
    let _staging = private_child(&parent, std::ffi::OsStr::new("staged-output"))?;
    Ok(resolved.join(directory_name).join("staged-output"))
}

#[cfg(not(unix))]
fn ensure_staging_directory() -> Result<std::path::PathBuf, String> {
    // %TEMP% is per-user ACL'd on Windows; nothing extra to prove.
    let staging = staging_directory();
    std::fs::create_dir_all(&staging).map_err(|e| e.to_string())?;
    Ok(staging)
}

fn validated_staged_output(path: &str) -> Result<std::path::PathBuf, String> {
    // Re-run the full staging proof at the publish/discard sink instead of
    // trusting that the directory still has the permissions and ownership
    // it had when the output was staged: ensure_staging_directory
    // re-tightens the directory to 0700 and revalidates every ancestor.
    // Canonicalize so the comparison against the canonicalized staged
    // path below is exact even when the temp root contains symlinks.
    let staging = std::fs::canonicalize(ensure_staging_directory()?)
        .map_err(|_| "The temporary output folder is unavailable.".to_string())?;
    let staged = std::fs::canonicalize(path)
        .map_err(|_| "The temporary output file is unavailable.".to_string())?;
    if staged.parent() != Some(staging.as_path()) || !staged.is_file() {
        return Err("Invalid temporary output file.".to_string());
    }
    Ok(staged)
}

#[tauri::command]
pub async fn resolve_staging_output_path(
    input_path: String,
    output_extension: Option<String>,
) -> Result<String, String> {
    tokio::task::spawn_blocking(move || {
        let output_extension = output_extension.unwrap_or_else(|| "mp4".into());
        if !valid_output_extension(&output_extension) || output_extension == "png" {
            return Err("Invalid output format".into());
        }
        let staging = ensure_staging_directory()?;
        Ok(unique_output_path(
            std::path::Path::new(&input_path),
            &staging,
            &output_extension,
        )
        .to_string_lossy()
        .into_owned())
    })
    .await
    .map_err(|e| e.to_string())?
}

/// Reject a publish destination inside the staging directory.
/// Publishing onto the staged file itself would replace it and then
/// delete it as cleanup, destroying the only copy; publishing beside it
/// leaves a file in staging that its lifecycle does not own.
fn reject_staging_destination(
    staged: &std::path::Path,
    parent: &std::path::Path,
    file_name: &str,
) -> Result<(), String> {
    let staging = std::fs::canonicalize(ensure_staging_directory()?)
        .map_err(|_| "The temporary output folder is unavailable.".to_string())?;
    let canonical_parent = std::fs::canonicalize(parent)
        .map_err(|_| "The selected output folder is unavailable.".to_string())?;
    if canonical_parent == staging || canonical_parent.join(file_name) == staged {
        return Err("Choose a destination outside the temporary staging folder.".to_string());
    }
    Ok(())
}

/// Best-effort sync of the directory containing a freshly published
/// file, so the new directory entry is durable, not just the file's
/// bytes (which the publish flow already syncs).
#[cfg(unix)]
fn sync_parent_directory(path: &std::path::Path) {
    if let Some(parent) = path.parent() {
        if let Ok(directory) = std::fs::File::open(parent) {
            let _ = directory.sync_all();
        }
    }
}

fn publish_staged_output_blocking(
    staged_path: String,
    destination_path: String,
) -> Result<String, String> {
    let staged = validated_staged_output(&staged_path)?;
    let destination = std::path::PathBuf::from(destination_path);
    let parent = destination
        .parent()
        .filter(|path| path.is_dir())
        .ok_or_else(|| "The selected output folder is unavailable.".to_string())?;
    let file_name = destination
        .file_name()
        .and_then(|name| name.to_str())
        .filter(|name| !name.is_empty())
        .ok_or_else(|| "Choose a valid output filename.".to_string())?;
    reject_staging_destination(&staged, parent, file_name)?;

    let temp_path = publish_to_temporary(&staged, parent, file_name, false)?;

    let publish_result = (|| -> Result<(), String> {
        crate::settings::replace_file(&temp_path, &destination).map_err(|e| e.to_string())?;
        #[cfg(unix)]
        sync_parent_directory(&destination);
        // The destination is now published. A staged copy that cannot be
        // removed (e.g. a transient Windows lock) must not turn that success
        // into a reported failure, so cleanup is log-only from here.
        if let Err(error) = std::fs::remove_file(&staged) {
            vidcord_log(&format!(
                "publish: could not remove staged output after publishing: {error}"
            ));
        }
        Ok(())
    })();

    if publish_result.is_err() {
        // Only reached when publication itself failed, and the temp path is
        // one this call reserved, so removing it cannot delete another
        // publish's temporary file.
        let _ = std::fs::remove_file(&temp_path);
    }
    publish_result?;
    Ok(destination.to_string_lossy().into_owned())
}

fn copy_file_to_new_destination(
    source: &std::path::Path,
    destination: &std::path::Path,
) -> Result<(), String> {
    let mut destination_file = std::fs::OpenOptions::new()
        .create_new(true)
        .write(true)
        .open(destination)
        .map_err(|error| {
            if error.kind() == std::io::ErrorKind::AlreadyExists {
                "The selected output filename is already in use.".to_string()
            } else {
                error.to_string()
            }
        })?;

    let result = (|| -> Result<(), String> {
        let mut source_file = std::fs::File::open(source).map_err(|error| error.to_string())?;
        std::io::copy(&mut source_file, &mut destination_file)
            .map_err(|error| error.to_string())?;
        use std::io::Write;
        destination_file
            .flush()
            .and_then(|_| destination_file.sync_all())
            .map_err(|error| error.to_string())?;
        Ok(())
    })();
    drop(destination_file);
    if result.is_err() {
        let _ = std::fs::remove_file(destination);
    }
    result
}

fn publish_staged_output_without_replacing_blocking(
    staged_path: String,
    destination_path: String,
) -> Result<String, String> {
    let staged = validated_staged_output(&staged_path)?;
    let destination = std::path::PathBuf::from(destination_path);
    let parent = destination
        .parent()
        .filter(|path| path.is_dir())
        .ok_or_else(|| "The selected output folder is unavailable.".to_string())?;
    let file_name = destination
        .file_name()
        .and_then(|name| name.to_str())
        .filter(|name| !name.is_empty())
        .ok_or_else(|| "Choose a valid output filename.".to_string())?;
    reject_staging_destination(&staged, parent, file_name)?;

    let temp_path = publish_to_temporary(&staged, parent, file_name, true)?;

    let publish_result = (|| -> Result<(), String> {
        match std::fs::hard_link(&temp_path, &destination) {
            Ok(()) => {}
            Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => {
                return Err("The selected output filename is already in use.".to_string());
            }
            Err(_) => copy_file_to_new_destination(&temp_path, &destination)?,
        }
        #[cfg(unix)]
        sync_parent_directory(&destination);
        // The destination is now published; temp/staged cleanup failures are
        // log-only so a successful publish is never reported as a failure.
        if let Err(error) = std::fs::remove_file(&temp_path) {
            vidcord_log(&format!(
                "publish: could not remove publish temporary after publishing: {error}"
            ));
        }
        if let Err(error) = std::fs::remove_file(&staged) {
            vidcord_log(&format!(
                "publish: could not remove staged output after publishing: {error}"
            ));
        }
        Ok(())
    })();

    if publish_result.is_err() {
        let _ = std::fs::remove_file(&temp_path);
    }
    publish_result?;
    Ok(destination.to_string_lossy().into_owned())
}

#[derive(serde::Serialize)]
pub struct BatchPublicationPayload {
    pub published_paths: Vec<String>,
    pub error: Option<String>,
}

#[tauri::command]
pub async fn publish_batch_staged_outputs(
    staged_paths: Vec<String>,
    destination_paths: Vec<String>,
) -> Result<BatchPublicationPayload, String> {
    if staged_paths.len() != destination_paths.len() {
        return Err("Batch staged outputs and destinations must have the same length.".to_string());
    }
    tokio::task::spawn_blocking(move || {
        let mut published_paths = Vec::with_capacity(staged_paths.len());
        for (index, (staged_path, destination_path)) in
            staged_paths.into_iter().zip(destination_paths).enumerate()
        {
            match publish_staged_output_without_replacing_blocking(staged_path, destination_path) {
                Ok(path) => published_paths.push(path),
                Err(error) => {
                    return Ok(BatchPublicationPayload {
                        published_paths,
                        error: Some(format!("Output {} could not be saved: {error}", index + 1)),
                    });
                }
            }
        }
        Ok(BatchPublicationPayload {
            published_paths,
            error: None,
        })
    })
    .await
    .map_err(|e| e.to_string())?
}

/// Temporary publish names embed the destination file name plus a tag,
/// ids, and a timestamp. Truncate the embedded part to a byte budget so
/// the whole temporary name stays within common filesystem limits (255
/// bytes) even when the destination name is near the limit itself.
fn temp_embedded_name(file_name: &str) -> &str {
    const MAX_EMBEDDED_NAME_BYTES: usize = 120;
    if file_name.len() <= MAX_EMBEDDED_NAME_BYTES {
        return file_name;
    }
    let mut end = MAX_EMBEDDED_NAME_BYTES;
    while !file_name.is_char_boundary(end) {
        end -= 1;
    }
    &file_name[..end]
}

fn publish_to_temporary(
    staged: &std::path::Path,
    parent: &std::path::Path,
    file_name: &str,
    batch: bool,
) -> Result<std::path::PathBuf, String> {
    use std::io::Write;

    static PUBLISH_TEMP_COUNTER: AtomicU64 = AtomicU64::new(0);
    let tag = if batch { "vidcord-batch" } else { "vidcord" };

    // Reserve the temporary name atomically instead of check-then-create:
    // both the hard link and the create-new copy fail with AlreadyExists
    // when the name is taken, so a concurrent publish of the same
    // destination retries with a fresh name instead of falling through to
    // a copy that clashes, and error cleanup only ever removes a temp file
    // this call actually created.
    let embedded_name = temp_embedded_name(file_name);
    for _ in 0..100 {
        let nanos = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap_or_default()
            .as_nanos();
        let counter = PUBLISH_TEMP_COUNTER.fetch_add(1, Ordering::Relaxed);
        let candidate = parent.join(format!(
            ".{embedded_name}.{tag}-{}-{counter}-{nanos}.tmp",
            std::process::id()
        ));

        match std::fs::hard_link(staged, &candidate) {
            Ok(()) => {
                let sync_result = std::fs::OpenOptions::new()
                    .write(true)
                    .open(&candidate)
                    .and_then(|file| file.sync_all());
                if let Err(error) = sync_result {
                    let _ = std::fs::remove_file(&candidate);
                    return Err(error.to_string());
                }
                return Ok(candidate);
            }
            Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => continue,
            Err(_) => {
                // Hard links are unavailable on this filesystem; a
                // create-new copy reserves the name the same way.
                let mut temporary = match std::fs::OpenOptions::new()
                    .create_new(true)
                    .write(true)
                    .open(&candidate)
                {
                    Ok(file) => file,
                    Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => continue,
                    Err(error) => return Err(error.to_string()),
                };
                let copy_result = (|| -> Result<(), String> {
                    let mut source =
                        std::fs::File::open(staged).map_err(|error| error.to_string())?;
                    std::io::copy(&mut source, &mut temporary)
                        .map_err(|error| error.to_string())?;
                    temporary.flush().map_err(|error| error.to_string())?;
                    temporary.sync_all().map_err(|error| error.to_string())?;
                    Ok(())
                })();
                drop(temporary);
                if let Err(error) = copy_result {
                    let _ = std::fs::remove_file(&candidate);
                    return Err(error);
                }
                return Ok(candidate);
            }
        }
    }
    Err("Could not reserve a temporary output filename.".to_string())
}

#[tauri::command]
pub async fn publish_staged_output(
    staged_path: String,
    destination_path: String,
) -> Result<String, String> {
    tokio::task::spawn_blocking(move || {
        publish_staged_output_blocking(staged_path, destination_path)
    })
    .await
    .map_err(|e| e.to_string())?
}

#[tauri::command]
pub async fn discard_staged_output(staged_path: String) -> Result<(), String> {
    tokio::task::spawn_blocking(move || {
        let staged = validated_staged_output(&staged_path)?;
        std::fs::remove_file(staged).map_err(|e| e.to_string())
    })
    .await
    .map_err(|e| e.to_string())?
}

#[cfg(test)]
mod tests {
    #[test]
    fn snapshot_write_preserves_existing_images_unless_replacement_is_requested() {
        let directory =
            std::env::temp_dir().join(format!("vidcord_snapshot_safety_{}", std::process::id()));
        std::fs::create_dir_all(&directory).unwrap();
        let destination = directory.join("frame.png");
        let output = destination.to_string_lossy().into_owned();
        let original = b"existing image";
        std::fs::write(&destination, original).unwrap();
        assert!(super::save_snapshot_image_blocking(output.clone(), Vec::new(), true).is_err());
        assert_eq!(std::fs::read(&destination).unwrap(), original);
        let png = include_bytes!("../../icons/32x32.png").to_vec();
        assert!(super::save_snapshot_image_blocking(output.clone(), png.clone(), false).is_err());
        assert_eq!(std::fs::read(&destination).unwrap(), original);
        super::save_snapshot_image_blocking(output, png.clone(), true).unwrap();
        assert_eq!(std::fs::read(&destination).unwrap(), png);
        assert_eq!(std::fs::read_dir(&directory).unwrap().count(), 1);
        std::fs::remove_dir_all(directory).unwrap();
    }

    use super::{
        deliver_notification_if_unfocused, escape_xdg_notification_markup,
        is_cargo_target_profile_directory, macos_clipboard_filename, macos_notification_arguments,
        normalize_lexical_path, normalize_windows_shell_path, notification_response_requests_focus,
        output_path_key, percent_decode_header_value, publish_staged_output_blocking,
        publish_staged_output_without_replacing_blocking, publish_to_temporary,
        resolve_output_path_blocking, staging_directory, unique_output_path,
        unique_output_path_with_reserved, validated_clipboard_file, without_appimage_library_paths,
        ImportScanState,
    };

    #[test]
    fn lexical_normalization_reconciles_path_spellings() {
        assert_eq!(
            normalize_lexical_path(std::path::Path::new("/videos/./clip.mp4")),
            std::path::PathBuf::from("/videos/clip.mp4")
        );
        assert_eq!(
            normalize_lexical_path(std::path::Path::new("/videos/sub/../clip.mp4")),
            std::path::PathBuf::from("/videos/clip.mp4")
        );
        assert_eq!(
            normalize_lexical_path(std::path::Path::new("videos//clip.mp4")),
            std::path::PathBuf::from("videos/clip.mp4")
        );
        // `..` cannot climb above the root.
        assert_eq!(
            normalize_lexical_path(std::path::Path::new("/../clip.mp4")),
            std::path::PathBuf::from("/clip.mp4")
        );
        // A leading `..` on a relative path climbs above the base and is
        // preserved: dropping it would merge different files into one key.
        assert_eq!(
            normalize_lexical_path(std::path::Path::new("a/../../clip.mp4")),
            std::path::PathBuf::from("../clip.mp4")
        );
        assert_eq!(
            normalize_lexical_path(std::path::Path::new("../../clip.mp4")),
            std::path::PathBuf::from("../../clip.mp4")
        );
        assert_ne!(
            normalize_lexical_path(std::path::Path::new("a/../clip.mp4")),
            normalize_lexical_path(std::path::Path::new("../clip.mp4"))
        );
    }

    #[test]
    fn import_scan_generations_remain_monotonic_across_reloads_and_late_workers() {
        let mut state = ImportScanState {
            latest_generation: 0,
        };
        let older_worker = state.claim_next();
        let newer_scan = state.claim_next();

        assert!(newer_scan > older_worker);
        assert!(state.is_superseded(older_worker));
        assert!(!state.is_superseded(newer_scan));

        // A WebView reload can reuse its caller ID, but the backend generation
        // continues forward and never makes an older worker current again.
        let after_reload = state.claim_next();
        assert!(after_reload > newer_scan);
        assert!(state.is_superseded(older_worker));
        assert!(state.is_superseded(newer_scan));
        assert!(!state.is_superseded(after_reload));
    }

    #[test]
    fn percent_decoded_snapshot_paths_round_trip_special_characters() {
        assert_eq!(
            percent_decode_header_value("C%3A%5CUsers%5Cvid%C3%A9o%20frame.png").unwrap(),
            "C:\\Users\\vidéo frame.png"
        );
        assert_eq!(
            percent_decode_header_value("/tmp/plain.png").unwrap(),
            "/tmp/plain.png"
        );
        assert!(percent_decode_header_value("/tmp/bad%2.png").is_err());
        assert!(percent_decode_header_value("/tmp/bad%zz.png").is_err());
    }

    #[test]
    fn removes_only_appimage_library_paths() {
        assert_eq!(
            without_appimage_library_paths(
                "/tmp/.mount_vidcord",
                "/tmp/.mount_vidcord/usr/lib:/usr/local/lib:/tmp/.mount_vidcord/lib:/usr/lib",
            ),
            "/usr/local/lib:/usr/lib"
        );
    }

    #[test]
    fn does_not_remove_similarly_prefixed_host_paths() {
        assert_eq!(
            without_appimage_library_paths(
                "/tmp/.mount_vidcord",
                "/tmp/.mount_vidcord-other/lib:/usr/lib",
            ),
            "/tmp/.mount_vidcord-other/lib:/usr/lib"
        );
    }

    #[test]
    fn output_path_increments_without_replacing_an_existing_file() {
        let directory =
            std::env::temp_dir().join(format!("vidcord_output_path_test_{}", std::process::id()));
        std::fs::create_dir_all(&directory).unwrap();
        let input = std::path::Path::new("holiday.mov");
        let first = directory.join("holiday-vidcord.mp4");
        std::fs::write(&first, b"existing").unwrap();

        assert_eq!(
            unique_output_path(input, &directory, "mp4"),
            directory.join("holiday-vidcord-1.mp4")
        );
        assert_eq!(std::fs::read(&first).unwrap(), b"existing");
        std::fs::remove_dir_all(directory).ok();
    }

    #[test]
    fn batch_output_paths_reserve_duplicate_stems_in_memory() {
        let directory = std::env::temp_dir().join(format!(
            "vidcord_batch_output_path_test_{}",
            std::process::id()
        ));
        std::fs::create_dir_all(&directory).unwrap();
        let mut reserved = std::collections::HashSet::new();
        let input = std::path::Path::new("holiday.mov");

        let first = unique_output_path_with_reserved(input, &directory, "mp4", &reserved);
        reserved.insert(output_path_key(&first));
        let second = unique_output_path_with_reserved(input, &directory, "mp4", &reserved);

        assert_eq!(first, directory.join("holiday-vidcord.mp4"));
        assert_eq!(second, directory.join("holiday-vidcord-1.mp4"));
        std::fs::remove_dir_all(directory).ok();
    }

    #[test]
    fn batch_output_path_case_collision_matches_filesystem_conventions() {
        let directory = std::env::temp_dir().join(format!(
            "vidcord_batch_case_output_path_test_{}",
            std::process::id()
        ));
        std::fs::create_dir_all(&directory).unwrap();
        let mut reserved = std::collections::HashSet::new();
        let first = directory.join("Holiday-vidcord.mp4");
        reserved.insert(output_path_key(&first));

        let second = unique_output_path_with_reserved(
            std::path::Path::new("holiday.mov"),
            &directory,
            "mp4",
            &reserved,
        );

        if cfg!(any(target_os = "windows", target_os = "macos")) {
            assert_eq!(second, directory.join("holiday-vidcord-1.mp4"));
        } else {
            assert_eq!(second, directory.join("holiday-vidcord.mp4"));
        }
        let case_variant = directory.join("holiday-vidcord.mp4");
        if cfg!(any(target_os = "windows", target_os = "macos")) {
            assert_eq!(output_path_key(&first), output_path_key(&case_variant));
        } else {
            assert_ne!(output_path_key(&first), output_path_key(&case_variant));
        }
        std::fs::remove_dir_all(directory).ok();
    }

    #[test]
    fn source_destination_uses_the_imported_clips_directory() {
        let directory =
            std::env::temp_dir().join(format!("vidcord_source_output_test_{}", std::process::id()));
        std::fs::create_dir_all(&directory).unwrap();
        let input = directory.join("source.mov");
        std::fs::write(&input, b"video").unwrap();

        let output = resolve_output_path_blocking(
            &super::StagedClipboardVideos::default(),
            input.to_string_lossy().into_owned(),
            None,
            Some(true),
            Some("mp4".into()),
        )
        .unwrap();

        assert_eq!(
            std::path::Path::new(&output).parent(),
            Some(directory.as_path())
        );
        std::fs::remove_dir_all(directory).ok();
    }

    #[test]
    fn gif_output_path_uses_gif_extension() {
        let directory = std::env::temp_dir().join(format!(
            "vidcord_gif_output_path_test_{}",
            std::process::id()
        ));
        std::fs::create_dir_all(&directory).unwrap();

        assert_eq!(
            unique_output_path(std::path::Path::new("clip.mov"), &directory, "gif"),
            directory.join("clip-vidcord.gif")
        );
        std::fs::remove_dir_all(directory).ok();
    }

    #[test]
    fn snapshot_output_path_uses_snapshot_suffix_and_png_extension() {
        let directory = std::env::temp_dir().join(format!(
            "vidcord_snapshot_output_path_test_{}",
            std::process::id()
        ));
        std::fs::create_dir_all(&directory).unwrap();

        assert_eq!(
            unique_output_path(std::path::Path::new("clip.mov"), &directory, "png"),
            directory.join("clip-snapshot.png")
        );
        std::fs::remove_dir_all(directory).ok();
    }

    #[test]
    fn clipboard_file_validation_rejects_directories() {
        let directory =
            std::env::temp_dir().join(format!("vidcord_clipboard_test_{}", std::process::id()));
        std::fs::create_dir_all(&directory).unwrap();

        assert!(validated_clipboard_file(directory.to_string_lossy().into_owned()).is_err());
        std::fs::remove_dir_all(directory).ok();
    }

    #[test]
    fn recording_scan_breaks_timestamp_ties_by_path() {
        let root = tempfile::tempdir().unwrap();
        let time = std::time::SystemTime::now();
        let expected = write_recording(&root.path().join("z.mp4"), time);
        write_recording(&root.path().join("a.mkv"), time);
        assert_eq!(
            super::find_latest_recording_in(root.path(), &[]),
            Some(expected)
        );
    }

    fn write_recording(
        path: &std::path::Path,
        modified: std::time::SystemTime,
    ) -> std::path::PathBuf {
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, b"video").unwrap();
        std::fs::OpenOptions::new()
            .write(true)
            .open(path)
            .unwrap()
            .set_modified(modified)
            .unwrap();
        path.to_path_buf()
    }

    #[test]
    fn recording_scan_filters_extensions_and_stops_at_one_level() {
        use super::find_latest_recording_in;
        use std::time::{Duration, UNIX_EPOCH};

        let root = std::env::temp_dir().join(format!(
            "vidcord_recording_scan_test_{}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(&root).unwrap();
        let base = UNIX_EPOCH + Duration::from_secs(1_700_000_000);
        write_recording(&root.join("old.mp4"), base);
        // Newer than every video, but not a video: never a candidate.
        write_recording(&root.join("notes.txt"), base + Duration::from_secs(400));
        let expected = write_recording(
            &root.join("game").join("new.mkv"),
            base + Duration::from_secs(200),
        );
        // The newest file overall sits two levels down and is out of reach.
        write_recording(
            &root.join("game").join("deep").join("deepest.mp4"),
            base + Duration::from_secs(300),
        );

        assert_eq!(find_latest_recording_in(&root, &[]), Some(expected));
        std::fs::remove_dir_all(root).ok();
    }

    #[test]
    fn recording_scan_prefers_named_capture_folders() {
        use super::find_latest_recording_in;
        use std::time::{Duration, UNIX_EPOCH};

        let root = std::env::temp_dir().join(format!(
            "vidcord_recording_named_test_{}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(&root).unwrap();
        let base = UNIX_EPOCH + Duration::from_secs(1_700_000_000);
        write_recording(&root.join("root.mp4"), base + Duration::from_secs(300));
        let expected = write_recording(
            &root.join("Captures").join("clip.mp4"),
            base + Duration::from_secs(200),
        );

        assert_eq!(find_latest_recording_in(&root, &[]), Some(expected));
        std::fs::remove_dir_all(root).ok();
    }

    #[test]
    fn recording_scan_uses_pictures_and_desktop_only_as_a_last_resort() {
        let home = tempfile::tempdir().unwrap();
        let videos = home.path().join("Movies");
        let pictures = home.path().join("Pictures");
        let desktop = home.path().join("Desktop");
        let base = std::time::UNIX_EPOCH + std::time::Duration::from_secs(1_700_000_000);
        let movie = write_recording(&videos.join("older.mov"), base);
        write_recording(
            &pictures.join("Screen Recording 1.mov"),
            base + std::time::Duration::from_secs(1),
        );
        let newest = write_recording(
            &desktop.join("Screen Recording 2.mov"),
            base + std::time::Duration::from_secs(2),
        );
        write_recording(
            &desktop.join("nested").join("newer.mov"),
            base + std::time::Duration::from_secs(3),
        );
        let fallback_dirs = [pictures, desktop];

        assert_eq!(
            super::find_latest_recording_in(&videos, &fallback_dirs),
            Some(movie.clone())
        );
        std::fs::remove_file(movie).unwrap();
        assert_eq!(
            super::find_latest_recording_in(&videos, &fallback_dirs),
            Some(newest)
        );
    }

    #[test]
    fn recording_scan_returns_none_without_videos() {
        use super::find_latest_recording_in;

        let root = std::env::temp_dir().join(format!(
            "vidcord_recording_empty_test_{}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(&root).unwrap();
        std::fs::write(root.join("notes.txt"), b"text").unwrap();

        assert_eq!(find_latest_recording_in(&root, &[]), None);
        std::fs::remove_dir_all(root).ok();
    }

    #[test]
    fn clip_folder_skips_only_owned_clipboard_inputs() {
        let videos = super::StagedClipboardVideos::default();
        let path = super::stage_clipboard_video_blocking(&videos, b"video", "mp4", "a", 0, 5)
            .unwrap()
            .unwrap();
        let sibling = std::path::Path::new(&path).with_file_name("pasted-video-real.mp4");
        assert!(!videos.use_clip_folder(Some(true), &path));
        assert!(videos.use_clip_folder(Some(true), &sibling.to_string_lossy()));
        assert!(!videos.use_clip_folder(Some(false), &sibling.to_string_lossy()));
    }

    #[test]
    fn stage_clipboard_video_writes_supported_bytes() {
        use super::{stage_clipboard_video_blocking, StagedClipboardVideos};

        let videos = StagedClipboardVideos::default();
        let stage = |bytes: &[u8], id: &str, offset, total| {
            stage_clipboard_video_blocking(&videos, bytes, "MP4", id, offset, total)
        };
        assert_eq!(stage(b"fake ", "a", 0, 10), Ok(None));
        assert!(stage(b"video", "b", 5, 10).is_err());
        assert!(stage(b"video", "a", 4, 10).is_err());
        assert!(stage(b"vid", "a", 5, 8).is_err());
        let path = stage(b"video", "a", 5, 10).unwrap().unwrap();
        let other = stage(b"other video", "b", 0, 11).unwrap().unwrap();
        assert_eq!(std::fs::read(&path).unwrap(), b"fake video");
        assert!(path.ends_with(".MP4"));
        videos.release(&path).unwrap();
        assert!(!std::path::Path::new(&path).exists());
        assert!(std::path::Path::new(&other).exists());
        videos.clear();
        assert!(!std::path::Path::new(&other).exists());

        assert!(stage(b"nope", "c", 0, super::MAX_CLIPBOARD_VIDEO_BYTES + 1).is_err());
        assert!(stage_clipboard_video_blocking(&videos, b"nope", "exe", "c", 0, 4).is_err());
        assert_eq!(stage(b"abc", "c", 0, 6), Ok(None));
        videos.release("c").unwrap();
        assert!(stage(b"def", "c", 3, 6).is_err());
    }

    #[cfg(unix)]
    #[test]
    fn staging_rejects_symlinked_directories_without_changing_their_permissions() {
        use super::ensure_staging_directory_in;
        use std::os::unix::fs::{symlink, PermissionsExt};

        let root = std::env::temp_dir().join(format!(
            "vidcord_staging_symlink_test_{}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir(&root).unwrap();
        std::fs::set_permissions(&root, std::fs::Permissions::from_mode(0o700)).unwrap();
        let target = root.join("target");
        std::fs::create_dir(&target).unwrap();
        std::fs::set_permissions(&target, std::fs::Permissions::from_mode(0o755)).unwrap();
        let parent = root.join("private");

        symlink(&target, &parent).unwrap();
        assert!(ensure_staging_directory_in(&root, std::ffi::OsStr::new("private")).is_err());
        assert_eq!(
            std::fs::metadata(&target).unwrap().permissions().mode() & 0o777,
            0o755
        );
        std::fs::remove_file(&parent).unwrap();

        std::fs::create_dir(&parent).unwrap();
        std::fs::set_permissions(&parent, std::fs::Permissions::from_mode(0o700)).unwrap();
        symlink(&target, parent.join("staged-output")).unwrap();
        assert!(ensure_staging_directory_in(&root, std::ffi::OsStr::new("private")).is_err());
        assert_eq!(
            std::fs::metadata(&target).unwrap().permissions().mode() & 0o777,
            0o755
        );
        std::fs::remove_file(parent.join("staged-output")).unwrap();

        let staging = ensure_staging_directory_in(&root, std::ffi::OsStr::new("private")).unwrap();
        assert_eq!(
            staging,
            std::fs::canonicalize(&root)
                .unwrap()
                .join("private/staged-output")
        );
        assert_eq!(
            std::fs::metadata(&staging).unwrap().permissions().mode() & 0o777,
            0o700
        );
        std::fs::remove_dir_all(root).unwrap();
    }

    #[cfg(unix)]
    #[test]
    fn batch_staging_rejects_redirected_temporary_directory() {
        use super::{ensure_staging_directory_in, resolve_batch_output_paths_blocking};
        use std::os::unix::fs::{symlink, PermissionsExt};

        let root =
            std::env::temp_dir().join(format!("vidcord_batch_staging_test_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir(&root).unwrap();
        std::fs::set_permissions(&root, std::fs::Permissions::from_mode(0o700)).unwrap();
        let target = root.join("target");
        std::fs::create_dir(&target).unwrap();
        symlink(&target, root.join("private")).unwrap();
        let resolve = || {
            resolve_batch_output_paths_blocking(
                &super::StagedClipboardVideos::default(),
                vec!["video.mp4".into()],
                None,
                None,
                Some(true),
                None,
                || ensure_staging_directory_in(&root, std::ffi::OsStr::new("private")),
            )
        };
        assert!(resolve().is_err());
        assert_eq!(std::fs::read_dir(&target).unwrap().count(), 0);

        std::fs::remove_file(root.join("private")).unwrap();
        let outputs = resolve().unwrap();
        assert_eq!(outputs.len(), 1);
        assert_eq!(
            std::path::Path::new(&outputs[0]).parent(),
            Some(
                std::fs::canonicalize(&root)
                    .unwrap()
                    .join("private/staged-output")
                    .as_path()
            )
        );
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn staged_output_is_published_and_removed_from_staging() {
        let staging = staging_directory();
        std::fs::create_dir_all(&staging).unwrap();
        let staged = staging.join(format!("publish-test-{}.mp4", std::process::id()));
        std::fs::write(&staged, b"compressed-video").unwrap();

        let destination_dir =
            std::env::temp_dir().join(format!("vidcord_publish_test_{}", std::process::id()));
        std::fs::create_dir_all(&destination_dir).unwrap();
        let destination = destination_dir.join("saved.mp4");

        let published = publish_staged_output_blocking(
            staged.to_string_lossy().into_owned(),
            destination.to_string_lossy().into_owned(),
        )
        .unwrap();

        assert_eq!(published, destination.to_string_lossy());
        assert_eq!(std::fs::read(&destination).unwrap(), b"compressed-video");
        assert!(!staged.exists());
        std::fs::remove_dir_all(destination_dir).ok();
    }

    #[test]
    fn batch_staged_output_never_replaces_an_existing_destination() {
        let staging = staging_directory();
        std::fs::create_dir_all(&staging).unwrap();
        let staged = staging.join(format!(
            "publish-batch-collision-{}.mp4",
            std::process::id()
        ));
        std::fs::write(&staged, b"compressed-video").unwrap();

        let destination_dir = std::env::temp_dir().join(format!(
            "vidcord_publish_batch_collision_{}",
            std::process::id()
        ));
        std::fs::create_dir_all(&destination_dir).unwrap();
        let destination = destination_dir.join("saved.mp4");
        std::fs::write(&destination, b"existing").unwrap();

        assert!(publish_staged_output_without_replacing_blocking(
            staged.to_string_lossy().into_owned(),
            destination.to_string_lossy().into_owned(),
        )
        .is_err());
        assert_eq!(std::fs::read(&destination).unwrap(), b"existing");
        assert!(staged.exists());

        std::fs::remove_file(staged).ok();
        std::fs::remove_dir_all(destination_dir).ok();
    }

    #[test]
    fn staged_output_uses_a_same_filesystem_hard_link_when_available() {
        let directory =
            std::env::temp_dir().join(format!("vidcord_publish_link_test_{}", std::process::id()));
        std::fs::create_dir_all(&directory).unwrap();
        let staged = directory.join("staged.mp4");
        std::fs::write(&staged, b"compressed-video").unwrap();

        let temporary = publish_to_temporary(&staged, &directory, "temporary.mp4", false).unwrap();
        assert_eq!(std::fs::read(&temporary).unwrap(), b"compressed-video");
        // A second publish of the same destination reserves a distinct temp.
        let second = publish_to_temporary(&staged, &directory, "temporary.mp4", false).unwrap();
        assert_ne!(temporary, second);
        assert_eq!(std::fs::read(&second).unwrap(), b"compressed-video");

        std::fs::remove_dir_all(directory).ok();
    }

    #[test]
    fn focused_window_suppresses_system_notification_delivery() {
        let mut delivered = false;
        let result = deliver_notification_if_unfocused(true, || {
            delivered = true;
            Ok(())
        })
        .unwrap();

        assert!(!result);
        assert!(!delivered);
    }

    #[test]
    fn unfocused_window_propagates_notification_delivery_result() {
        assert!(deliver_notification_if_unfocused(false, || Ok(())).unwrap());
        assert_eq!(
            deliver_notification_if_unfocused(false, || Err("service unavailable".to_string())),
            Err("service unavailable".to_string())
        );
    }

    #[test]
    fn notification_activation_focuses_only_for_the_default_action() {
        use notify_rust::{CloseReason, NotificationResponse};

        assert!(notification_response_requests_focus(
            &NotificationResponse::Default
        ));
        assert!(notification_response_requests_focus(
            &NotificationResponse::Action("default".to_string())
        ));
        assert!(!notification_response_requests_focus(
            &NotificationResponse::Action("other".to_string())
        ));
        assert!(!notification_response_requests_focus(
            &NotificationResponse::Closed(CloseReason::Dismissed)
        ));
    }

    #[test]
    fn macos_development_notification_values_are_passed_as_data_arguments() {
        let title = "Compression \"Complete\"";
        let body = "Saved C:\\clips\\one.mp4\nReady.";
        let args = macos_notification_arguments(title, body);

        assert_eq!(args[7], title);
        assert_eq!(args[8], body);
        assert!(!args[3].contains(title));
        assert!(!args[3].contains(body));
    }

    #[test]
    fn macos_clipboard_filenames_preserve_each_file_item_name() {
        let files = [
            std::path::PathBuf::from("/tmp/clip one.mp4"),
            std::path::PathBuf::from("/tmp/clip-two.mp4"),
        ];
        let names = files
            .iter()
            .map(|file| macos_clipboard_filename(file))
            .collect::<Vec<_>>();
        assert_eq!(names.join("\r"), "clip one.mp4\rclip-two.mp4");
    }

    #[test]
    fn linux_notification_body_preserves_markup_as_visible_text() {
        assert_eq!(
            escape_xdg_notification_markup("Failed <clip> & retry"),
            "Failed &lt;clip&gt; &amp; retry"
        );
    }

    #[test]
    fn windows_notification_uses_fallback_identity_in_cargo_builds() {
        assert!(is_cargo_target_profile_directory(std::path::Path::new(
            "/project/target/debug"
        )));
        assert!(is_cargo_target_profile_directory(std::path::Path::new(
            "/project/target/x86_64-pc-windows-msvc/release"
        )));
        assert!(!is_cargo_target_profile_directory(std::path::Path::new(
            "/Applications/vidcord"
        )));
    }

    #[test]
    fn windows_shell_paths_remove_extended_length_drive_prefixes() {
        assert_eq!(
            normalize_windows_shell_path(std::path::Path::new(
                r"\\?\C:\Users\andy\Videos\clip-vidcord.mp4"
            )),
            std::path::PathBuf::from(r"C:\Users\andy\Videos\clip-vidcord.mp4")
        );
    }

    #[test]
    fn windows_shell_paths_convert_extended_length_unc_prefixes() {
        assert_eq!(
            normalize_windows_shell_path(std::path::Path::new(
                r"\\?\UNC\server\share\clip-vidcord.mp4"
            )),
            std::path::PathBuf::from(r"\\server\share\clip-vidcord.mp4")
        );
    }

    #[test]
    fn windows_shell_paths_leave_normal_paths_unchanged() {
        let path = std::path::Path::new(r"D:\Videos\clip-vidcord.mp4");
        assert_eq!(normalize_windows_shell_path(path), path);
    }
}
