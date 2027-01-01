use crate::{
    compression,
    events::{AppHandle, ClipboardInput, Event, Snapshot},
    media::{self, Clip, Profile},
    preview::Preview,
};
use egui::{Context, ViewportCommand};
use serde::{Deserialize, Serialize};
use std::{
    collections::{BTreeMap, VecDeque},
    path::PathBuf,
    sync::{
        mpsc::{self, Receiver},
        Arc,
    },
    time::{Duration, Instant},
};

#[derive(Default, PartialEq, Serialize, Deserialize, Clone)]
pub struct Preferences {
    #[serde(default)]
    pub update_last_check: u64,
    #[serde(default)]
    pub update_dismissed_version: Option<String>,
    #[serde(default)]
    pub manual_directory: Option<PathBuf>,
    pub current: Profile,
    pub presets: BTreeMap<String, Profile>,
}
impl Preferences {
    #[cfg(windows)]
    pub fn manual_directory() -> Option<PathBuf> {
        Self::load().0.manual_directory
    }
    fn path() -> Option<PathBuf> {
        if cfg!(any(test, feature = "e2e")) {
            return None;
        }
        Some(dirs::config_dir()?.join("vidcord-native/settings.json"))
    }
    // Keep write permission separate from serializable preferences. Changing a
    // preset or checking for updates must never re-enable a failed load.
    fn load() -> (Self, bool) {
        Self::path().map_or_else(|| (Self::default(), false), |path| Self::load_from(&path))
    }
    fn load_from(path: &std::path::Path) -> (Self, bool) {
        let bytes = match std::fs::read(path) {
            Ok(bytes) => bytes,
            Err(error)
                if error.kind() == std::io::ErrorKind::NotFound
                    && path
                        .symlink_metadata()
                        .is_err_and(|e| e.kind() == std::io::ErrorKind::NotFound) =>
            {
                return (Self::migrate_legacy(), true)
            }
            Err(error) => {
                crate::log::vidcord_log(&format!(
                    "Preferences: could not read the native settings file: {error}"
                ));
                return (Self::default(), false);
            }
        };
        let backup = || crate::settings::backup_settings_file(path).is_ok();
        if let Ok(mut preferences) = serde_json::from_slice::<Self>(&bytes) {
            let dropped = preferences.drop_invalid_profiles();
            if !dropped.is_empty() {
                crate::log::vidcord_log(&format!(
                    "Preferences: dropped invalid profile(s): {}",
                    dropped.join(", ")
                ));
                return (preferences, backup());
            }
            return (preferences, true);
        }
        if let Ok(raw) = serde_json::from_slice::<serde_json::Value>(&bytes) {
            if let Some((mut preferences, mut dropped)) = Self::salvage(&raw) {
                dropped.extend(preferences.drop_invalid_profiles());
                if !dropped.is_empty() {
                    crate::log::vidcord_log(&format!(
                        "Preferences: dropped invalid settings field(s): {}",
                        dropped.join(", ")
                    ));
                    return (preferences, backup());
                }
                return (preferences, true);
            }
        }
        // The file cannot be recovered field-by-field. Log the fact (never
        // the contents), keep a backup copy before a later save overwrites
        // it, and fall back to the 7.9 migration instead of a silent reset.
        crate::log::vidcord_log(
            "Preferences: could not parse the native settings file; falling back to the 7.9 settings",
        );
        (Self::migrate_legacy(), backup())
    }
    fn migrate_legacy() -> Self {
        let v = crate::settings::SettingsManager::load();
        if v.as_object().is_some_and(|settings| !settings.is_empty()) {
            return Self::migrate(&v);
        }
        Self::default()
    }
    /// Drop profiles that fail `Profile::valid()` instead of discarding the
    /// whole file: invalid presets are removed and an invalid current
    /// profile is replaced with the default. Returns what was dropped, by
    /// name, for the log.
    fn drop_invalid_profiles(&mut self) -> Vec<String> {
        let mut dropped = Vec::new();
        if !self.current.valid() {
            self.current = Profile::default();
            dropped.push("current profile".to_string());
        }
        let invalid: Vec<String> = self
            .presets
            .iter()
            .filter(|(_, profile)| !profile.valid())
            .map(|(name, _)| name.clone())
            .collect();
        for name in &invalid {
            self.presets.remove(name);
        }
        dropped.extend(invalid.into_iter().map(|name| format!("preset \"{name}\"")));
        dropped
    }
    /// Field-by-field salvage for a settings file whose JSON is valid but
    /// where one or more fields have the wrong type, mirroring the legacy
    /// loader in `settings.rs`: keep every field that parses on its own and
    /// report the names (never the contents) of the ones dropped. The
    /// `presets` map is salvaged per entry before the whole field is given
    /// up on.
    fn salvage(raw: &serde_json::Value) -> Option<(Self, Vec<String>)> {
        let object = raw.as_object()?;
        let mut kept = serde_json::to_value(Self::default())
            .ok()?
            .as_object()?
            .clone();
        let mut dropped = Vec::new();
        for (key, value) in object {
            let mut trial = kept.clone();
            trial.insert(key.clone(), value.clone());
            if serde_json::from_value::<Self>(serde_json::Value::Object(trial.clone())).is_ok() {
                kept = trial;
                continue;
            }
            let salvaged = match key.as_str() {
                "presets" => Self::salvage_presets(value),
                _ => None,
            };
            match salvaged {
                Some((filtered, dropped_count)) => {
                    kept.insert(key.clone(), filtered);
                    if dropped_count > 0 {
                        dropped.push(format!("{key} ({dropped_count} invalid record(s))"));
                    }
                }
                None => dropped.push(key.clone()),
            }
        }
        let preferences = serde_json::from_value::<Self>(serde_json::Value::Object(kept)).ok()?;
        Some((preferences, dropped))
    }
    fn salvage_presets(value: &serde_json::Value) -> Option<(serde_json::Value, usize)> {
        let object = value.as_object()?;
        let mut kept = serde_json::Map::new();
        let mut dropped = 0usize;
        for (name, profile) in object {
            if serde_json::from_value::<Profile>(profile.clone()).is_ok() {
                kept.insert(name.clone(), profile.clone());
            } else {
                dropped += 1;
            }
        }
        if kept.is_empty() && dropped > 0 {
            return None;
        }
        Some((serde_json::Value::Object(kept), dropped))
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
#[test]
fn salvage_keeps_valid_fields_and_drops_bad_ones() {
    let raw = serde_json::json!({
        "update_last_check": 42,
        "current": "not a profile",
        "presets": {
            "good": Profile::default(),
            "bad": { "crop": "wide" },
        },
    });
    let (preferences, dropped) = Preferences::salvage(&raw).expect("salvage should succeed");
    assert_eq!(preferences.update_last_check, 42);
    assert!(preferences.current == Profile::default());
    assert!(preferences.presets.contains_key("good"));
    assert!(!preferences.presets.contains_key("bad"));
    assert!(dropped.iter().any(|d| d == "current"));
    assert!(dropped.iter().any(|d| d.starts_with("presets")));
}
#[test]
fn invalid_profiles_are_dropped_not_the_whole_file() {
    let bad = Profile {
        crop: 99,
        ..Profile::default()
    };
    let mut preferences = Preferences {
        current: bad.clone(),
        presets: [
            ("bad".to_string(), bad),
            ("good".to_string(), Profile::default()),
        ]
        .into_iter()
        .collect(),
        ..Default::default()
    };
    let dropped = preferences.drop_invalid_profiles();
    assert!(preferences.current == Profile::default());
    assert!(preferences.presets.contains_key("good"));
    assert_eq!(preferences.presets.len(), 1);
    assert_eq!(dropped.len(), 2);
}
#[derive(Clone, Copy, PartialEq)]
pub enum TimelineDrag {
    Playhead,
    Start,
    End,
    Range(f64),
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
    pub failed_report: Option<crate::feedback::BugReport>,
    pub update: Option<String>,
    pub release_version: Option<String>,
    pub checking: bool,
    pub update_message: String,
    pub scan_progress: String,
    pub resume_seek: bool,
    pub active_end: bool,
    pub prefs: Preferences,
    preferences_writable: bool,
    saved: Arc<Preferences>,
    save_thread: Option<std::thread::JoinHandle<()>>,
    save_tx: Option<mpsc::Sender<Arc<Preferences>>>,
    pub clips: Vec<Clip>,
    pub index: usize,
    pub mode: usize,
    pub preview: Preview,
    pub encoders: Vec<(String, String)>,
    pub auto: String,
    webp_available: Option<bool>,
    pub importing: bool,
    generation: u64,
    paste_request: u64,
    pub(crate) key_request: u64,
    pub loading_keys: bool,
    pub busy: bool,
    pub capturing: bool,
    job: Option<tokio::task::JoinHandle<()>>,
    cancel_tx: Option<tokio::sync::oneshot::Sender<()>>,
    pub cancelling: bool,
    pub progress: f32,
    pub status: String,
    pub notices: Vec<(String, Instant)>,
    pub panel: String,
    pub name: String,
    pub zoom: f64,
    pub timeline_center: Option<f64>,
    pub clock_labels: bool,
    pub snap: f64,
    pub repeat: bool,
    pub drag: TimelineDrag,
    pub invalid_times: [Option<(f64, String)>; 2],
    pub hover_time: Option<f64>,
    pub drag_origin: Option<(f64, f64)>,
    pub drag_start: f64,

    pub encoder_rows: Option<Vec<(String, String)>>,
    encoder_request: u64,
    pub encoder_query: String,
    pub all_encoders: bool,
    pasted: Vec<tempfile::NamedTempFile>,
    pub clipboard: Option<arboard::Clipboard>,
    pending_rows: VecDeque<usize>,
    sizes: Option<(u64, u64)>,
    pub staging: Option<tempfile::TempDir>,
    #[cfg(feature = "e2e")]
    pub bench: Option<crate::bench::Bench>,
}
fn discover(handle: AppHandle) {
    let result = crate::encoders::discover_tools();
    let auto = result
        .encoders
        .iter()
        .find(|(k, _)| k.starts_with("h264_") && result.auto_selectable.contains(k))
        .map(|x| x.0.clone())
        .unwrap_or("libx264".into());
    handle.send(Event::Encoders(
        result.encoders,
        auto,
        result.ffmpeg_missing,
        if result.ffmpeg_missing {
            Some(false)
        } else {
            crate::ffmpeg::supports_video_encoder("libwebp_anim").ok()
        },
    ));
    // Share the cached FFmpeg listing between Advanced and the encoder browser.
    let rows = if result.ffmpeg_missing {
        Vec::new()
    } else {
        crate::ffmpeg::get_or_discover_encoder_listing()
            .unwrap_or_default()
            .lines()
            .filter_map(crate::ui::encoder_row)
            .map(|(name, description)| (name.to_owned(), description.to_owned()))
            .collect()
    };
    handle.send(Event::Info(0, rows));
}
impl Editor {
    #[cfg(any(test, feature = "glow"))]
    pub fn new(ctx: Context) -> Self {
        let editor = Self::start(ctx);
        editor.attach(crate::ui::load_fonts());
        editor
    }

    pub(crate) fn start(ctx: Context) -> Self {
        let (tx, rx) = mpsc::channel();
        let app = AppHandle(tx, ctx);
        // Start CLI import before runtime and preference setup. Events stay
        // queued until the editor owns the generation and the window is ready.
        let paths = crate::desktop::launch_paths();
        let importing = !cfg!(test) && !paths.is_empty();
        #[allow(unused_mut)]
        let mut preview = Preview::default();
        let generation = if importing {
            #[cfg(windows)]
            preview.prepare(&app.1, &paths, true);
            media::import(app.clone(), paths, false, true)
        } else {
            0
        };
        let runtime = tokio::runtime::Builder::new_multi_thread()
            .worker_threads(2)
            .enable_all()
            .build()
            .unwrap();

        if let Some(instance) = crate::INSTANCE.lock().unwrap().take() {
            instance.listen(app.clone());
        }
        let (prefs, preferences_writable) = Preferences::load();
        // Package managers cannot clean per-user caches from a system install.
        // Run only during migration, outside the first-frame path.
        #[cfg(unix)]
        if Preferences::path().is_some_and(|p| matches!(p.try_exists(), Ok(false))) {
            runtime.spawn_blocking(crate::legacy_webview::retire);
        }
        let mut editor = Self {
            save_tx: None,
            save_thread: None,
            app,
            rx,
            runtime,
            notifications: None,
            pending_open: vec![],
            task_progress: None,
            installing: false,
            privileged: false,
            install_message: String::new(),
            description: String::new(),
            sending: false,
            failed_report: None,
            update: None,
            release_version: None,
            checking: false,
            update_message: String::new(),
            scan_progress: String::new(),
            resume_seek: false,
            active_end: false,
            mode: prefs.current.mode,
            preferences_writable,
            saved: Arc::new(prefs.clone()),
            prefs,
            clips: vec![],
            index: 0,

            preview,
            encoders: vec![("libx264".into(), "CPU (libx264)".into())],
            auto: "libx264".into(),
            webp_available: None,
            importing,
            generation,
            paste_request: 0,
            key_request: 0,
            loading_keys: false,
            busy: false,
            capturing: false,
            job: None,
            cancel_tx: None,
            cancelling: false,
            progress: 0.,
            status: String::new(),
            notices: Vec::new(),
            panel: String::new(),
            name: String::new(),
            zoom: 1.,
            timeline_center: None,
            clock_labels: false,
            snap: 0.,
            repeat: false,
            drag: TimelineDrag::Playhead,
            invalid_times: [None, None],
            hover_time: None,
            drag_origin: None,
            drag_start: 0.,

            encoder_rows: None,
            encoder_request: 0,
            encoder_query: String::new(),
            all_encoders: false,
            pasted: vec![],
            clipboard: None,
            pending_rows: VecDeque::new(),
            sizes: None,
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
        if !preferences_writable && Preferences::path().is_some() {
            editor.message(
                "Could not read or back up settings. Changes will not be saved this session.",
            );
        }
        editor.preview.sound = !cfg!(test);
        if importing {
            editor.scan_progress = "Reading video…".into();
        }
        // Overlap validation with empty launches. On Open With, give the
        // metadata probe and first frame a head start on CPU and disk.
        // Tests supply their own capabilities or explicitly request discovery.
        // A late host probe would overwrite the fixture during a draw.
        if !cfg!(test) && !editor.importing {
            editor.discover_in_background();
        }
        editor
    }
    pub(crate) fn discover_in_background(&self) {
        let handle = self.app.clone();
        self.runtime.spawn_blocking(move || discover(handle));
    }
    pub(crate) fn attach(&self, fonts: egui::FontDefinitions) {
        // Finder delivers Apple events to thread-local state on the main thread.
        #[cfg(target_os = "macos")]
        if !cfg!(test) {
            crate::macos::attach(self.app.clone())
        }
        crate::ui::setup(&self.app.1, fonts);
        if self.importing {
            self.discover_in_background();
        }
    }
    pub fn check_tools(&mut self, folder: Option<PathBuf>) {
        if self.installing || self.busy || self.importing {
            return;
        }
        self.installing = true;
        self.install_message = "Checking FFmpeg and FFprobe…".into();
        let app = self.app.clone();
        self.runtime.spawn_blocking(move || {
            #[cfg(windows)]
            let folder = match folder
                .as_deref()
                .map(crate::encoders::select_tools)
                .transpose()
            {
                Ok(bin) => bin,
                Err(e) => {
                    app.send(Event::ToolsChecked(Err(e)));
                    return;
                }
            };
            let result = if crate::encoders::ffmpeg_available_fresh() {
                Ok(folder)
            } else {
                Err(
                    "FFmpeg and FFprobe are both required. Check the installation and try again."
                        .into(),
                )
            };
            app.send(Event::ToolsChecked(result));
        });
    }
    pub fn encoder_info(&mut self) {
        self.panel = "Encoders".into();
        self.encoder_query.clear();
        self.all_encoders = false;
        self.load_encoder_rows();
    }
    pub fn load_encoder_rows(&mut self) {
        self.encoder_request += 1;
        let request = self.encoder_request;
        let app = self.app.clone();
        self.runtime.spawn_blocking(move || {
            app.send(Event::Info(
                request,
                crate::ffmpeg::get_or_discover_encoder_listing()
                    .unwrap_or_default()
                    .lines()
                    .filter_map(crate::ui::encoder_row)
                    .map(|(name, description)| (name.to_owned(), description.to_owned()))
                    .collect(),
            ))
        });
    }
    pub fn message(&mut self, text: impl Into<String>) {
        let text = text.into();
        if !cfg!(any(test, feature = "e2e"))
            && !self.app.1.input(|i| i.focused)
            && !(text.starts_with("Saved ") && self.prefs.current.action == 2)
        {
            let sender = self
                .notifications
                .get_or_insert_with(|| crate::desktop::notifications(self.app.1.clone()));
            let _ = sender.send(text.clone());
        }
        if self.notices.len() == 5 {
            self.notices.remove(0);
        }
        self.notices.push((text, Instant::now()));
        self.app.1.request_repaint();
    }
    pub fn load(&mut self, paths: Vec<PathBuf>, latest: bool) {
        if paths.is_empty() || self.busy {
            return;
        }
        self.preview.stop();
        self.cancel_keys();
        self.notices.clear();
        self.panel.clear();
        #[cfg(windows)]
        self.preview.prepare(
            &self.app.1,
            if self.mode == 4 || latest {
                &[]
            } else {
                &paths
            },
            false,
        );
        self.paste_request += 1;
        self.generation = media::import(self.app.clone(), paths, latest, self.mode != 4);
        self.importing = true;
        self.scan_progress = "Reading video…".into();
    }
    pub fn audible_track(&self) -> Option<usize> {
        if self.prefs.current.mute || !self.preview.sound {
            return None;
        }
        self.clips.get(self.index)?.preview_track(self.mode)
    }
    pub fn seek(&mut self, t: f64, play: bool) {
        self.preview.track = self.audible_track();
        if let Some(c) = self.clips.get(self.index) {
            self.preview
                .request(&self.app.1, c, t, play, self.preview.track.is_some())
        }
    }
    pub fn toggle(&mut self) {
        let Some(c) = self.clips.get(self.index) else {
            return;
        };
        if self.preview.playing {
            self.preview.pause(&self.app.1, c.end);
        } else {
            let t = self.preview.at;
            if t < c.start || t >= c.end - 1. / c.fps() {
                self.seek(c.start, true);
            } else if !self
                .preview
                .resume(&self.app.1, c.end, self.audible_track())
            {
                self.seek(t, true);
            }
        }
    }
    pub fn switch(&mut self, index: usize) {
        self.switch_with_preview(index, None)
    }
    fn switch_with_preview(
        &mut self,
        index: usize,
        prepared: Option<crate::preview::OpeningFrame>,
    ) {
        self.index = index;
        self.resume_seek = false;
        self.zoom = 1.;
        self.timeline_center = None;
        self.preview.reset();
        self.drag = TimelineDrag::Playhead;
        self.active_end = false;
        self.invalid_times = [None, None];
        self.drag_origin = None;
        self.hover_time = None;
        if self.mode != 4 {
            if let Some(c) = self.clips.get(index) {
                self.preview.track = self.audible_track();
                self.preview.open(&self.app.1, c, prepared);
            }
        }
        self.check_keys();
    }
    pub fn leave_batch(&mut self) {
        self.mode = self.prefs.current.mode;
        self.switch(0);
    }
    pub fn change_mode(&mut self, mode: usize) {
        if mode == self.mode || self.busy {
            return;
        }
        let batch = self.mode == 4 || mode == 4;
        self.panel.clear();
        self.resume_seek = false;
        self.invalid_times = [None, None];
        self.mode = mode;
        if mode < 4 {
            self.prefs.current.mode = mode;
        }
        if let Some(c) = self.clips.get_mut(self.index) {
            c.fallback_mb = None
        }
        self.preview.stop();
        self.notices.clear();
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
            && !self.capturing
            && !self.importing
            && !self.clips.is_empty()
            && (self.mode != 2 || self.clips[self.index].keys.is_some())
    }
    pub fn needs_webp_setup(&self) -> bool {
        self.mode == 3 && self.prefs.current.format == 1 && self.webp_available == Some(false)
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
        self.mode == 4 && self.clips.iter().any(Clip::retryable)
    }
    pub fn export(&mut self) {
        self.start_export(media::BatchSelection::All)
    }
    pub fn start_export(&mut self, selection: media::BatchSelection) {
        if !self.ready() {
            return;
        }
        if self.needs_webp_setup() {
            self.preview.stop();
            self.panel = "FFmpeg setup".into();
            return;
        }
        self.preview.stop();
        self.notices.clear();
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
            let selected = media::select_batch(&mut self.clips, selection);
            if selected.is_empty() {
                self.staging = None;
                return;
            }
            self.pending_rows = selected.iter().map(|(id, _)| *id).collect();
            selected
        } else {
            vec![(self.index, self.clips[self.index].clone())]
        };
        self.sizes = None;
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
    fn discard_pending(&mut self, message: &str) {
        let phase = if message == "Cancelled" || message == "Save cancelled" {
            "cancelled"
        } else {
            "failed"
        };
        for id in self.pending_rows.drain(..) {
            self.clips[id].set_result(phase, message);
        }
    }
    fn finish(&mut self, result: Result<Vec<PathBuf>, String>, close_requested: &mut bool) {
        self.job = None;
        self.cancel_tx = None;
        self.busy = false;
        self.cancelling = false;
        let staging = self.staging.take();
        let paths = match result {
            Ok(v) => v,
            Err(e) => {
                self.discard_pending(&e);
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
                self.discard_pending("Save cancelled");
                self.message("Save cancelled");
                return;
            };
            let app = self.app.clone();
            self.busy = true;
            self.cancelling = true;
            self.status = "Saving…".into();
            let rows = self.pending_rows.clone();
            let original = (!batch).then(|| self.clips[self.index].path.clone());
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
                        match media::publish(&src, &out, original.as_deref()) {
                            Ok(()) => {
                                if let Some(&id) = rows.get(saved.len()) {
                                    app.send(Event::SavedRow(id));
                                }
                                let _ = std::fs::remove_file(&src);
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
                                let recovery = staging.keep();
                                app.send(Event::Published(Err(format!(
                                    "{} saved. Save failed — {e}. Recover remaining files in {}",
                                    saved.len(),
                                    recovery.display()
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
        self.complete_files(&paths, self.prefs.current.action);
        let summary = self
            .sizes
            .take()
            .map(|(input, output)| media::size_summary(input, output))
            .unwrap_or_default();
        self.message(format!(
            "Saved {}{summary}",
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
            self.message("Some videos were not saved. Retry them in the queue.");
            return;
        }
        if self.prefs.current.close
            && (self.mode != 4 || self.clips.iter().all(|c| c.phase == "completed"))
        {
            *close_requested = true
        }
    }
    fn complete_files(&mut self, paths: &[PathBuf], action: usize) {
        if action == 1 || (action == 0 && self.copy_files(paths).is_err()) {
            let outputs = paths.to_vec();
            self.runtime
                .spawn_blocking(move || crate::desktop::reveal(&outputs));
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
        // File lists can require a synchronous round trip to another app.
        // A subsequent paste or file open supersedes this request.
        self.paste_request += 1;
        let id = self.paste_request;
        let app = self.app.clone();
        self.runtime.spawn_blocking(move || {
            let input = match arboard::Clipboard::new().and_then(|mut cb| cb.get().file_list()) {
                Ok(paths) => Ok(ClipboardInput::Files(paths)),
                Err(_) => crate::desktop::pasted_video().map(ClipboardInput::Video),
            };
            app.send(Event::Pasted(id, input));
        });
    }
    pub fn snapshot(&mut self, copy: bool) {
        if self.capturing || self.busy || self.importing {
            return;
        }
        let Some(c) = self.clips.get(self.index).cloned() else {
            return;
        };
        let profile = self.prefs.current.clone();
        let crop = c.crop(&profile, self.mode);
        let out = if copy || profile.destination != 2 {
            None
        } else {
            let Some(path) = rfd::FileDialog::new()
                .add_filter("PNG image", &["png"])
                .set_file_name(format!(
                    "{}-snapshot.png",
                    c.path.file_stem().unwrap_or_default().to_string_lossy()
                ))
                .save_file()
            else {
                return;
            };
            Some(path)
        };
        let app = self.app.clone();
        let at = self.preview.capture_time(&c);
        let generation = self.generation;
        self.capturing = true;
        self.runtime.spawn_blocking(move || {
            let capture = || -> Result<Snapshot, String> {
                let bytes = crate::preview::snapshot(&c, at, crop, copy)?;
                if !copy {
                    let path = media::save_snapshot(&c, &profile, out, &bytes)
                        .map_err(|e| e.to_string())?;
                    Ok(Snapshot::Saved {
                        path,
                        action: profile.action,
                        close: profile.close,
                    })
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
                    Ok(Snapshot::Copied(cb))
                }
            };
            app.send(Event::Snapshot(generation, capture()))
        });
    }
    pub fn autosave(&mut self) {
        if !self.preferences_writable || *self.saved == self.prefs {
            return;
        }
        // Share the snapshot with the writer and start it only on the first edit.
        let tx = self.save_tx.get_or_insert_with(|| {
            let (tx, save_rx) = mpsc::channel::<Arc<Preferences>>();
            self.save_thread = Some(std::thread::spawn(move || {
                while let Ok(mut latest) = save_rx.recv() {
                    while let Ok(next) = save_rx.recv_timeout(Duration::from_millis(350)) {
                        latest = next
                    }
                    if let Err(e) = latest.save() {
                        crate::log::vidcord_log(&format!("Settings save failed: {e}"))
                    }
                }
            }));
            tx
        });
        self.saved = Arc::new(self.prefs.clone());
        let _ = tx.send(self.saved.clone());
    }
    pub fn tick(&mut self) {
        let mut close_requested = false;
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
                Event::Sent(result, failed) => {
                    self.failed_report = failed;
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
                Event::ToolsChecked(result) => {
                    self.installing = false;
                    match result {
                        Err(e) => self.install_message = e,
                        Ok(folder) => {
                            if folder.is_some() {
                                self.prefs.manual_directory = folder;
                            }
                            self.install_message = "Checking available encoders…".into();
                            let app = self.app.clone();
                            self.runtime.spawn_blocking(move || discover(app));
                        }
                    }
                }
                Event::Pasted(id, result) if id == self.paste_request && !self.busy => match result
                {
                    Ok(ClipboardInput::Files(paths)) => self.load(paths, false),
                    Ok(ClipboardInput::Video(file)) => {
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
                Event::Snapshot(generation, result) => {
                    self.capturing = false;
                    if generation != self.generation || !self.pending_open.is_empty() {
                        continue;
                    }
                    match result {
                        Ok(Snapshot::Copied(cb)) => {
                            self.clipboard = Some(cb);
                            self.message("Copied frame")
                        }
                        Ok(Snapshot::Saved {
                            path,
                            action,
                            close,
                        }) => {
                            self.complete_files(std::slice::from_ref(&path), action);
                            self.message(format!(
                                "Saved frame {}",
                                path.file_name().unwrap_or_default().to_string_lossy()
                            ));
                            if close && !self.busy {
                                close_requested = true
                            }
                        }
                        Err(e) => self.message(e),
                    }
                }
                Event::Encoders(items, auto, missing, webp) => {
                    self.webp_available = webp;
                    if self.panel == "FFmpeg setup" && !missing && !self.installing {
                        self.install_message = match webp {
                            Some(false) => "FFmpeg and FFprobe detected. Animated WebP is unavailable.",
                            Some(true) => "FFmpeg and FFprobe are ready, including animated WebP.",
                            None => "FFmpeg and FFprobe detected. Could not check animated WebP support.",
                        }.into();
                    }
                    #[cfg(windows)]
                    if !cfg!(test)
                        && !missing
                        && !self.importing
                        && self.clips.is_empty()
                        && self.mode != 4
                    {
                        self.preview.standby(&self.app.1);
                    }
                    if missing {
                        self.panel = "FFmpeg setup".into();
                    }
                    self.encoder_request += 1;
                    self.encoder_rows = None;
                    if self.panel == "Encoders" {
                        self.load_encoder_rows();
                    }
                    self.encoders = items;
                    self.auto = auto
                }
                Event::Imported(id, mut items, msg, preview) if id == self.generation => {
                    self.importing = false;
                    if !items.is_empty() {
                        if self.mode != 4 {
                            self.clips.clear()
                        }
                        // The import worker already deduplicates each scan. Only
                        // compare new paths with the pre-existing batch.
                        if !self.clips.is_empty() {
                            let existing: std::collections::HashSet<_> =
                                self.clips.iter().map(|c| c.path.as_path()).collect();
                            items.retain(|(path, _)| !existing.contains(path.as_path()));
                        }
                        self.clips.reserve(items.len());
                        for (path, data) in items {
                            let mut c = Clip::new(path, data);
                            c.pasted = self.pasted.iter().any(|f| f.path() == c.path);
                            self.clips.push(c)
                        }
                        if self.clips.len() > 1 {
                            self.mode = 4
                        }
                        self.switch_with_preview(0, preview);
                        #[cfg(all(feature = "e2e", target_os = "macos"))]
                        if let Some(mode) = std::env::var("VIDCORD_CAPTURE_MODE")
                            .ok()
                            .and_then(|v| v.parse::<usize>().ok())
                            .filter(|&mode| mode < 4 && self.clips.len() == 1)
                        {
                            self.change_mode(mode);
                            self.clips[0].trim(4., 20., false);
                            self.seek(9., false);
                        }
                    } else if self.mode == 2
                        && self
                            .clips
                            .get(self.index)
                            .is_some_and(|clip| clip.keys.is_none())
                    {
                        self.check_keys();
                    }
                    self.pasted
                        .retain(|f| self.clips.iter().any(|c| c.path == f.path()));
                    #[cfg(windows)]
                    self.preview.prepare(&self.app.1, &[], false);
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
                Event::Sizes(input, output) => self.sizes = Some((input, output)),
                Event::BatchDone(payload) => {
                    // Results are in the same order as the returned output paths.
                    self.pending_rows.clear();
                    for row in payload {
                        let c = &mut self.clips[row.id];
                        c.batch_result(row.success, row.cancelled, row.message);
                        if row.success && self.staging.is_some() {
                            c.phase = "Saving".into();
                            self.pending_rows.push_back(row.id);
                        }
                    }
                }
                Event::SavedRow(id) => {
                    self.clips[id].phase = "completed".into();
                    // The single publisher sends successful rows in save order.
                    let expected = self.pending_rows.pop_front();
                    debug_assert_eq!(expected, Some(id));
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
                Event::Published(result) | Event::Finished(result) => {
                    self.finish(result, &mut close_requested)
                }
                Event::Message(text) => self.message(text),
                Event::Info(request, rows) if request == self.encoder_request => {
                    self.encoder_rows = Some(rows);
                }
                _ => {}
            }
        }
        if let Some(c) = self.clips.get(self.index) {
            let was = self.preview.playing;
            self.preview.poll(&self.app.1, c);
            if was && !self.preview.playing && !self.preview.error {
                if self.repeat {
                    self.seek(c.start, true)
                } else {
                    self.preview.at = c.end;
                }
            } else {
                self.preview.prepare_loop(c, self.repeat);
            }
        }
        if !self.busy && !self.importing && !self.pending_open.is_empty() {
            let paths = std::mem::take(&mut self.pending_open);
            self.load(paths, false)
        }
        // A second instance may have sent Open after Finished in this same frame.
        if close_requested && !self.busy && !self.importing && self.pending_open.is_empty() {
            self.app.1.send_viewport_cmd(ViewportCommand::Close);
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
        if self.task_progress.is_some() {
            crate::desktop::progress(None);
        }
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

#[test]
fn superseded_clipboard_reads_cannot_replace_the_active_import() {
    let mut editor = Editor::new(Context::default());
    editor.paste_request = 2;
    let file = tempfile::NamedTempFile::new().unwrap();
    let path = file.path().to_owned();
    for input in [
        ClipboardInput::Files(vec!["old.mp4".into()]),
        ClipboardInput::Video(file),
    ] {
        editor.app.send(Event::Pasted(1, Ok(input)));
    }
    editor.tick();
    assert!(!editor.importing);
    assert!(editor.pasted.is_empty());
    assert!(!path.exists());
}

#[test]
fn stale_snapshot_releases_capture_without_acting_on_new_import() {
    let mut editor = Editor::new(Context::default());
    editor.generation = 2;
    editor.capturing = true;
    editor.notices.clear();
    editor.app.send(Event::Snapshot(
        1,
        Ok(Snapshot::Saved {
            path: "old.png".into(),
            action: 0,
            close: true,
        }),
    ));
    editor.tick();
    assert!(!editor.capturing);
    assert!(editor.notices.is_empty());
}

#[test]
fn unreadable_profile_and_failed_backup_disable_autosave() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("settings.json");
    // A directory gives a deterministic read error even as root on CI.
    std::fs::create_dir(&path).unwrap();
    let mut editor = Editor::new(Context::default());
    for _ in 0..2 {
        (editor.prefs, editor.preferences_writable) = Preferences::load_from(&path);
        editor.prefs.update_last_check = 42;
        editor.autosave();
        assert!(!editor.preferences_writable && editor.save_thread.is_none());
        if path.is_dir() {
            std::fs::remove_dir(&path).unwrap();
            std::fs::write(&path, br#"{"current":"bad","presets":{"keep":{}}}"#).unwrap();
            std::fs::create_dir(path.with_extension("json.bak")).unwrap();
        }
    }
    assert!(editor.prefs.presets.contains_key("keep"));
    let backup = path.with_extension("json.bak");
    std::fs::remove_dir(&backup).unwrap();
    assert!(Preferences::load_from(&path).1);
    assert_eq!(std::fs::read(backup).unwrap(), std::fs::read(path).unwrap());
}

#[test]
fn queued_opens_win_over_export_close_in_both_event_orders() {
    let _media = crate::ffmpeg::media_test_guard();
    for order in 0..=2 {
        let ctx = Context::default();
        let mut e = Editor::new(ctx.clone());
        e.prefs.current.action = 2;
        e.prefs.current.close = true;
        e.busy = true;
        let open = || Event::Open(vec!["new.mp4".into()]);
        if order == 0 {
            e.app.send(open());
            e.tick();
            assert_eq!(e.pending_open.len(), 1);
        }
        e.app.send(Event::Finished(Ok(vec!["saved.mp4".into()])));
        if order == 1 {
            e.app.send(open());
        }
        let output = ctx.run_ui(Default::default(), |_| e.tick());
        let closed = output.viewport_output.values().any(|v| {
            v.commands
                .iter()
                .any(|c| matches!(c, ViewportCommand::Close))
        });
        assert_eq!(closed, order == 2);
        assert_eq!(e.generation != 0, order != 2);
    }
}

#[test]
fn unavailable_webp_routes_to_setup_without_starting_an_export() {
    let mut e = Editor::new(Context::default());
    e.clips.push(Clip::new(
        "clip.mp4".into(),
        Arc::new(serde_json::json!({"duration":3})),
    ));
    e.mode = 3;
    e.app.send(Event::Encoders(
        vec![],
        "libx264".into(),
        false,
        Some(false),
    ));
    e.tick();
    assert!(!e.needs_webp_setup());
    e.prefs.current.format = 1;
    e.request_export();
    assert_eq!(e.panel, "FFmpeg setup");
    assert!(!e.busy && e.job.is_none());
    e.app.send(Event::Encoders(
        vec![],
        "libx264".into(),
        false,
        Some(false),
    ));
    e.tick();
    assert!(e.install_message.contains("WebP is unavailable"));
    e.app
        .send(Event::Encoders(vec![], "libx264".into(), false, Some(true)));
    e.tick();
    assert!(!e.needs_webp_setup());
}

#[test]
fn failed_feedback_keeps_diagnostics_until_success() {
    let mut editor = Editor::new(Context::default());
    editor.panel = "Feedback".into();
    editor.sending = true;
    let report = crate::feedback::BugReport {
        subject: "vidcord".into(),
        body: "OS and recent logs".into(),
        report_path: "report.txt".into(),
    };
    editor
        .app
        .send(Event::Sent(Err("Offline".into()), Some(report)));
    editor.tick();
    assert!(!editor.sending);
    let saved = editor.failed_report.as_ref().unwrap();
    assert_eq!(saved.report_path, "report.txt");
    assert_eq!(saved.body, "OS and recent logs");
    editor.app.send(Event::Sent(Ok(()), None));
    editor.tick();
    assert!(editor.failed_report.is_none());
    assert!(editor.panel.is_empty());
}
