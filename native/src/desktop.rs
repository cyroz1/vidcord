//! Desktop integration independent of the webview. A per-user, locked
//! rendezvous file identifies the running process and authenticates local opens.
use crate::events::{AppHandle, Event};
use egui::ViewportCommand;
use std::{
    fs::File,
    io::{self, Read, Write},
    net::{Ipv4Addr, TcpListener, TcpStream},
    path::PathBuf,
    time::Duration,
};

// The installed desktop file declares %U. Convert local file URLs on
// both cold start and second-instance forwarding, preserving raw OS paths.
pub fn launch_paths() -> Vec<PathBuf> {
    std::env::args_os()
        .skip(1)
        .filter_map(launch_path)
        .collect()
}
fn launch_path(arg: std::ffi::OsString) -> Option<PathBuf> {
    if let Some(text) = arg.to_str().filter(|s| s.starts_with("file://")) {
        return url::Url::parse(text).ok()?.to_file_path().ok();
    }
    std::path::absolute(arg).ok()
}
#[test]
fn desktop_path_round_trips_escaped_characters() {
    let path = std::env::temp_dir().join("clip #1 %.mp4");
    let uri = url::Url::from_file_path(&path).unwrap();
    assert_eq!(launch_path(uri.as_str().into()), Some(path.clone()));
    assert_eq!(launch_path(path.clone().into()), Some(path));
}
pub struct Instance(File, TcpListener, [u8; 32]);
#[cfg(unix)]
impl Drop for Instance {
    fn drop(&mut self) {
        // A concurrently spawning child can hold a duplicate until exec.
        // Release the shared flock now so a new launch cannot forward to
        // the retiring listener while that descriptor is still alive.
        let _ = self.0.unlock();
    }
}
impl Instance {
    pub fn acquire() -> io::Result<Option<Self>> {
        let folder = dirs::config_dir()
            .ok_or(io::ErrorKind::NotFound)?
            .join("vidcord-native");
        Self::acquire_in(folder, launch_paths)
    }
    fn acquire_in(
        folder: PathBuf,
        paths: impl FnOnce() -> Vec<PathBuf>,
    ) -> io::Result<Option<Self>> {
        std::fs::create_dir_all(&folder)?;
        let mut file = File::options();
        file.create(true).truncate(false).read(true).write(true);
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt;
            file.mode(0o600);
        }
        let owner = file.open(folder.join("instance.lock"))?;
        let endpoint = folder.join("instance");
        match owner.try_lock() {
            Ok(()) => {}
            Err(std::fs::TryLockError::Error(err)) => return Err(err),
            Err(std::fs::TryLockError::WouldBlock) => {
                let paths = paths();
                for _ in 0..15 {
                    if let Ok((port, key)) = serde_json::from_slice::<(u16, [u8; 32])>(
                        &std::fs::read(&endpoint).unwrap_or_default(),
                    ) {
                        if let Ok(stream) = TcpStream::connect_timeout(
                            &(Ipv4Addr::LOCALHOST, port).into(),
                            Duration::from_millis(150),
                        ) {
                            stream.set_write_timeout(Some(Duration::from_secs(2)))?;
                            // Keep the same authenticated wire format, but batch
                            // JSON tokens into a single write for typical opens.
                            let mut request = io::BufWriter::with_capacity(1024, stream);
                            request.write_all(&key)?;
                            serde_json::to_writer(&mut request, &paths)?;
                            request.flush()?;
                            return Ok(None);
                        }
                    }
                    std::thread::sleep(Duration::from_millis(40));
                }
                return Err(io::ErrorKind::TimedOut.into());
            }
        }
        let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0))?;
        let mut key = [0; 32];
        use ring::rand::SecureRandom;
        ring::rand::SystemRandom::new()
            .fill(&mut key)
            .map_err(|_| io::ErrorKind::Other)?;
        let address = tempfile::NamedTempFile::new_in(folder)?;
        // Serialize the small rendezvous record in memory to avoid a file
        // write per JSON token before the first window appears.
        let record = serde_json::to_vec(&(listener.local_addr()?.port(), key))?;
        address.as_file().write_all(&record)?;
        address.persist(endpoint)?;
        Ok(Some(Self(owner, listener, key)))
    }
    pub fn listen(self, app: AppHandle) {
        std::thread::spawn(move || {
            let Self(_lock, listener, key) = &self;
            for stream in listener.incoming().flatten() {
                let mut received = [0; 32];
                if stream
                    .set_read_timeout(Some(Duration::from_secs(1)))
                    .is_err()
                {
                    continue;
                }
                let mut stream = io::BufReader::with_capacity(1024, stream);
                if stream.read_exact(&mut received).is_err() || &received != key {
                    continue;
                }
                if let Ok(paths) =
                    serde_json::from_reader::<_, Vec<PathBuf>>(stream.take(1024 * 1024))
                {
                    if paths.iter().all(|p| p.is_absolute()) {
                        app.send(Event::Open(paths))
                    }
                }
            }
        });
    }
}
pub fn focus(ctx: &egui::Context) {
    ctx.send_viewport_cmd(ViewportCommand::Minimized(false));
    ctx.send_viewport_cmd(ViewportCommand::Focus);
}
#[cfg(windows)]
include!("commands/windows_reveal.rs");

