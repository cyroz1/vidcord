use crate::{
    compression::{self, BatchCompressItem, CompressOptions},
    events::{AppHandle, Event},
    ffmpeg,
};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::{
    collections::{HashMap, HashSet},
    path::{Path, PathBuf},
    sync::Arc,
};

pub const MODES: [&str; 5] = ["Compress", "Advanced", "Lossless Trim", "GIF", "Batch"];
pub const TARGETS: [&str; 5] = [
    "20MB · 480p",
    "50MB · 720p",
    "100MB · 1080p",
    "500MB · native res",
    "1GB · native res",
];
pub const CROPS: [&str; 8] = ["Off", "16:9", "1:1", "9:16", "4:3", "3:4", "4:5", "5:4"];
pub const RES: [&str; 6] = ["Native", "4K", "1440p", "1080p", "720p", "480p"];
pub const VIDEO: [&str; 7] = ["avi", "flv", "mkv", "mov", "mp4", "webm", "wmv"];
#[derive(PartialEq, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct Profile {
    pub mode: usize,
    pub batch_start: f64,
    pub batch_end: f64,
    pub target: usize,
    pub crop: usize,
    pub fps: usize,
    pub encoder: String,
    pub size: String,
    pub resolution: usize,
    pub advanced_fps: String,
    pub advanced_encoder: String,
    pub mute: bool,
    pub normalize: bool,
    pub merge: bool,
    pub format: usize,
    pub gif_size: usize,
    pub gif_fps: usize,
    pub destination: usize,
    pub folder: PathBuf,
    pub action: usize,
    pub close: bool,
}
impl Default for Profile {
    fn default() -> Self {
        Self {
            mode: 0,
            batch_start: 0.,
            batch_end: 0.,
            target: 0,
            crop: 0,
            fps: 0,
            encoder: String::new(),
            size: String::new(),
            resolution: 0,
            advanced_fps: String::new(),
            advanced_encoder: "libx264".into(),
            mute: false,
            normalize: false,
            merge: true,
            format: 0,
            gif_size: 0,
            gif_fps: 0,
            destination: 0,
            folder: PathBuf::new(),
            action: 0,
            close: false,
        }
    }
}
impl Profile {
    pub fn valid(&self) -> bool {
        self.batch_start.is_finite()
            && self.batch_end.is_finite()
            && self.batch_start >= 0.
            && self.batch_end >= 0.
            && self.mode < 4
            && self.target < 5
            && self.crop < 8
            && self.fps < 4
            && self.resolution < 6
            && self.format < 2
            && self.gif_size < 3
            && self.gif_fps < 3
            && self.destination < 4
            && self.action < 3
    }
    pub fn batch_range(&self, duration: f64) -> (f64, f64) {
        let available = (duration - 1.).max(0.);
        let total = self.batch_start + self.batch_end;
        let scale = if total > available {
            available / total
        } else {
            1.
        };
        (self.batch_start * scale, duration - self.batch_end * scale)
    }
    pub fn folder_for(&self, source: &Path) -> Option<PathBuf> {
        match self.destination {
            0 => dirs::download_dir().or_else(dirs::home_dir),
            1 => source.parent().map(Path::to_owned),
            3 if self.folder.is_dir() => Some(self.folder.clone()),
            _ => None,
        }
    }
    pub fn extension(&self, mode: usize) -> &str {
        if mode == 3 {
            ["gif", "webp"][self.format]
        } else {
            "mp4"
        }
    }
}
#[derive(Clone)]
pub struct Clip {
    pub pasted: bool,
    pub path: PathBuf,
    pub data: Arc<Value>,
    pub duration: f64,
    pub start: f64,
    pub end: f64,
    pub tracks: Vec<usize>,
    pub automatic_audio: bool,
    pub phase: String,
    pub detail: String,
    pub progress: u64,
    pub fallback_mb: Option<f64>,
    pub keys: Option<Arc<Value>>,
    pub history: Vec<(f64, f64)>,
    pub redo: Vec<(f64, f64)>,
}
#[derive(Clone, Copy)]
pub enum BatchSelection {
    All,
    RetryAll,
    Retry(usize),
}

pub fn select_batch(clips: &mut [Clip], selection: BatchSelection) -> Vec<(usize, Clip)> {
    clips
        .iter_mut()
        .enumerate()
        .filter(|(index, c)| match selection {
            BatchSelection::All => true,
            BatchSelection::RetryAll => c.retryable(),
            BatchSelection::Retry(i) => *index == i && c.retryable(),
        })
        .map(|(index, c)| {
            c.set_result("Queued", "");
            (index, c.clone())
        })
        .collect()
}

