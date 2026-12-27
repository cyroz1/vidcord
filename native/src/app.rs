use crate::{
    compression,
    events::{AppHandle, Event},
    ffmpeg,
    media::{self, Clip, Profile},
    preview::Preview,
};
use egui::{Context, ViewportCommand};
use serde::{Deserialize, Serialize};
use std::{
    collections::BTreeMap,
    path::PathBuf,
    sync::mpsc::{self, Receiver},
    time::{Duration, Instant},
};

#[derive(Default, PartialEq, Serialize, Deserialize, Clone)]
pub struct Preferences {
    #[serde(default)]
    pub update_last_check: u64,
    #[serde(default)]
    pub update_dismissed_version: Option<String>,
    pub current: Profile,
    pub presets: BTreeMap<String, Profile>,
}
impl Preferences {
    fn path() -> Option<PathBuf> {
        if cfg!(any(test, feature = "e2e")) {
            return None;
        }
        Some(dirs::config_dir()?.join("vidcord-native/settings.json"))
    }
    fn load() -> Self {
        if Self::path().is_some_and(|p| !p.exists()) {
            let v = crate::settings::SettingsManager::load();
            if v.get("quality_index").is_some() {
                return Self::migrate(&v);
            }
        }
        Self::path()
            .and_then(|p| std::fs::read(p).ok())
            .and_then(|b| serde_json::from_slice::<Self>(&b).ok())
            .filter(|v| v.current.valid() && v.presets.values().all(Profile::valid))
            .unwrap_or_default()
    }
    fn save(&self) -> std::io::Result<()> {
        let Some(path) = Self::path() else {
            return Ok(());
        };
        let dir = path.parent().unwrap();
        std::fs::create_dir_all(dir)?;
        let mut file = tempfile::NamedTempFile::new_in(dir)?;
        serde_json::to_writer(file.as_file_mut(), self)?;
        file.as_file().sync_all()?;
        file.persist(path)?;
        Ok(())
    }
}
fn unix_time() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs()
}
fn update_due(last: u64, now: u64) -> bool {
    last == 0 || last > now || now - last >= 6 * 3600
}
#[test]
fn update_cooldown_handles_clock_changes() {
    assert!(!update_due(10, 21609));
    assert!(update_due(10, 21610));
    assert!(update_due(11, 10));
}
pub struct Editor {
    pub app: AppHandle,
    rx: Receiver<Event>,
    pub(crate) runtime: tokio::runtime::Runtime,
    notifications: Option<mpsc::Sender<String>>,
    pending_open: Vec<PathBuf>,
    task_progress: Option<u64>,
    pub installing: bool,
    pub privileged: bool,
    pub install_message: String,
    pub description: String,
    pub sending: bool,
    pub update: Option<String>,
    pub release_version: Option<String>,
    pub checking: bool,
    pub update_message: String,
    pub scan_progress: String,
    pub page: usize,
    pub active_end: bool,
    pub prefs: Preferences,
    saved: Preferences,
    save_thread: Option<std::thread::JoinHandle<()>>,
    save_tx: Option<mpsc::Sender<Preferences>>,
    pub clips: Vec<Clip>,
    pub index: usize,
    pub mode: usize,
    pub preview: Preview,
    pub encoders: Vec<(String, String)>,
    pub auto: String,
    pub importing: bool,
    generation: u64,
    key_request: u64,
    pub loading_keys: bool,
    pub busy: bool,
    job: Option<tokio::task::JoinHandle<()>>,
    cancel_tx: Option<tokio::sync::oneshot::Sender<()>>,
    pub cancelling: bool,
    pub progress: f32,
    pub status: String,
    pub notice: Option<(String, Instant)>,
    pub panel: String,
    pub name: String,
    pub zoom: f64,
    pub timeline_center: Option<f64>,
    pub clock_labels: bool,
    pub snap: f64,
    pub repeat: bool,
    pub drag: usize,
    pub hover_time: Option<f64>,
    pub drag_origin: Option<(f64, f64)>,
    pub drag_start: f64,