pub fn reveal(paths: &[PathBuf]) {
    #[cfg(windows)]
    let result = show_files_in_file_explorer_windows(paths);
    #[cfg(target_os = "macos")]
    let result = std::process::Command::new("open")
        .arg("-R")
        .args(paths)
        .spawn();
    #[cfg(target_os = "linux")]
    let result = show_files_in_file_explorer_linux(paths);
    if result.is_err() {
        let mut seen = std::collections::HashSet::new();
        for dir in paths.iter().filter_map(|p| p.parent()) {
            if seen.insert(dir) {
                let _ = open::that_detached(dir);
            }
        }
    }
}
pub fn notifications(ctx: egui::Context) -> std::sync::mpsc::Sender<String> {
    let (tx, rx) = std::sync::mpsc::channel::<String>();
    std::thread::spawn(move || {
        let listeners = std::sync::Arc::new(std::sync::atomic::AtomicUsize::new(0));
        for msg in rx {
            if ctx.input(|i| i.focused) {
                continue;
            }
            #[cfg(target_os = "linux")]
            let msg = msg
                .replace('&', "&amp;")
                .replace('<', "&lt;")
                .replace('>', "&gt;");
            #[cfg(target_os = "macos")]
            if notify_rust::check_bundle().is_err() {
                // Development builds have no bundle ID. Never pass message text as script.
                let mut cmd = std::process::Command::new("/usr/bin/osascript");
                cmd.args([
                    "-e",
                    "on run argv",
                    "-e",
                    "display notification (item 1 of argv) with title \"vidcord\"",
                    "-e",
                    "end run",
                    "--",
                    &msg,
                ]);
                if let Ok(child) = crate::gpu::spawn_captured_command(&mut cmd) {
                    let _ = child.wait_for_output(Duration::from_secs(5));
                }
                continue;
            }
            #[cfg(target_os = "macos")]
            if !matches!(notify_rust::request_auth_blocking(), Ok(true)) {
                continue;
            }
            let mut n = notify_rust::Notification::new();
            n.appname("vidcord")
                .summary("vidcord")
                .body(&msg)
                .auto_icon()
                .timeout(Duration::from_secs(30));
            #[cfg(target_os = "linux")]
            n.action("default", "Open vidcord");
            #[cfg(windows)]
            if std::env::current_exe().is_ok_and(|exe| {
                exe.file_name()
                    .is_some_and(|s| s.eq_ignore_ascii_case("vidcord.exe"))
            }) {
                n.app_id("com.cyroz1.vidcord");
            }
            if ctx.input(|i| i.focused) {
                continue;
            }
            match n.show() {
                Ok(handle) => {
                    use std::sync::atomic::Ordering::Relaxed;
                    if listeners.load(Relaxed) >= 8 {
                        continue;
                    }
                    listeners.fetch_add(1, Relaxed);
                    let listeners = listeners.clone();
                    let ctx = ctx.clone();
                    std::thread::spawn(move || {
                        use notify_rust::NotificationResponse;
                        let _ = handle.wait_for_response(|r: &NotificationResponse| {
                            if matches!(r, NotificationResponse::Default)
                                || matches!(r,NotificationResponse::Action(a) if a=="default")
                            {
                                focus(&ctx)
                            }
                        });
                        listeners.fetch_sub(1, Relaxed);
                    });
                }
                Err(_) => crate::log::vidcord_log("System notification delivery failed"),
            }
        }
    });
    tx
}
#[cfg(windows)]
thread_local! {static MAIN_HWND:std::cell::Cell<isize>=const {std::cell::Cell::new(0)};}
#[cfg(all(windows, not(feature = "glow")))]
pub fn set_window(window: &winit::window::Window) {
    use winit::raw_window_handle::{HasWindowHandle, RawWindowHandle};
    if let Ok(handle) = window.window_handle() {
        if let RawWindowHandle::Win32(h) = handle.as_raw() {
            MAIN_HWND.set(h.hwnd.get());
        }
    }
}
#[cfg(windows)]
pub fn progress(percent: Option<u64>) {
    use windows::Win32::{
        System::Com::*, UI::Input::KeyboardAndMouse::GetActiveWindow, UI::Shell::*,
    };
    thread_local! {
        static TASK:Option<(ITaskbarList3,windows::Win32::Foundation::HWND)>= {
            // SAFETY: the taskbar object stays on the window's STA thread.
            unsafe{
                let hwnd=match MAIN_HWND.get(){0=>GetActiveWindow(), raw=>windows::Win32::Foundation::HWND(raw as *mut _)};
                if hwnd.is_invalid(){None}else{
                    let task:windows::core::Result<ITaskbarList3>=CoCreateInstance(&TaskbarList,None,CLSCTX_INPROC_SERVER);
                    task.ok().filter(|t|t.HrInit().is_ok()).map(|t|(t,hwnd))
                }
            }
        };
    }
    TASK.with(|task| {
        if let Some((task, hwnd)) = task {
            // SAFETY: both handles belong to this thread and the same window.
            unsafe {
                if let Some(p) = percent {
                    let _ = task.SetProgressValue(*hwnd, p.min(100), 100);
                } else {
                    let _ = task.SetProgressState(*hwnd, TBPF_NOPROGRESS);
                }
            }
        }
    });
}
#[cfg(target_os = "macos")]
pub use crate::macos::progress;
#[cfg(target_os = "linux")]
pub fn progress(percent: Option<u64>) {
    // Unity-compatible docks track the signal sender, so reuse one session
    // connection and hide progress on completion and cancellation.
    static TX: std::sync::OnceLock<std::sync::mpsc::Sender<Option<u64>>> =
        std::sync::OnceLock::new();
    let tx = TX.get_or_init(|| {
        let (tx, rx) = std::sync::mpsc::channel::<Option<u64>>();
        std::thread::spawn(move || {
            use zbus::Variant as Value;
            let Ok(runtime) = tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()
            else {
                return;
            };
            let Ok(bus) = runtime.block_on(zbus::Connection::session()) else {
                return;
            };
            while let Ok(percent) = rx.recv() {
                let percent = rx.try_iter().last().unwrap_or(percent);
                let props = std::collections::HashMap::from([
                    ("progress-visible", Value::from(percent.is_some())),
                    (
                        "progress",
                        Value::from(percent.unwrap_or(0).min(100) as f64 / 100.),
                    ),
                ]);
                for id in [
                    "application://vidcord.desktop",
                    "application://com.cyroz1.vidcord.desktop",
                    "application://com.cyroz1.vidcord-native.desktop",
                ] {
                    let _ = runtime.block_on(bus.emit_signal(
                        None::<&str>,
                        "/com/canonical/Unity/LauncherEntry/vidcord",
                        "com.canonical.Unity.LauncherEntry",
                        "Update",
                        &(id, &props),
                    ));
                }
            }
        });
        tx
    });
    let _ = tx.send(percent);
}