impl Clip {
    pub fn retryable(&self) -> bool {
        matches!(self.phase.as_str(), "failed" | "cancelled")
    }
    pub fn set_result(&mut self, phase: &str, detail: impl Into<String>) {
        self.phase = phase.into();
        self.detail = detail.into();
        self.progress = if phase == "completed" { 100 } else { 0 };
    }
    pub fn batch_result(&mut self, success: bool, cancelled: bool, message: String) {
        let phase = if success {
            "completed"
        } else if cancelled {
            "cancelled"
        } else {
            "failed"
        };
        self.set_result(phase, message);
    }

    pub fn new(path: PathBuf, data: Arc<Value>) -> Self {
        let duration = data["duration"].as_f64().unwrap_or_default();
        let tracks = Self::automatic_track(&data).into_iter().collect();
        Self {
            pasted: false,
            path,
            data,
            duration,
            start: 0.,
            end: duration,
            tracks,
            automatic_audio: true,
            phase: "Queued".into(),
            detail: String::new(),
            progress: 0,
            fallback_mb: None,
            keys: None,
            history: vec![],
            redo: vec![],
        }
    }
    pub fn name(&self) -> &str {
        self.path
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or("Video")
    }
    pub fn fps(&self) -> f64 {
        self.data["frame_rate"]
            .as_f64()
            .filter(|v| *v > 0.)
            .unwrap_or(30.)
    }
    // FFmpeg rounds input -ss to the nearest stream tick. Match the GPU
    // reader's first frame at or after the playhead with 10 µs tolerance.
    pub fn video_seek(&self, time: f64) -> f64 {
        let Some(tick) = self.data["time_base"]
            .as_f64()
            .filter(|v| v.is_finite() && *v > 0.)
        else {
            return time;
        };
        let next = ((time - 0.00001).max(0.) / tick).ceil() * tick;
        if next < self.duration {
            next
        } else {
            time
        }
    }
    pub fn dimensions(&self) -> (f64, f64) {
        let dim = |k: &str| self.data[k].as_f64().unwrap_or(1.).max(1.);
        (dim("display_width"), dim("display_height"))
    }
    pub fn matches_crop(&self, index: usize) -> bool {
        let Some((a, b)) = CROPS.get(index).and_then(|s| s.split_once(':')) else {
            return false;
        };
        let (w, h) = self.dimensions();
        (w / h - a.parse::<f64>().unwrap() / b.parse::<f64>().unwrap()).abs() < 0.0001
    }
    pub fn crop(&self, p: &Profile, mode: usize) -> Option<&'static str> {
        (mode != 2 && p.crop != 0 && !self.matches_crop(p.crop)).then(|| CROPS[p.crop])
    }

    fn output_folder(&self, p: &Profile) -> Option<PathBuf> {
        if self.pasted && p.destination == 1 {
            dirs::download_dir().or_else(dirs::home_dir)
        } else {
            p.folder_for(&self.path)
        }
    }

    pub fn standard_track(&self) -> Option<usize> {
        Self::automatic_track(&self.data)
    }
    fn automatic_track(data: &Value) -> Option<usize> {
        let tracks = data["audio_tracks"].as_array()?;
        // Match 7.9: estimate each stream independently, including shorter tracks.
        let score = |t: &Value| {
            let rate = t["bitrate_kbps"].as_f64().unwrap_or_default();
            let duration = t["duration"].as_f64().unwrap_or_default();
            if rate > 0. && duration > 0. {
                rate * duration
            } else {
                t["channels"].as_f64().unwrap_or(1.) * 1000.
            }
        };
        let first = score(tracks.first()?);
        let mut best = (0, first);
        for (i, t) in tracks.iter().enumerate().skip(1) {
            let size = score(t);
            if size > best.1 {
                best = (i, size);
            }
        }
        Some(if best.1 >= first * 1.2 { best.0 } else { 0 })
    }
    pub fn preview_track(&self, mode: usize) -> Option<usize> {
        match mode {
            1 => self.tracks.first().copied(),
            2 => self.data["audio_tracks"].as_array()?.first().map(|_| 0),
            3 | 4 => None,
            _ => self.standard_track(),
        }
    }
    pub fn trim_bounds(&self, a: f64, b: f64, lossless: bool) -> Option<(f64, f64)> {
        let (mut a, mut b) = (a.max(0.), b.min(self.duration));
        if lossless {
            let keys = self.keys.as_ref()?.get("keyframe_times")?.as_array()?;
            let left = keys.partition_point(|v| v.as_f64().unwrap_or(0.) <= a + 0.00001);
            let right = keys.partition_point(|v| v.as_f64().unwrap_or(0.) < b - 0.00001);
            a = left
                .checked_sub(1)
                .and_then(|i| keys[i].as_f64())
                .unwrap_or(0.);
            b = keys
                .get(right)
                .and_then(Value::as_f64)
                .unwrap_or(self.duration)
                .min(self.duration);
        }
        (a < b).then_some((a, b))
    }
    pub fn trim(&mut self, a: f64, b: f64, lossless: bool) {
        let Some((a, b)) = self.trim_bounds(a, b, lossless) else {
            return;
        };
        if (a, b) != (self.start, self.end) {
            self.history.push((self.start, self.end));
            if self.history.len() > 100 {
                self.history.remove(0);
            }
            self.redo.clear();
            self.start = a;
            self.end = b;
        }
    }
    // A previous mode can have arbitrary cut points. Undo in Lossless Trim
    // must never resurrect a boundary that is between keyframes.
    pub fn align_to_keyframes(&mut self) {
        self.trim(self.start, self.end, true);
        self.history.clear();
        self.redo.clear();
    }
    pub fn copy_offer(&self, p: &Profile, mode: usize) -> Option<f64> {
        let mb = match mode {
            0 => [20., 50., 100., 500., 1024.][p.target],
            1 => p.size.trim().parse::<f64>().ok()?,
            _ => return None,
        };
        let bitrate = self.data["bitrate"].as_f64()?;
        let all = self.data["audio_tracks"].as_array().map_or(0, Vec::len);
        ((p.mute
            || if mode == 1 {
                self.tracks.len() == all
            } else {
                all <= 1
            })
            && bitrate > 0.
            && mb.is_finite()
            && mb > 0.
            && mb * 8192. >= (self.end - self.start) * bitrate)
            .then_some(mb)
    }
    pub fn options(
        &self,
        p: &Profile,
        mode: usize,
        automatic: &str,
        output: PathBuf,
    ) -> Result<CompressOptions, String> {
        let lossless = mode == 2;
        let gif = mode == 3;
        if lossless && self.keys.is_none() {
            return Err("Waiting for keyframes".into());
        }
        let number = |s: &str| -> Result<Option<f64>, String> {
            if s.trim().is_empty() {
                Ok(None)
            } else {
                s.trim()
                    .parse::<f64>()
                    .ok()
                    .filter(|v| v.is_finite() && *v > 0.)
                    .map(Some)
                    .ok_or("Enter a positive number".into())
            }
        };
        let (target, height, fps, encoder) = match mode {
            1 => (
                number(&p.size)?,
                [0., 2160., 1440., 1080., 720., 480.][p.resolution],
                number(&p.advanced_fps)?,
                p.advanced_encoder.as_str(),
            ),
            2 => (None, 0., None, automatic),
            3 => (
                Some([5., 10., 20.][p.gif_size]),
                [360., 480., 720.][p.gif_size],
                Some([15., 30., 50.][p.gif_fps]),
                ["gif", "libwebp_anim"][p.format],
            ),
            _ => (
                Some([20., 50., 100., 500., 1024.][p.target]),
                [480., 720., 1080., 0., 0.][p.target],
                [None, Some(24.), Some(30.), Some(60.)][p.fps].filter(|v| *v < self.fps() - 0.01),
                if p.encoder.is_empty() {
                    automatic
                } else {
                    &p.encoder
                },
            ),
        };
        let (mut w, mut h) = self.dimensions();
        let crop = self.crop(p, mode).map(str::to_owned);
        if let Some((a, b)) = crop.as_ref().and_then(|s| s.split_once(':')) {
            let ratio = a.parse::<f64>().unwrap() / b.parse::<f64>().unwrap();
            w = w.min(h * ratio);
            h = h.min(w / ratio);
        }
        let side = if mode == 1 { w.min(h) } else { h };
        let even = |x: f64| ((x * height / side / 2.).round() as u32).max(1) * 2;
        let scale = (height > 0. && side > height).then(|| format!("{}:{}", even(w), even(h)));
        let source = self.data["bitrate"]
            .as_u64()
            .filter(|v| *v > 0)
            .map(|v| v as u32);
        let tracks = if mode == 1 {
            self.tracks.clone()
        } else {
            self.preview_track(if mode == 4 { 0 } else { mode })
                .into_iter()
                .collect()
        };
        let silent = gif || p.mute || tracks.is_empty();
        let audio = if silent {
            0
        } else if p.merge {
            128
        } else {
            128 * tracks.len()
        };
        // Keep frames in [start, end). Snap both boundaries so a three-second
        // selection between frames still spans three seconds on coarse time bases.
        let (start_time, end_time) = if lossless {
            (self.start, self.end)
        } else {
            (self.video_seek(self.start), self.video_seek(self.end))
        };
        if end_time <= start_time {
            return Err("Select at least one video frame".into());
        }
        let budget = target
            .map(|mb| (mb * 8192. / (end_time - start_time) - audio as f64).max(100.) as u32)
            .unwrap_or(source.unwrap_or(4000));
        let field = |s: &str| self.data[s].as_str().map(str::to_owned);
        let fallback = self
            .keys
            .as_ref()
            .filter(|_| lossless)
            .and_then(|k| k["source_container_extension"].as_str())
            .filter(|x| VIDEO.contains(x) && *x != "mp4")
            .map(|ext| {
                unique(
                    &self.path,
                    output.parent().unwrap(),
                    ext,
                    &mut HashMap::new(),
                )
                .to_string_lossy()
                .into_owned()
            });
        Ok(CompressOptions {
            input_path: self.path.to_string_lossy().into_owned(),
            output_path: output.to_string_lossy().into_owned(),
            encoder: encoder.into(),
            video_bitrate_k: budget.min(source.unwrap_or(u32::MAX)).max(100),
            source_video_bitrate_k: source,
            target_size_mb: target,
            start_time,
            end_time,
            remove_audio: silent,
            audio_track_indices: (!silent && !lossless).then_some(tracks),
            audio_normalize: Some(!silent && !lossless && p.normalize),
            audio_merge_tracks: Some(mode == 1 && p.merge),
            crop_aspect_ratio: crop,
            output_fps: fps,
            source_fps: Some(self.fps()),
            nominal_rate: self.data["nominal_rate"].as_f64(),
            scale_filter: scale,
            source_width: self.data["width"].as_u64().map(|n| n as u32),
            source_height: self.data["height"].as_u64().map(|n| n as u32),
            #[cfg(any(windows, target_os = "macos", test))]
            source_codec: field("codec"),
            source_pix_fmt: field("pix_fmt"),
            source_color_transfer: field("color_transfer"),
            vaapi_device: if encoder.ends_with("_vaapi") {
                ffmpeg::find_vaapi_device()
            } else {
                None
            },
            gif_mode: gif,
            gif_output_format: gif.then(|| p.extension(mode).into()),
            lossless_trim: lossless,
            fallback_output_path: fallback,
            fallback_target_size_mb: if lossless { self.fallback_mb } else { None },
        })
    }
}
pub fn unique(
    src: &Path,
    dir: &Path,
    ext: &str,
    next_suffix: &mut HashMap<PathBuf, usize>,
) -> PathBuf {
    let stem = src.file_stem().unwrap_or_default().to_string_lossy();

    // Each stem has its own suffix sequence. Probe each candidate once per batch.
    let base = dir.join(format!("{stem}-vidcord.{ext}"));
    // Keep suffixes deterministic on the default Windows and macOS filesystems.
    // The atomic reservation also handles aliases on case-insensitive mounts.
    #[cfg(any(windows, target_os = "macos"))]
    let key = dir.join(format!("{}-vidcord.{ext}", stem.to_lowercase()));
    #[cfg(not(any(windows, target_os = "macos")))]
    let key = base.clone();
    let next = next_suffix.entry(key).or_default();
    loop {
        let n = *next;
        *next += 1;
        if n == 0 {
            if base.symlink_metadata().is_err() {
                return base;
            }
        } else {
            let path = dir.join(format!("{stem}-vidcord-{n}.{ext}"));
            if path.symlink_metadata().is_err() {
                return path;
            }
        }
    }
}

