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

pub struct Instance(File, TcpListener, [u8; 32]);
impl Instance {
    pub fn acquire() -> io::Result<Option<Self>> {
        let folder = dirs::config_dir()
            .ok_or(io::ErrorKind::NotFound)?
            .join("vidcord-native");
        Self::acquire_in(folder, || {
            std::env::args_os()
                .skip(1)
                .filter_map(|p| std::path::absolute(p).ok())
                .collect()
        })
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
                        if let Ok(mut stream) = TcpStream::connect_timeout(
                            &(Ipv4Addr::LOCALHOST, port).into(),
                            Duration::from_millis(150),
                        ) {
                            stream.set_write_timeout(Some(Duration::from_secs(2)))?;
                            stream.write_all(&key)?;
                            serde_json::to_writer(stream, &paths)?;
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
        serde_json::to_writer(&address, &(listener.local_addr()?.port(), key))?;
        address.persist(endpoint)?;
        Ok(Some(Self(owner, listener, key)))
    }
    pub fn listen(self, app: AppHandle) {
        std::thread::spawn(move || {
            let Self(_lock, listener, key) = self;
            for mut stream in listener.incoming().flatten() {
                let mut received = [0; 32];
                if stream
                    .set_read_timeout(Some(Duration::from_secs(1)))
                    .is_err()
                    || stream.read_exact(&mut received).is_err()
                    || received != key
                {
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
pub fn reveal(path: &std::path::Path) {
    #[cfg(windows)]
    let result = std::process::Command::new("explorer.exe")
        .arg("/select,")
        .arg(path)
        .spawn();
    #[cfg(target_os = "macos")]
    let result = std::process::Command::new("open")
        .arg("-R")
        .arg(path)
        .spawn();
    #[cfg(target_os = "linux")]
    let result = show_files_in_file_explorer_linux(&[path.to_owned()]);
    if result.is_err() {
        if let Some(dir) = path.parent() {
            let _ = open::that_detached(dir);
        }
    }
}
pub fn notifications(ctx: egui::Context) -> std::sync::mpsc::Sender<String> {
    let (tx, rx) = std::sync::mpsc::channel::<String>();
    std::thread::spawn(move || {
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
            if notify_rust::check_bundle().is_err()
                || !matches!(notify_rust::request_auth_blocking(), Ok(true))
            {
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
            match n.show() {
                Ok(handle) => {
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
                    });
                }
                Err(_) => crate::log::vidcord_log("System notification delivery failed"),
            }
        }
    });
    tx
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
                let hwnd=GetActiveWindow();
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
pub fn progress(_: Option<u64>) {}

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
        for (mime, ext) in [
            ("video/mp4", "mp4"),
            ("video/webm", "webm"),
            ("video/quicktime", "mov"),
            ("video/x-matroska", "mkv"),
            ("video/x-msvideo", "avi"),
            ("video/x-ms-wmv", "wmv"),
            ("video/x-flv", "flv"),
        ] {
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
    drop(first);
    assert!(Instance::acquire_in(d.path().into(), Vec::new)
        .unwrap()
        .is_some());
}
