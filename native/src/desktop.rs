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
                let paths: Vec<_> = std::env::args_os()
                    .skip(1)
                    .filter_map(|p| std::path::absolute(p).ok())
                    .collect();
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
    let result = std::process::Command::new("dbus-send")
        .args([
            "--session",
            "--dest=org.freedesktop.FileManager1",
            "--type=method_call",
            "/org/freedesktop/FileManager1",
            "org.freedesktop.FileManager1.ShowItems",
        ])
        .arg(format!(
            "array:string:{}",
            url::Url::from_file_path(path)
                .map(|u| u.to_string())
                .unwrap_or_default()
        ))
        .arg("string:")
        .spawn();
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
#[cfg(not(windows))]
pub fn progress(_: Option<u64>) {}