#[derive(Default)]
struct Skipped {
    unreadable: usize,
    folder_links: usize,
    unsupported: usize,
}

impl Skipped {
    fn summary(&self, imported: usize, detail: String) -> String {
        let mut parts = vec![];
        for (count, reason) in [
            (self.unreadable, "unreadable"),
            (
                self.folder_links,
                if self.folder_links == 1 {
                    "linked folder skipped"
                } else {
                    "linked folders skipped"
                },
            ),
            (
                self.unsupported,
                if self.unsupported == 1 {
                    "unsupported file skipped"
                } else {
                    "unsupported files skipped"
                },
            ),
        ] {
            if count != 0 {
                parts.push(format!("{count} {reason}"));
            }
        }
        if parts.is_empty() {
            return detail;
        }
        if !detail.is_empty() {
            parts.push(detail);
        }
        format!("{imported} imported · {}", parts.join(" · "))
    }
}

#[test]
fn skipped_import_counts_use_singular_and_plural() {
    let mut skipped = Skipped {
        unsupported: 1,
        folder_links: 2,
        unreadable: 0,
    };
    assert_eq!(
        skipped.summary(2, String::new()),
        "2 imported · 2 linked folders skipped · 1 unsupported file skipped"
    );
    skipped.unsupported = 2;
    skipped.folder_links = 1;
    assert_eq!(
        skipped.summary(1, String::new()),
        "1 imported · 1 linked folder skipped · 2 unsupported files skipped"
    );
}