#[cfg(target_os = "linux")]
pub fn show_files_in_file_explorer_linux(files: &[PathBuf]) -> Result<(), String> {
    let urls = files
        .iter()
        .map(|path| {
            url::Url::from_file_path(path)
                .map(|u| u.to_string().replace(',', "%2C"))
                .map_err(|_| "Invalid file path")
        })
        .collect::<Result<Vec<_>, _>>()?;
    let ok = std::process::Command::new("dbus-send")
        .args([
            "--session",
            "--print-reply",
            "--reply-timeout=2000",
            "--dest=org.freedesktop.FileManager1",
            "/org/freedesktop/FileManager1",
            "org.freedesktop.FileManager1.ShowItems",
        ])
        .arg(format!("array:string:{}", urls.join(",")))
        .arg("string:")
        .output()
        .is_ok_and(|o| o.status.success());
    if ok {
        return Ok(());
    }
    open::that_detached(
        files
            .first()
            .and_then(|p| p.parent())
            .ok_or("Missing parent")?,
    )
    .map_err(|e| e.to_string())
}
const VIDEO_TYPES: [(&str, &str); 7] = [
    ("video/mp4", "mp4"),
    ("video/webm", "webm"),
    ("video/quicktime", "mov"),
    ("video/x-matroska", "mkv"),
    ("video/x-msvideo", "avi"),
    ("video/x-ms-wmv", "wmv"),
    ("video/x-flv", "flv"),
];
// AppKit can exit on Command-Q without dropping the editor. Keep raw
// clipboard files in a private session directory so that even an in-flight
// paste is cleaned up. Finder references never enter this directory.
#[cfg(target_os = "macos")]
fn paste_directory() -> io::Result<PathBuf> {
    use std::os::unix::fs::PermissionsExt;
    use std::sync::Mutex;
    static SESSION: Mutex<Option<tempfile::TempDir>> = Mutex::new(None);

    extern "C" fn cleanup() {
        let dir = SESSION.lock().unwrap_or_else(|e| e.into_inner()).take();
        drop(dir);
    }

    let mut session = SESSION.lock().unwrap_or_else(|e| e.into_inner());
    if let Some(dir) = session.as_ref() {
        return Ok(dir.path().to_owned());
    }
    let dir = tempfile::Builder::new()
        .prefix("vidcord-clipboard-")
        .permissions(std::fs::Permissions::from_mode(0o700))
        .tempdir()?;
    // SAFETY: the callback has C linkage and only accesses process-lifetime state.
    if unsafe { libc::atexit(cleanup) } != 0 {
        return Err(io::Error::other("Could not register clipboard cleanup"));
    }
    let path = dir.path().to_owned();
    *session = Some(dir);
    Ok(path)
}