    pub dialog_info: String,
    pasted: Vec<tempfile::NamedTempFile>,
    pub clipboard: Option<arboard::Clipboard>,
    pub staging: Option<tempfile::TempDir>,
    #[cfg(feature = "e2e")]
    pub bench: Option<crate::bench::Bench>,
}
fn discover(handle: AppHandle) {
    let result = ffmpeg::get_available_encoders();
    let auto = result
        .encoders
        .iter()
        .find(|(k, _)| k.starts_with("h264_") && result.auto_selectable.contains(k))
        .map(|x| x.0.clone())
        .unwrap_or("libx264".into());
    handle.send(Event::Encoders(result.encoders, auto));
    if result.ffmpeg_missing {
        handle.send(Event::Setup)
    }
}
impl Editor {
    pub fn new(ctx: Context) -> Self {
        crate::ui::setup(&ctx);
        let (tx, rx) = mpsc::channel();
        let app = AppHandle(tx, ctx.clone());
        let runtime = tokio::runtime::Builder::new_multi_thread()
            .worker_threads(2)
            .enable_all()
            .build()
            .unwrap();
        let handle = app.clone();
        runtime.spawn_blocking(move || discover(handle));
        #[cfg(target_os = "macos")]
        if !cfg!(test) {
            crate::macos::attach(app.clone())
        }
        if let Some(instance) = crate::INSTANCE.lock().unwrap().take() {
            instance.listen(app.clone());
        }
        let prefs = Preferences::load();
        let (save_tx, save_rx) = mpsc::channel::<Preferences>();
        let save_thread = Preferences::path().map(|_| {
            std::thread::spawn(move || {
                while let Ok(mut latest) = save_rx.recv() {
                    while let Ok(next) = save_rx.recv_timeout(Duration::from_millis(350)) {
                        latest = next
                    }
                    if let Err(e) = latest.save() {
                        crate::log::vidcord_log(&format!("Settings save failed: {e}"))
                    }
                }
            })
        });
        let mut editor = Self {
            save_tx: save_thread.as_ref().map(|_| save_tx),
            save_thread,
            app,
            rx,
            runtime,
            notifications: (!cfg!(any(test, feature = "e2e")))
                .then(|| crate::desktop::notifications(ctx.clone())),
            pending_open: vec![],
            task_progress: None,
            installing: false,
            privileged: false,
            install_message: String::new(),
            description: String::new(),
            sending: false,
            update: None,
            release_version: None,
            checking: false,
            update_message: String::new(),
            scan_progress: String::new(),
            page: 0,
            active_end: false,
            mode: prefs.current.mode,
            saved: prefs.clone(),
            prefs,
            clips: vec![],
            index: 0,

            preview: Preview::default(),
            encoders: vec![("libx264".into(), "CPU (libx264)".into())],
            auto: "libx264".into(),
            importing: false,
            generation: 0,
            key_request: 0,
            loading_keys: false,
            busy: false,
            job: None,
            cancel_tx: None,
            cancelling: false,
            progress: 0.,
            status: String::new(),
            notice: None,
            panel: String::new(),
            name: String::new(),
            zoom: 1.,
            timeline_center: None,
            clock_labels: false,
            snap: 0.,
            repeat: false,
            drag: 0,
            hover_time: None,
            drag_origin: None,
            drag_start: 0.,

            dialog_info: String::new(),
            pasted: vec![],
            clipboard: None,
            staging: None,
            #[cfg(feature = "e2e")]
            bench: crate::bench::Bench::new(),
        };
        if !cfg!(any(test, feature = "e2e"))
            && update_due(editor.prefs.update_last_check, unix_time())
        {
            let handle = editor.app.clone();
            editor.runtime.spawn(async move {
                tokio::time::sleep(Duration::from_secs(8)).await;
                handle.send(Event::CheckRelease);
            });
        }
        editor.preview.sound = !cfg!(test);
        let paths = std::env::args_os()
            .skip(1)
            .map(PathBuf::from)
            .collect::<Vec<_>>();
        if !cfg!(test) && !paths.is_empty() {
            editor.load(paths, false)
        }
        editor
    }
    pub fn encoder_info(&mut self) {
        self.panel = "Encoders".into();
        self.dialog_info = "Loading…".into();
        let app = self.app.clone();
        self.runtime.spawn_blocking(move || {
            app.send(Event::Info(
                crate::ffmpeg::get_or_discover_encoder_listing().unwrap_or_else(|e| e),
            ))
        });
    }
    pub fn message(&mut self, text: impl Into<String>) {
        let text = text.into();
        if let Some(sender) = &self.notifications {
            if !self.app.1.input(|i| i.focused)
                && !(text.starts_with("Saved ") && self.prefs.current.action == 2)
            {
                let _ = sender.send(text.clone());
            }
        }
        self.notice = Some((text, Instant::now()));
        let ctx = self.app.1.clone();
        self.runtime.spawn(async move {
            tokio::time::sleep(Duration::from_secs(4)).await;
            ctx.request_repaint()
        });
    }
    pub fn load(&mut self, paths: Vec<PathBuf>, latest: bool) {
        if paths.is_empty() || self.busy {
            return;
        }
        self.preview.stop();
        self.cancel_keys();
        self.notice = None;
        self.panel.clear();
        #[cfg(windows)]
        self.preview.prepare(
            &self.app.1,
            if self.mode == 4 || latest {
                &[]
            } else {
                &paths
            },
        );
        self.generation = media::import(self.app.clone(), paths, latest);
        self.importing = true;
        self.scan_progress = "Reading video…".into();
    }
    pub fn seek(&mut self, t: f64, play: bool) {
        if let Some(c) = self.clips.get(self.index) {
            self.preview
                .request(&self.app.1, c, t, play, !self.prefs.current.mute)
        }
    }
    pub fn toggle(&mut self) {
        if self.preview.playing {
            self.preview.stop()
        } else if let Some(c) = self.clips.get(self.index) {
            let t = self.preview.at;
            self.seek(
                if t < c.start || t >= c.end - 1. / c.fps() {
                    c.start
                } else {
                    t
                },
                true,
            )
        }
    }
    pub fn switch(&mut self, index: usize) {
        self.index = index;
        self.page = index / 2;
        self.zoom = 1.;
        self.timeline_center = None;
        self.preview.reset();
        self.drag = 0;
        self.drag_origin = None;
        self.hover_time = None;
        if let Some(c) = self.clips.get(index) {
            if self.mode != 4 {
                self.seek(c.start, false)
            }
        }
        self.check_keys();
    }
    pub fn change_mode(&mut self, mode: usize) {
        if mode == self.mode || self.busy {
            return;
        }
        let batch = self.mode == 4 || mode == 4;
        self.panel.clear();
        self.mode = mode;
        if mode < 4 {
            self.prefs.current.mode = mode;
        }
        if let Some(c) = self.clips.get_mut(self.index) {
            c.fallback_mb = None
        }
        self.preview.stop();
        self.notice = None;
        if batch {
            self.switch(self.index)
        } else {
            self.check_keys()
        }
    }
    fn cancel_keys(&mut self) {
        if self.loading_keys {
            self.runtime
                .spawn(compression::cancel_lossless_trim_probe(self.key_request));
        }
        self.key_request += 1;
        self.loading_keys = false;
    }
    fn check_keys(&mut self) {
        self.cancel_keys();
        if self.mode != 2 {
            return;
        }
        let Some(c) = self.clips.get_mut(self.index) else {
            return;
        };
        if c.keys.is_some() {
            c.align_to_keyframes();
            return;
        }
        self.loading_keys = true;
        let id = self.key_request;
        let app = self.app.clone();
        let path = c.path.to_string_lossy().into_owned();
        self.runtime.spawn(async move {
            let result = compression::get_lossless_trim_info(app.clone(), path, Some(id)).await;
            app.send(Event::Keys(id, result))
        });
    }
    pub fn ready(&self) -> bool {
        !self.busy
            && !self.importing
            && !self.clips.is_empty()
            && (self.mode != 2 || self.clips[self.index].keys.is_some())
    }
    pub fn request_export(&mut self) {
        if !self.ready() {
            return;
        }
        if self.clips[self.index]
            .copy_offer(&self.prefs.current, self.mode)
            .is_some()
        {
            self.panel = "Keep original quality?".into();
            self.preview.stop();
        } else {
            self.export()
        }
    }
    pub fn retry_available(&self) -> bool {
        self.mode == 4 && self.clips.iter().any(|c| c.phase == "failed")
    }
    pub fn export(&mut self) {
        if !self.ready() {
            return;
        }
        self.preview.stop();
        self.notice = None;
        if self.mode == 2 {
            self.clips[self.index].align_to_keyframes();
        }
        let mut p = self.prefs.current.clone();
        if p.destination == 2 {
            match tempfile::Builder::new().prefix("vidcord-native-").tempdir() {
                Ok(d) => {
                    p.destination = 3;
                    p.folder = d.path().to_owned();
                    self.staging = Some(d)
                }
                Err(e) => {
                    self.message(e.to_string());
                    return;
                }
            }
        }
        let clips = if self.mode == 4 {
            let retry = self.retry_available();
            for c in &mut self.clips {
                if !retry || c.phase != "completed" {
                    c.phase = "Queued".into();
                    c.progress = 0
                }
            }
            self.clips.clone()
        } else {
            vec![self.clips[self.index].clone()]
        };
        let app = self.app.clone();
        let mode = self.mode;
        let auto = self.auto.clone();
        self.busy = true;
        self.progress = 0.;
        self.status = "Preparing…".into();
        let (tx, rx) = tokio::sync::oneshot::channel();
        self.cancel_tx = Some(tx);
        self.job = Some(self.runtime.spawn(async move {
            let result = media::export(app.clone(), clips, mode, p, auto, rx).await;
            app.send(Event::Finished(result));
        }));
    }
    pub fn cancel(&mut self) {
        if !self.busy || self.cancelling {
            return;
        }
        self.cancelling = true;
        self.status = "Cancelling…".into();
        if let Some(tx) = self.cancel_tx.take() {
            let _ = tx.send(());
        }
    }
    fn finish(&mut self, result: Result<Vec<PathBuf>, String>) {
        self.job = None;
        self.cancel_tx = None;
        self.busy = false;
        self.cancelling = false;
        let staging = self.staging.take();
        let paths = match result {
            Ok(v) => v,
            Err(e) => {
                self.message(e);
                return;
            }
        };
        if let Some(staging) = staging.filter(|_| !paths.is_empty()) {
            let batch = self.mode == 4;
            let dialog = rfd::FileDialog::new();
            let dest = if batch {
                dialog
                    .set_title("Choose a folder for the batch outputs")
                    .pick_folder()
            } else {
                dialog
                    .set_file_name(paths[0].file_name().unwrap_or_default().to_string_lossy())
                    .save_file()
            };
            let Some(dest) = dest else {
                self.message("Save cancelled");
                return;
            };
            let app = self.app.clone();
            self.busy = true;
            self.cancelling = true;
            self.status = "Saving…".into();
            self.job = Some(self.runtime.spawn_blocking(move || {
                let mut saved = vec![];
                for src in paths {
                    let Some(name) = src
                        .file_name()
                        .filter(|_| src.parent() == Some(staging.path()))
                    else {
                        app.send(Event::Published(Err("Unexpected staged file".into())));
                        return;
                    };
                    let mut out = if batch { dest.join(name) } else { dest.clone() };
                    let mut n = 1;
                    loop {
                        match media::publish(&src, &out, !batch) {
                            Ok(()) => {
                                saved.push(out);
                                break;
                            }
                            Err(e)
                                if batch
                                    && e.kind() == std::io::ErrorKind::AlreadyExists
                                    && n < 10000 =>
                            {
                                out = dest.join(format!(
                                    "{}-{n}.mp4",
                                    src.file_stem().unwrap().to_string_lossy()
                                ));
                                n += 1
                            }
                            Err(e) => {
                                app.send(Event::Published(Err(format!(
                                    "{} saved. Save failed — {e}",
                                    saved.len()
                                ))));
                                return;
                            }
                        }
                    }
                }
                app.send(Event::Published(Ok(saved)));
            }));
            return;
        }
        if paths.is_empty() {
            self.message("No output produced");
            return;
        }
        let action = self.prefs.current.action;
        if action == 1 || (action == 0 && self.copy_files(&paths).is_err()) {
            let outputs = paths.clone();
            self.runtime
                .spawn_blocking(move || crate::desktop::reveal(&outputs));
        }
        self.message(format!(
            "Saved {}",
            if paths.len() == 1 {
                paths[0]
                    .file_name()
                    .unwrap_or_default()
                    .to_string_lossy()
                    .into_owned()
            } else {
                format!("{} videos", paths.len())
            }
        ));
        if self.retry_available() {
            self.message("Some videos failed. Retry the failed videos below.");
            return;
        }
        if self.prefs.current.close {
            self.app.1.send_viewport_cmd(ViewportCommand::Close)
        }
    }
    fn copy_files(&mut self, paths: &[PathBuf]) -> Result<(), arboard::Error> {
        #[cfg(target_os = "linux")]
        if crate::integration::copy_files(paths).is_ok() {
            return Ok(());
        }
        let mut cb = arboard::Clipboard::new()?;
        cb.set().file_list(paths)?;
        self.clipboard = Some(cb);
        Ok(())
    }
    pub fn paste(&mut self) {
        match arboard::Clipboard::new().and_then(|mut cb| cb.get().file_list()) {
            Ok(paths) => self.load(paths, false),
            Err(_) => {
                let app = self.app.clone();
                let generation = self.generation;
                self.runtime.spawn_blocking(move || {
                    app.send(Event::Pasted(generation, crate::desktop::pasted_video()))
                });
            }
        }
    }
    pub fn snapshot(&mut self, copy: bool) {
        let Some(c) = self.clips.get(self.index).cloned() else {
            return;
        };
        let out = if copy {
            None
        } else {
            let Some(path) = rfd::FileDialog::new()
                .set_file_name("frame.png")
                .save_file()
            else {
                return;
            };
            Some(path)
        };
        let app = self.app.clone();
        let at = self.preview.at;
        self.runtime.spawn_blocking(move || {
            let capture = || -> Result<String, String> {
                let bytes = crate::preview::snapshot(&c, at)?;
                if let Some(path) = out {
                    std::fs::write(path, bytes).map_err(|e| e.to_string())?;
                    Ok("Saved frame".into())
                } else {
                    let img = image::load_from_memory(&bytes)
                        .map_err(|e| e.to_string())?
                        .into_rgba8();
                    let mut cb = arboard::Clipboard::new().map_err(|e| e.to_string())?;
                    cb.set_image(arboard::ImageData {
                        width: img.width() as usize,
                        height: img.height() as usize,
                        bytes: img.into_raw().into(),
                    })
                    .map_err(|e| e.to_string())?;
                    Ok("Copied frame".into())
                }
            };
            app.send(Event::Snapshot(capture()))
        });
    }
    pub fn autosave(&mut self) {
        if let Some(tx) = &self.save_tx {
            if self.saved != self.prefs {
                self.saved = self.prefs.clone();
                let _ = tx.send(self.saved.clone());
            }
        }
    }
    pub fn tick(&mut self) {
        while let Ok(event) = self.rx.try_recv() {
            match event {
                Event::Installed(result) => {
                    self.installing = false;
                    self.privileged = result.status == "requires_privileged";
                    self.install_message = result.message;
                    if let Some(hint) = result.hint_command {
                        self.install_message.push_str(&format!("\n{hint}"))
                    }
                    if matches!(result.status.as_str(), "installed" | "already_available") {
                        let app = self.app.clone();
                        self.runtime.spawn_blocking(move || discover(app));
                    }
                }
                Event::Sent(result) => {
                    self.sending = false;
                    match result {
                        Ok(()) => {
                            self.description.clear();
                            if self.panel == "Feedback" {
                                self.panel.clear()
                            }
                            self.message("Report sent")
                        }
                        Err(e) => self.message(e),
                    }
                }
                Event::CheckRelease => {
                    if update_due(self.prefs.update_last_check, unix_time()) {
                        self.query_release();
                    }
                }
                Event::Update(result) => {
                    self.checking = false;
                    self.prefs.update_last_check = unix_time();
                    self.release_version = None;
                    self.update = None;
                    self.update_message = match result {
                        Ok(v) if v["update_available"] == true => {
                            self.release_version = v["latest_version"].as_str().map(str::to_owned);
                            if self.release_version != self.prefs.update_dismissed_version
                                && self.panel.is_empty()
                                && !self.busy
                                && !self.importing
                            {
                                self.panel = "Updates".into();
                            }
                            if v["installer_available"] == true {
                                self.update = v["latest_version"].as_str().map(str::to_owned)
                            }
                            format!(
                                "Official desktop release {} is available.",
                                v["latest_version"].as_str().unwrap_or_default()
                            )
                        }
                        Ok(v) if v["updates_managed_by_package_manager"] == true => {
                            "Use your package manager to update vidcord.".into()
                        }
                        Ok(_) => "No newer official release is available.".into(),
                        Err(e) => e,
                    }
                }
                Event::Setup => self.panel = "FFmpeg setup".into(),
                Event::Pasted(id, result) if id == self.generation && !self.busy => match result {
                    Ok(file) => {
                        self.load(vec![file.path().to_owned()], false);
                        self.pasted.push(file)
                    }
                    Err(e) => self.message(e),
                },
                Event::Open(paths) => {
                    crate::desktop::focus(&self.app.1);
                    self.pending_open.extend(paths)
                }
                Event::Scan(id, text) if id == self.generation => self.scan_progress = text,
                Event::Snapshot(result) => {
                    if self.prefs.current.close
                        && result.as_deref() == Ok("Saved frame")
                        && !self.busy
                    {
                        self.app.1.send_viewport_cmd(ViewportCommand::Close)
                    }
                    self.message(result.unwrap_or_else(|e| e))
                }
                Event::Encoders(items, auto) => {
                    self.encoders = items;
                    self.auto = auto
                }
                Event::Imported(id, items, msg) if id == self.generation => {
                    self.importing = false;
                    if !items.is_empty() {
                        if self.mode != 4 {
                            self.clips.clear()
                        }
                        for (path, data) in items {
                            if !self.clips.iter().any(|c| c.path == path) {
                                let mut c = Clip::new(path, data);
                                c.pasted = self.pasted.iter().any(|f| f.path() == c.path);
                                self.clips.push(c)
                            }
                        }
                        if self.clips.len() > 1 {
                            self.mode = 4
                        }
                        self.switch(0);
                    }
                    self.pasted
                        .retain(|f| self.clips.iter().any(|c| c.path == f.path()));
                    #[cfg(windows)]
                    self.preview.prepare(&self.app.1, &[]);
                    if !msg.is_empty() {
                        self.message(msg)
                    }
                }
                Event::Keys(id, result) if id == self.key_request => {
                    self.loading_keys = false;
                    match result {
                        Ok(keys) => {
                            let c = &mut self.clips[self.index];
                            c.keys = Some(keys);
                            c.align_to_keyframes()
                        }
                        Err(e) => self.message(e),
                    }
                }
                Event::Progress(p) => {
                    if let Some(c) = p["item_id"]
                        .as_u64()
                        .and_then(|id| self.clips.get_mut(id as usize))
                    {
                        c.progress = p["item_percent"].as_u64().unwrap_or_default();
                        c.phase = p["phase"].as_str().unwrap_or("encoding").into();
                    }
                    self.progress = p["percent"].as_f64().unwrap_or_default() as f32;
                    if !self.cancelling {
                        self.status = format!(
                            "{}   {}",
                            p["status"].as_str().unwrap_or_default(),
                            p["eta"].as_str().unwrap_or_default()
                        )
                    }
                }
                Event::Published(result) | Event::Finished(result) => self.finish(result),
                Event::Message(text) => self.message(text),
                Event::Info(info) => self.dialog_info = info,
                _ => {}
            }
        }
        if let Some(c) = self.clips.get(self.index) {
            let was = self.preview.playing;
            self.preview.poll(&self.app.1, c);
            if was && !self.preview.playing && self.repeat && !self.preview.error {
                self.seek(c.start, true)
            }
        }
        if !self.busy && !self.importing && !self.pending_open.is_empty() {
            let paths = std::mem::take(&mut self.pending_open);
            self.load(paths, false)
        }
        let progress = self.busy.then_some(self.progress as u64);
        if self.task_progress != progress {
            crate::desktop::progress(progress);
            self.task_progress = progress;
        }
        #[cfg(feature = "e2e")]
        if let Some(mut bench) = self.bench.take() {
            bench.tick(self);
            self.bench = Some(bench)
        }
    }
}
impl Drop for Editor {
    fn drop(&mut self) {
        self.preview.stop();
        if self.busy {
            self.cancel();
            if let Some(job) = self.job.take() {
                let _ = self.runtime.block_on(job);
            }
        }
        self.autosave();
        self.save_tx.take();
        if let Some(handle) = self.save_thread.take() {
            let _ = handle.join();
        }
        crate::log::flush_log();
    }
}