fn video_extension(path: &Path) -> bool {
    path.extension()
        .is_some_and(|ext| VIDEO.iter().any(|v| ext.eq_ignore_ascii_case(v)))
}

fn scan(
    paths: Vec<PathBuf>,
    mut progress: impl FnMut(usize, usize, usize) -> bool,
) -> (Vec<PathBuf>, Skipped, bool) {
    let mut skipped = Skipped::default();
    let mut folders = 0;
    let mut limited = false;
    let mut files = vec![];
    let mut seen = HashSet::new();
    // Keep a slot for skipped files so the scan budget, progress and
    // cancellation cadence are identical even in large mixed folders.
    let mut paths: Vec<_> = paths.into_iter().map(Some).collect();
    let mut remaining = 100_000usize;
    while let Some(path) = paths.pop() {
        if remaining == 0 {
            limited = true;
            break;
        }
        let visited = 100_000 - remaining;
        remaining -= 1;
        if visited.is_multiple_of(128) && !progress(visited, folders, files.len()) {
            break;
        }
        let Some(path) = path else {
            skipped.unsupported += 1;
            continue;
        };
        let Ok(mut meta) = path.symlink_metadata() else {
            skipped.unreadable += 1;
            continue;
        };
        // Follow individual video links as in 7.9, never recurse into linked
        // directories. Only resolve links to keep regular scans inexpensive.
        #[cfg(windows)]
        {
            use std::os::windows::fs::MetadataExt;
            // Directory junctions are reparse points but need not be symlinks.
            if meta.is_dir() && meta.file_attributes() & 0x400 != 0 {
                skipped.folder_links += 1;
                continue;
            }
        }
        let linked = meta.is_symlink();
        if linked {
            let Ok(target) = path.metadata() else {
                skipped.unreadable += 1;
                continue;
            };
            if target.is_dir() {
                skipped.folder_links += 1;
                continue;
            }
            meta = target;
        }
        if !meta.is_dir() && !(meta.is_file() && video_extension(&path)) {
            skipped.unsupported += 1;
            continue;
        }
        let key = if linked {
            let Ok(resolved) = path.canonicalize() else {
                skipped.unreadable += 1;
                continue;
            };
            #[cfg(windows)]
            // canonicalize returns a verbatim path, unlike ordinary picker paths.
            let resolved = match resolved.to_str().and_then(|p| p.strip_prefix(r"\\?\")) {
                Some(p) if p.starts_with(r"UNC\") => PathBuf::from(format!(r"\\{}", &p[4..])),
                Some(p) => PathBuf::from(p),
                None => resolved,
            };
            resolved
        } else {
            path.clone()
        };
        if !seen.insert(key) {
            continue;
        }
        if meta.is_dir() {
            folders += 1;
            match path.read_dir() {
                Ok(entries) => {
                    for entry in entries {
                        if paths.len() >= remaining {
                            limited = true;
                            break;
                        }
                        match entry {
                            Ok(e) => {
                                // Directory enumeration already identifies regular files.
                                // Always recheck links, directories and video candidates.
                                let skip = !video_extension(Path::new(&e.file_name()))
                                    && e.file_type().is_ok_and(|ty| ty.is_file());
                                paths.push((!skip).then(|| e.path()));
                            }
                            Err(_) => skipped.unreadable += 1,
                        }
                    }
                }
                Err(_) => skipped.unreadable += 1,
            }
        } else {
            files.push(path)
        }
    }
    files.reverse();
    (files, skipped, limited)
}
#[test]
fn mixed_folder_scan_counts_unsupported_entries_for_cancellation() {
    let root = tempfile::tempdir().unwrap();
    for i in 0..130 {
        std::fs::write(root.path().join(format!("{i}.txt")), []).unwrap();
    }
    let (files, skipped, limited) =
        scan(vec![root.path().to_owned()], |visited, _, _| visited < 128);
    assert!(files.is_empty() && !limited);
    assert_eq!(skipped.unsupported, 127);
}

#[test]
fn folder_scan_deduplicates_overlapping_selections() {
    let root = tempfile::tempdir().unwrap();
    let clip = root.path().join("clip.MP4");
    std::fs::write(&clip, []).unwrap();
    std::fs::write(root.path().join("other.txt"), []).unwrap();
    let (paths, skipped, limited) =
        scan(vec![clip.clone(), root.path().to_owned()], |_, _, _| true);
    assert_eq!(paths, vec![clip]);
    assert_eq!(skipped.unsupported, 1);
    assert_eq!(skipped.unreadable, 0);
    assert!(!limited);
}

#[test]
fn scan_reports_missing_files_alongside_successes() {
    let dir = tempfile::tempdir().unwrap();
    let good = dir.path().join("valid.mp4");
    std::fs::write(&good, []).unwrap();
    let (files, skipped, _) = scan(vec![good, dir.path().join("missing.mp4")], |_, _, _| true);
    assert_eq!(
        skipped.summary(files.len(), String::new()),
        "1 imported · 1 unreadable"
    );
}

#[cfg(unix)]
#[test]
fn file_links_import_once_and_folder_links_are_reported() {
    use std::os::unix::fs::symlink;
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().canonicalize().unwrap();
    let file = root.join("video.mp4");
    std::fs::write(&file, []).unwrap();
    let link = root.join("linked.mov");
    symlink(&file, &link).unwrap();
    symlink(&root, root.join("loop")).unwrap();
    symlink("missing", root.join("broken.mp4")).unwrap();
    assert_eq!(scan(vec![link.clone()], |_, _, _| true).0, vec![link]);
    let (files, skipped, limited) = scan(vec![root], |_, _, _| true);
    assert_eq!(files.len(), 1);
    assert_eq!(skipped.folder_links, 1);
    assert_eq!(skipped.unreadable, 1);
    assert!(!limited);
}

static ACTIVE: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
pub fn import(handle: AppHandle, paths: Vec<PathBuf>, latest: bool, single_mode: bool) -> u64 {
    let generation = ffmpeg::start_probe_generation();
    use std::sync::atomic::Ordering;
    ACTIVE.store(generation, Ordering::Release);
    std::thread::spawn(move || {
        ffmpeg::cancel_superseded_probe_jobs(generation);
        let current = || ACTIVE.load(Ordering::Acquire) == generation;
        let (mut files, mut skipped, limited) = scan(paths, |items, folders, videos| {
            if items > 0 {
                handle.send(Event::Scan(
                    generation,
                    format!("{items} items · {folders} folders · {videos} videos"),
                ))
            }
            current()
        });
        if !current() {
            return;
        }
        if latest {
            files = files
                .into_iter()
                .max_by_key(|p| p.metadata().and_then(|m| m.modified()).ok())
                .into_iter()
                .collect();
        }

        // Only regular files accepted by scan can start a speculative read.
        // Windows normally starts Media Foundation instead. Explicit software
        // preview can use the same early FFmpeg frame as other platforms.
        let preview = if (!cfg!(windows) || std::env::var_os("VIDCORD_SOFTWARE_PREVIEW").is_some())
            && single_mode
            && files.len() == 1
            && files[0].extension().is_some_and(|ext| {
                ["mp4", "mov", "m4v", "mkv", "webm"]
                    .iter()
                    .any(|v| ext.eq_ignore_ascii_case(v))
            }) {
            Some(crate::preview::OpeningFrame::start(&handle.1, &files[0]))
        } else {
            None
        };
        let total = files.len();
        let mut clips = vec![];
        let mut error = String::new();
        // Keep at most three probes active and restore selection order even when
        // a later file probes first. Single imports need no additional thread.
        let probe = |path: PathBuf| {
            let result =
                ffmpeg::probe_video(&path.to_string_lossy(), generation).map_err(|e| e.to_string());
            (path, result)
        };
        let mut accept = |(path, result): (PathBuf, Result<Arc<Value>, String>)| match result {
            Ok(mut data) if data["duration"].as_f64().is_some_and(|d| d > 0.) => {
                // Filter availability may spawn FFmpeg. Keep it on the import worker.
                if compression::can_preview_hdr(&data) {
                    Arc::make_mut(&mut data)["tone_map_preview"] = Value::Bool(true);
                }
                clips.push((path, data))
            }
            other => {
                skipped.unreadable += 1;
                error = other.err().unwrap_or_else(|| "No playable duration".into());
            }
        };
        if total <= 1 {
            for path in files {
                accept(probe(path))
            }
        } else {
            let queue = std::sync::Mutex::new(files.into_iter().enumerate());
            let (tx, rx) = std::sync::mpsc::channel();
            std::thread::scope(|scope| {
                for _ in 0..total.min(3) {
                    let tx = tx.clone();
                    let queue = &queue;
                    scope.spawn(move || {
                        while current() {
                            let Some((i, path)) = queue.lock().unwrap().next() else {
                                break;
                            };
                            if tx.send((i, probe(path))).is_err() {
                                break;
                            }
                        }
                    });
                }
                drop(tx);
                let mut results = vec![None; total];
                for (n, (i, result)) in rx.into_iter().enumerate() {
                    results[i] = Some(result);
                    if n % 8 == 0 {
                        handle.send(Event::Scan(
                            generation,
                            format!("Reading video {} of {total}", n + 1),
                        ))
                    }
                }
                for result in results.into_iter().flatten() {
                    accept(result)
                }
            });
        }
        if !current() {
            return;
        }
        if !clips.is_empty() {
            error.clear()
        }
        error = skipped.summary(clips.len(), error);
        if limited {
            error.push_str(" Scan incomplete · 100,000 item limit")
        }
        if clips.is_empty() && error.is_empty() {
            error = "No supported videos found".into()
        }
        handle.send(Event::Imported(generation, clips, error, preview));
    });
    generation
}
pub async fn export(
    app: AppHandle,
    clips: Vec<(usize, Clip)>,
    mode: usize,
    p: Profile,
    auto: String,
    mut cancel: tokio::sync::oneshot::Receiver<()>,
) -> Result<Vec<PathBuf>, String> {
    let items = tokio::task::spawn_blocking(move || {
        let mut reserved = HashMap::new();
        clips
            .into_iter()
            .map(|(id, mut c)| {
                if mode == 4 {
                    (c.start, c.end) = p.batch_range(c.duration);
                }
                let dir = c.output_folder(&p).ok_or("Choose an output folder")?;
                let out = unique(&c.path, &dir, p.extension(mode), &mut reserved);
                Ok(BatchCompressItem {
                    id,
                    opts: c.options(&p, mode, &auto, out)?,
                })
            })
            .collect::<Result<Vec<_>, String>>()
    })
    .await
    .map_err(|e| e.to_string())??;
    if cancel.try_recv().is_ok() {
        return Err("Cancelled".into());
    }
    let owner = app.clone();
    let encode = async move {
        if mode != 4 {
            return compression::compress_video(
                app,
                items.into_iter().next().ok_or("No clip")?.opts,
            )
            .await
            .map(|s| vec![s.into()]);
        }
        compression::compress_batch(app, items).await
    };
    tokio::pin!(encode);
    // Only this job owns the cancellation receiver. Keep the export future
    // alive until FFmpeg exits and the reservation guard has cleaned up.
    tokio::select! {
        biased;
        result = &mut encode => result,
        _ = &mut cancel => {
            if compression::cancel_compression(owner).await {
                return encode.await;
            }
            Err("Cancelled".into())
        }
    }
}

// Follow aliases as well as path spelling. Fail closed if identity is uncertain.
pub fn protect_input(input: &Path, dest: &Path) -> std::io::Result<()> {
    if dest.try_exists()? && same_file::is_same_file(input, dest)? {
        return Err(std::io::Error::new(
            std::io::ErrorKind::InvalidInput,
            "Choose a different file from the source",
        ));
    }
    Ok(())
}

fn copy_new(source: &Path, dest: &Path) -> std::io::Result<()> {
    let mut input = std::fs::File::open(source)?;
    let mut out = std::fs::File::create_new(dest)?;
    let result = std::io::copy(&mut input, &mut out).and_then(|_| out.sync_all());
    drop(out);
    if result.is_err() {
        let _ = std::fs::remove_file(dest);
    }
    result
}

pub fn publish(source: &Path, dest: &Path, original: Option<&Path>) -> std::io::Result<()> {
    let Some(input) = original else {
        // Batch outputs never replace existing files. FAT and many network
        // shares lack links, so reserve the destination before copying.
        return match std::fs::hard_link(source, dest) {
            Ok(()) => Ok(()),
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => Err(e),
            Err(_) => copy_new(source, dest),
        };
    };
    let parent = dest.parent().ok_or(std::io::ErrorKind::InvalidInput)?;
    let dir = tempfile::Builder::new()
        .prefix(".vidcord-")
        .tempdir_in(parent)?;
    let tmp = dir.path().join("output");
    if std::fs::hard_link(source, &tmp).is_err() {
        copy_new(source, &tmp)?;
    }
    protect_input(input, dest)?;
    crate::settings::replace_file(&tmp, dest)
}

#[test]
fn no_link_copy_is_exclusive_and_protects_original_aliases() {
    let dir = tempfile::tempdir().unwrap();
    let input = dir.path().join("input.mp4");
    let alias = dir.path().join("alias.mp4");
    let staged = dir.path().join("encoded.mp4");
    let dest = dir.path().join("out.mp4");
    std::fs::write(&input, b"original").unwrap();
    std::fs::hard_link(&input, &alias).unwrap();
    std::fs::write(&staged, b"encoded").unwrap();
    for path in [&input, &alias] {
        assert!(publish(&staged, path, Some(&input)).is_err());
        assert_eq!(std::fs::read(path).unwrap(), b"original");
    }
    copy_new(&staged, &dest).unwrap();
    assert_eq!(
        copy_new(&input, &dest).unwrap_err().kind(),
        std::io::ErrorKind::AlreadyExists
    );
    assert_eq!(std::fs::read(dest).unwrap(), b"encoded");
}

pub fn size_summary(input: u64, output: u64) -> String {
    let size = format!(" · {:.2} MB", output as f64 / 1_000_000.);
    if input == 0 || output == input {
        return size;
    }
    let delta = input.abs_diff(output) as f64 * 100. / input as f64;
    format!(
        "{size} · {delta:.1}% {}",
        if output < input { "smaller" } else { "larger" }
    )
}

pub fn save_snapshot(
    clip: &Clip,
    profile: &Profile,
    selected: Option<PathBuf>,
    bytes: &[u8],
) -> std::io::Result<PathBuf> {
    let source = &clip.path;
    let destination = match selected {
        Some(path) => path,
        None => {
            let folder = clip
                .output_folder(profile)
                .ok_or_else(|| Error::new(ErrorKind::NotFound, "Choose an output folder"))?;
            unique(source, &folder, "png", &mut HashMap::new())
        }
    };
    use std::io::{Error, ErrorKind, Write};
    if !destination
        .extension()
        .is_some_and(|ext| ext.eq_ignore_ascii_case("png"))
    {
        return Err(Error::new(
            ErrorKind::InvalidInput,
            "Choose a PNG filename for the snapshot",
        ));
    }
    protect_input(source, &destination)?;
    let mut staged =
        tempfile::NamedTempFile::new_in(destination.parent().ok_or(ErrorKind::InvalidInput)?)?;
    staged.write_all(bytes)?;
    staged.as_file().sync_all()?;
    if profile.destination == 2 {
        staged.persist(&destination)?;
    } else {
        staged.persist_noclobber(&destination)?;
    }
    Ok(destination)
}

#[test]
fn folder_picker_scans_multiple_roots_and_nested_selections_once() {
    let root = tempfile::tempdir().unwrap();
    let a = root.path().join("a");
    let nested = a.join("nested");
    let b = root.path().join("b");
    std::fs::create_dir_all(&nested).unwrap();
    std::fs::create_dir_all(&b).unwrap();
    let first = nested.join("a.mp4");
    let second = b.join("b.mov");
    for file in [&first, &second] {
        std::fs::write(file, []).unwrap();
    }
    let (mut files, _, limited) = scan(vec![a, nested, b], |_, _, _| true);
    files.sort();
    assert_eq!(files, vec![first, second]);
    assert!(!limited);
}