#[cfg(target_os = "macos")]
#[test]
fn clipboard_files_are_cleaned_on_exit_without_editor_drop() {
    const CHILD: &str = "VIDCORD_TEST_PASTE_EXIT";
    if let Some(marker) = std::env::var_os(CHILD) {
        let file = stage_video(&b"sample"[..], "mp4").unwrap();
        assert!(file.path().exists());
        std::fs::write(marker, file.path().to_str().unwrap()).unwrap();
        std::process::exit(0);
    }
    let dir = tempfile::tempdir().unwrap();
    let marker = dir.path().join("path");
    let status = std::process::Command::new(std::env::current_exe().unwrap())
        .args([
            "--exact",
            "desktop::clipboard_files_are_cleaned_on_exit_without_editor_drop",
        ])
        .env(CHILD, &marker)
        .status()
        .unwrap();
    assert!(status.success());
    let file = PathBuf::from(std::fs::read_to_string(marker).unwrap());
    assert!(!file.exists());
    assert!(!file.parent().unwrap().exists());
}

#[cfg(any(not(windows), test))]
fn stage_video(input: impl Read, ext: &str) -> Result<tempfile::NamedTempFile, String> {
    const LIMIT: u64 = 512 * 1024 * 1024;
    let mut builder = tempfile::Builder::new();
    let suffix = format!(".{ext}");
    builder.prefix("vidcord-paste-").suffix(&suffix);
    #[cfg(target_os = "macos")]
    let file = builder.tempfile_in(paste_directory().map_err(|e| e.to_string())?);
    #[cfg(not(target_os = "macos"))]
    let file = builder.tempfile();
    let mut file = file.map_err(|e| e.to_string())?;
    let len = io::copy(&mut input.take(LIMIT + 1), &mut file).map_err(|e| e.to_string())?;
    if len == 0 || len > LIMIT {
        return Err("Clipboard video must be between 1 byte and 512 MB".into());
    }
    Ok(file)
}
#[test]
fn staged_clipboard_owns_bytes_until_drop() {
    assert!(stage_video(io::empty(), "mp4").is_err());
    let f = stage_video(&b"sample"[..], "webm").unwrap();
    let p = f.path().to_path_buf();
    assert_eq!(std::fs::read(&p).unwrap(), b"sample");
    drop(f);
    assert!(!p.exists());
}

#[cfg(target_os = "macos")]
pub fn pasted_video() -> Result<tempfile::NamedTempFile, String> {
    use objc2_app_kit::NSPasteboard;
    use objc2_foundation::NSString;
    objc2::rc::autoreleasepool(|_| {
        let board = NSPasteboard::generalPasteboard();
        for (kind, ext) in [
            ("public.mpeg-4", "mp4"),
            ("com.apple.quicktime-movie", "mov"),
        ]
        .into_iter()
        .chain(VIDEO_TYPES)
        {
            if let Some(data) = board.dataForType(&NSString::from_str(kind)) {
                if data.length() > 512 * 1024 * 1024 {
                    return Err("Clipboard video exceeds 512 MB".into());
                }
                return stage_video(data.to_vec().as_slice(), ext);
            }
        }
        Err("Copy a video file first".into())
    })
}

#[cfg(target_os = "linux")]
pub fn pasted_video() -> Result<tempfile::NamedTempFile, String> {
    use std::process::{Command, Stdio};
    let wayland = std::env::var_os("WAYLAND_DISPLAY").is_some();
    let read = |kind: Option<&str>| {
        let mut cmd = Command::new("timeout");
        cmd.args(["15s", if wayland { "wl-paste" } else { "xclip" }]);
        if wayland {
            if let Some(mime) = kind {
                cmd.args(["--no-newline", "--type", mime]);
            } else {
                cmd.arg("--list-types");
            }
        } else {
            cmd.args([
                "-selection",
                "clipboard",
                "-out",
                "-target",
                kind.unwrap_or("TARGETS"),
            ]);
        }
        cmd.stdin(Stdio::null())
            .stderr(Stdio::null())
            .stdout(Stdio::piped())
            .spawn()
    };
    let missing = "Copy a video file first";
    let mut query =
        read(None).map_err(|_| "Binary paste requires wl-paste on Wayland or xclip on X11")?;
    let mut types = String::new();
    let result = query
        .stdout
        .take()
        .unwrap()
        .take(65536)
        .read_to_string(&mut types);
    let status = query.wait().map_err(|e| e.to_string())?;
    if result.is_err() || !status.success() {
        return Err(missing.into());
    }
    let (mime, ext) = VIDEO_TYPES
        .into_iter()
        .find(|(mime, _)| types.lines().any(|line| line == *mime))
        .ok_or(missing)?;
    let mut child = read(Some(mime)).map_err(|e| e.to_string())?;
    let file = stage_video(child.stdout.take().unwrap(), ext);
    if !child.wait().map_err(|e| e.to_string())?.success() {
        return Err("Clipboard transfer failed".into());
    }
    file
}
#[cfg(windows)]
pub fn pasted_video() -> Result<tempfile::NamedTempFile, String> {
    use windows::{
        core::HSTRING,
        Win32::{
            Foundation::HGLOBAL,
            System::{DataExchange::*, Memory::*},
        },
    };
    struct Clipboard;
    impl Drop for Clipboard {
        fn drop(&mut self) {
            // SAFETY: the guard is created only on a successful OpenClipboard.
            unsafe {
                let _ = CloseClipboard();
            }
        }
    }
    let missing = "Copy a video file first";
    // SAFETY: only registered binary formats are read. Keep the clipboard
    // open and the system handle locked for the lifetime of the byte slice.
    unsafe {
        OpenClipboard(None).map_err(|_| "Clipboard busy")?;
        let _clipboard = Clipboard;
        for (mime, ext) in VIDEO_TYPES {
            let fmt = RegisterClipboardFormatW(&HSTRING::from(mime));
            if fmt == 0 || IsClipboardFormatAvailable(fmt).is_err() {
                continue;
            }
            let raw = GetClipboardData(fmt).map_err(|_| missing)?;
            let h = HGLOBAL(raw.0);
            let len = GlobalSize(h);
            if len == 0 || len > 512 * 1024 * 1024 {
                return Err("Clipboard video must be between 1 byte and 512 MB".into());
            }
            let mut file = tempfile::Builder::new()
                .prefix("vidcord-paste-")
                .suffix(&format!(".{ext}"))
                .tempfile()
                .map_err(|e| e.to_string())?;
            let bytes = GlobalLock(h);
            if bytes.is_null() {
                return Err(missing.into());
            }
            let result = file.write_all(std::slice::from_raw_parts(bytes.cast(), len));
            let _ = GlobalUnlock(h);
            result.map_err(|e| e.to_string())?;
            return Ok(file);
        }
    }
    Err(missing.into())
}

#[test]
fn second_instance_forwards_to_first() {
    let d = tempfile::tempdir().unwrap();
    let first = Instance::acquire_in(d.path().into(), Vec::new)
        .unwrap()
        .unwrap();
    let path = d.path().join("clip with spaces 🎞.mp4");
    let second = Instance::acquire_in(d.path().into(), || vec![path.clone()]).unwrap();
    assert!(second.is_none());
    let (mut client, _) = first.1.accept().unwrap();
    let mut key = [0; 32];
    client.read_exact(&mut key).unwrap();
    assert_eq!(key, first.2);
    assert_eq!(
        serde_json::from_reader::<_, Vec<PathBuf>>(client).unwrap(),
        vec![path]
    );
    // Model a child that has inherited the open file description but has
    // not yet closed its copy on exec.
    #[cfg(unix)]
    let _inherited = first.0.try_clone().unwrap();
    drop(first);
    assert!(Instance::acquire_in(d.path().into(), Vec::new)
        .unwrap()
        .is_some());
}
