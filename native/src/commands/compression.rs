use crate::events::AppHandle;
use crate::ffmpeg::{
    cancel_lossless_trim_probe as cancel_lossless_trim_probe_job, cancel_superseded_probe_jobs,
    configure_ffmpeg_command, ffmpeg_missing_error, probe_cache_key, probe_lossless_trim_info,
    start_probe_generation, supports_video_encoder, ProbeCacheKey,
};
use crate::log::vidcord_log;
use std::collections::{HashMap, HashSet, VecDeque};
use std::io::{BufRead, BufReader};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::{Arc, Condvar, Mutex, OnceLock};
use std::time::{Duration, Instant};
const MAX_FFMPEG_STDERR_RECORD_BYTES: usize = 16 * 1024;
const MAX_FFMPEG_DIAGNOSTIC_BYTES: usize = 256 * 1024;
const MAX_FFMPEG_DIAGNOSTIC_LINES: usize = 200;
const AUDIO_PEAK_TIMEOUT: Duration = Duration::from_secs(60);
const AUDIO_PEAK_STDERR_LIMIT: u64 = 256 * 1024;

fn read_bounded_records<R, F>(reader: &mut R, mut on_record: F) -> std::io::Result<()>
where
    R: BufRead,
    F: FnMut(&[u8], bool),
{
    let mut record = Vec::with_capacity(4096);
    let mut truncated = false;

    loop {
        let available = reader.fill_buf()?;
        if available.is_empty() {
            break;
        }
        let consumed = available.len();
        // Copy whole runs between delimiters instead of pushing byte by byte.
        let mut offset = 0;
        while offset < consumed {
            let remaining = &available[offset..];
            let delimiter = remaining
                .iter()
                .position(|&byte| byte == b'\r' || byte == b'\n');
            let chunk_len = delimiter.unwrap_or(remaining.len());
            if chunk_len > 0 {
                let chunk = &remaining[..chunk_len];
                let room = MAX_FFMPEG_STDERR_RECORD_BYTES.saturating_sub(record.len());
                if chunk.len() <= room {
                    record.extend_from_slice(chunk);
                } else {
                    if room > 0 {
                        record.extend_from_slice(&chunk[..room]);
                    }
                    truncated = true;
                }
            }
            match delimiter {
                Some(position) => {
                    if !record.is_empty() || truncated {
                        on_record(&record, truncated);
                        record.clear();
                        truncated = false;
                    }
                    offset += position + 1;
                }
                None => offset = consumed,
            }
        }
        reader.consume(consumed);
    }

    if !record.is_empty() || truncated {
        on_record(&record, truncated);
    }
    Ok(())
}

// ---------------------------------------------------------------------------
// Shared compression-process state (all active PIDs + output paths for jobs)
// ---------------------------------------------------------------------------

struct CompressionState {
    next_job_id: u64,
    active_job_id: Option<u64>,
    processes: HashSet<u32>,
    cancelled: bool,
}

impl CompressionState {
    fn try_begin_job(&mut self) -> Option<u64> {
        if self.active_job_id.is_some() {
            return None;
        }
        self.next_job_id = self.next_job_id.wrapping_add(1).max(1);
        let job_id = self.next_job_id;
        self.active_job_id = Some(job_id);
        self.processes.clear();
        self.cancelled = false;
        Some(job_id)
    }

    fn is_cancelled(&self, job_id: u64) -> bool {
        self.active_job_id != Some(job_id) || self.cancelled
    }

    fn register_process(&mut self, job_id: u64, pid: u32) -> bool {
        if self.is_cancelled(job_id) {
            return false;
        }
        self.processes.insert(pid);
        true
    }

    fn clear_process_pid(&mut self, job_id: u64, pid: u32) {
        if self.active_job_id == Some(job_id) {
            self.processes.remove(&pid);
        }
    }

    fn cancel_active(&mut self) -> Vec<(u64, u32)> {
        let Some(job_id) = self.active_job_id else {
            return Vec::new();
        };
        if self.cancelled {
            return Vec::new();
        }
        self.cancelled = true;
        self.processes
            .iter()
            .copied()
            .map(|pid| (job_id, pid))
            .collect()
    }

    fn owns_cancelled_process(&self, job_id: u64, pid: u32) -> bool {
        self.active_job_id == Some(job_id) && self.processes.contains(&pid) && self.cancelled
    }

    fn finish_job(&mut self, job_id: u64) {
        if self.active_job_id == Some(job_id) {
            self.active_job_id = None;
            self.processes.clear();
            self.cancelled = false;
        }
    }
}

static COMPRESSION_STATE: OnceLock<Arc<Mutex<CompressionState>>> = OnceLock::new();

fn compression_state() -> &'static Arc<Mutex<CompressionState>> {
    COMPRESSION_STATE.get_or_init(|| {
        Arc::new(Mutex::new(CompressionState {
            next_job_id: 0,
            active_job_id: None,
            processes: HashSet::new(),
            cancelled: false,
        }))
    })
}

fn begin_compression_job() -> Result<u64, String> {
    compression_state()
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .try_begin_job()
        .ok_or_else(|| "A compression job is already running.".to_string())
}

fn finish_compression_job(job_id: u64) {
    compression_state()
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .finish_job(job_id);
}

struct CompressionJobGuard(u64);

impl Drop for CompressionJobGuard {
    fn drop(&mut self) {
        finish_compression_job(self.0);
    }
}

struct OutputReservation {
    path: std::path::PathBuf,
    committed: bool,
}

impl OutputReservation {
    fn create(path: String) -> Result<Self, String> {
        Self::reserve(PathBuf::from(path)).map_err(|error| {
            if error.kind() == std::io::ErrorKind::AlreadyExists {
                "The output filename became unavailable. Try Compress again to choose a new name."
                    .into()
            } else {
                format!("Could not reserve the output file: {error}")
            }
        })
    }

    // The filesystem decides which names alias, including on network shares.
    // Never open an existing file, even if the earlier planning pass saw it free.
    fn batch(path: PathBuf) -> Result<Self, String> {
        let stem = path
            .file_stem()
            .and_then(|s| s.to_str())
            .ok_or("Invalid batch filename")?;
        for n in 0..10000 {
            let candidate = if n == 0 {
                path.clone()
            } else {
                path.with_file_name(format!("{stem}-{n}.mp4"))
            };
            match Self::reserve(candidate) {
                Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => continue,
                Err(e) => return Err(format!("Could not reserve the output file: {e}")),
                Ok(file) => return Ok(file),
            }
        }
        Err("No free batch output filename".into())
    }

    fn reserve(path: PathBuf) -> std::io::Result<Self> {
        std::fs::OpenOptions::new()
            .create_new(true)
            .write(true)
            .open(&path)?;
        Ok(Self {
            path,
            committed: false,
        })
    }

    fn commit(&mut self) {
        self.committed = true;
    }
}

impl Drop for OutputReservation {
    fn drop(&mut self) {
        if !self.committed {
            let _ = std::fs::remove_file(&self.path);
        }
    }
}

/// A path argument beginning with `-` would be parsed by ffmpeg as an
/// option flag (ffmpeg has no `--` end-of-options marker for these
/// positions). Real input and output paths are absolute, so this only
/// fires for a relative path whose first component starts with a dash;
/// prefix `./` to make it unambiguous.
fn ffmpeg_path_arg(path: &str) -> String {
    if path.starts_with('-') {
        format!("./{path}")
    } else {
        path.to_string()
    }
}

/// Replace absolute paths inside a larger string with just their file
/// names. Log lines are often shared for debugging, and FFmpeg embeds
/// full paths in its own stderr headers (for example
/// `Input #0, mov,mp4, from '/home/user/clip.mp4':`), so redacting only
/// whole arguments is not enough.
fn redact_path_substrings(text: &str, paths: &[&str]) -> String {
    let mut redacted = text.to_string();
    for path in paths {
        if path.is_empty() {
            continue;
        }
        let name = std::path::Path::new(path)
            .file_name()
            .map(|name| name.to_string_lossy().into_owned())
            .unwrap_or_else(|| "<redacted>".to_string());
        redacted = redacted.replace(path, &name);
    }
    redacted
}

#[cfg(unix)]
fn is_cross_device_error(error: &std::io::Error) -> bool {
    error.raw_os_error() == Some(libc::EXDEV)
}

#[cfg(unix)]
fn copy_candidate_to_output(source: &Path, destination: &Path) -> std::io::Result<()> {
    use std::sync::atomic::Ordering;

    static PUBLISH_COUNTER: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
    let destination = private_destination_path(destination)?;
    let directory = destination.parent().expect("resolved output has a parent");
    let destination_mode = std::fs::symlink_metadata(&destination)
        .ok()
        .filter(|metadata| metadata.file_type().is_file())
        .map(|metadata| metadata.permissions());

    for _ in 0..32 {
        let suffix = PUBLISH_COUNTER.fetch_add(1, Ordering::Relaxed);
        let temporary_path = directory.join(format!(
            ".vidcord-publish-{}-{suffix}.tmp",
            std::process::id()
        ));
        let mut options = std::fs::OpenOptions::new();
        options.write(true).create_new(true);
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt;
            options.mode(0o600);
        }
        let mut output = match options.open(&temporary_path) {
            Ok(file) => file,
            Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => continue,
            Err(error) => return Err(error),
        };

        let copy_result = (|| {
            let mut input = std::fs::File::open(source)?;
            std::io::copy(&mut input, &mut output)?;
            output.sync_all()?;
            Ok(())
        })();
        drop(output);
        if let Err(error) = copy_result {
            let _ = std::fs::remove_file(&temporary_path);
            return Err(error);
        }

        if let Err(error) = crate::settings::replace_file(&temporary_path, &destination) {
            let _ = std::fs::remove_file(&temporary_path);
            return Err(error);
        }
        restore_published_permissions(&destination, destination_mode);
        return Ok(());
    }

    Err(std::io::Error::new(
        std::io::ErrorKind::AlreadyExists,
        "could not choose a temporary output name",
    ))
}

/// `publish_candidate_output` can fall back to copying the whole output and
/// syncing it, which must not block a Tokio worker; run it on the blocking
/// pool like the palette temporary-output creation.
async fn publish_candidate_output_blocking(
    source: &Path,
    destination: &Path,
) -> Result<(), String> {
    let source = source.to_path_buf();
    let destination = destination.to_path_buf();
    tokio::task::spawn_blocking(move || publish_candidate_output(&source, &destination))
        .await
        .map_err(|error| error.to_string())?
        .map_err(|error| error.to_string())
}

fn publish_candidate_output(source: &Path, destination: &Path) -> std::io::Result<()> {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;

        let destination = private_destination_path(destination)?;
        let destination_mode = std::fs::symlink_metadata(&destination)
            .ok()
            .filter(|metadata| metadata.file_type().is_file())
            .map(|metadata| metadata.permissions());

        // FFmpeg may recreate the candidate with a permissive umask. Keep it
        // private until the atomic publish has placed it at its final path.
        std::fs::set_permissions(source, std::fs::Permissions::from_mode(0o600))?;
        match crate::settings::replace_file(source, &destination) {
            Ok(()) => {
                restore_published_permissions(&destination, destination_mode);
                Ok(())
            }
            Err(error) if is_cross_device_error(&error) => {
                copy_candidate_to_output(source, &destination)
            }
            Err(error) => Err(error),
        }
    }

    #[cfg(target_os = "windows")]
    {
        publish_candidate_output_windows(source, destination)
    }

    // Other non-Unix targets fail closed on cross-volume moves.
    #[cfg(all(not(unix), not(target_os = "windows")))]
    match crate::settings::replace_file(source, destination) {
        Ok(()) => Ok(()),
        Err(error) => Err(error),
    }
}

#[cfg(target_os = "windows")]
struct WindowsFileDacl {
    descriptor: windows_sys::Win32::Security::PSECURITY_DESCRIPTOR,
    dacl: *mut windows_sys::Win32::Security::ACL,
}

#[cfg(target_os = "windows")]
impl Drop for WindowsFileDacl {
    fn drop(&mut self) {
        if !self.descriptor.is_null() {
            unsafe {
                windows_sys::Win32::Foundation::LocalFree(self.descriptor);
            }
        }
    }
}

#[cfg(target_os = "windows")]
fn read_windows_file_dacl(path: &Path) -> std::io::Result<WindowsFileDacl> {
    use std::iter::once;
    use std::os::windows::ffi::OsStrExt;
    use windows_sys::Win32::Security::Authorization::{GetNamedSecurityInfoW, SE_FILE_OBJECT};
    use windows_sys::Win32::Security::{ACL, DACL_SECURITY_INFORMATION, PSECURITY_DESCRIPTOR};

    let path_wide: Vec<u16> = path.as_os_str().encode_wide().chain(once(0)).collect();
    let mut dacl: *mut ACL = std::ptr::null_mut();
    let mut descriptor: PSECURITY_DESCRIPTOR = std::ptr::null_mut();
    let status = unsafe {
        GetNamedSecurityInfoW(
            path_wide.as_ptr(),
            SE_FILE_OBJECT,
            DACL_SECURITY_INFORMATION,
            std::ptr::null_mut(),
            std::ptr::null_mut(),
            &mut dacl,
            std::ptr::null_mut(),
            &mut descriptor,
        )
    };
    if status != 0 {
        return Err(std::io::Error::from_raw_os_error(status as i32));
    }
    if dacl.is_null() {
        if !descriptor.is_null() {
            unsafe {
                windows_sys::Win32::Foundation::LocalFree(descriptor);
            }
        }
        return Err(std::io::Error::new(
            std::io::ErrorKind::PermissionDenied,
            "The output file has no access-control list.",
        ));
    }

    Ok(WindowsFileDacl { descriptor, dacl })
}

#[cfg(target_os = "windows")]
fn set_windows_file_dacl(
    path: &Path,
    dacl: *const windows_sys::Win32::Security::ACL,
) -> std::io::Result<()> {
    use std::iter::once;
    use std::os::windows::ffi::OsStrExt;
    use windows_sys::Win32::Security::Authorization::{SetNamedSecurityInfoW, SE_FILE_OBJECT};
    use windows_sys::Win32::Security::DACL_SECURITY_INFORMATION;

    let path_wide: Vec<u16> = path.as_os_str().encode_wide().chain(once(0)).collect();
    let status = unsafe {
        SetNamedSecurityInfoW(
            path_wide.as_ptr().cast_mut(),
            SE_FILE_OBJECT,
            DACL_SECURITY_INFORMATION,
            std::ptr::null_mut(),
            std::ptr::null_mut(),
            dacl,
            std::ptr::null_mut(),
        )
    };
    if status != 0 {
        return Err(std::io::Error::from_raw_os_error(status as i32));
    }
    Ok(())
}

#[cfg(target_os = "windows")]
fn create_windows_private_output_file(
    path: &Path,
    private_descriptor: windows_sys::Win32::Security::PSECURITY_DESCRIPTOR,
) -> std::io::Result<std::fs::File> {
    use std::iter::once;
    use std::os::windows::{ffi::OsStrExt, io::FromRawHandle};
    use windows_sys::Win32::Foundation::{GENERIC_WRITE, INVALID_HANDLE_VALUE};
    use windows_sys::Win32::Security::SECURITY_ATTRIBUTES;
    use windows_sys::Win32::Storage::FileSystem::{
        CreateFileW, CREATE_NEW, FILE_ATTRIBUTE_HIDDEN, FILE_ATTRIBUTE_TEMPORARY,
    };

    let path_wide: Vec<u16> = path.as_os_str().encode_wide().chain(once(0)).collect();
    let attributes = SECURITY_ATTRIBUTES {
        nLength: std::mem::size_of::<SECURITY_ATTRIBUTES>() as u32,
        lpSecurityDescriptor: private_descriptor,
        bInheritHandle: 0,
    };
    let handle = unsafe {
        CreateFileW(
            path_wide.as_ptr(),
            GENERIC_WRITE,
            0,
            &attributes,
            CREATE_NEW,
            FILE_ATTRIBUTE_HIDDEN | FILE_ATTRIBUTE_TEMPORARY,
            std::ptr::null_mut(),
        )
    };
    if handle == INVALID_HANDLE_VALUE {
        return Err(std::io::Error::last_os_error());
    }
    Ok(unsafe { std::fs::File::from_raw_handle(handle.cast()) })
}

#[cfg(target_os = "windows")]
fn copy_candidate_to_windows_output(
    source: &Path,
    destination: &Path,
    destination_dacl: *const windows_sys::Win32::Security::ACL,
) -> std::io::Result<()> {
    use std::sync::atomic::Ordering;

    static PUBLISH_COUNTER: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
    let parent = destination.parent().unwrap_or_else(|| Path::new("."));
    let source_parent = source.parent().ok_or_else(|| {
        std::io::Error::new(std::io::ErrorKind::InvalidInput, "candidate has no parent")
    })?;
    let private_security = read_windows_file_dacl(source_parent)?;

    for _ in 0..32 {
        let suffix = PUBLISH_COUNTER.fetch_add(1, Ordering::Relaxed);
        let temporary_path = parent.join(format!(
            ".vidcord-publish-{}-{suffix}.tmp",
            std::process::id()
        ));
        let mut output = match create_windows_private_output_file(
            &temporary_path,
            private_security.descriptor,
        ) {
            Ok(file) => file,
            Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => continue,
            Err(error) => return Err(error),
        };

        let copy_result = (|| {
            let mut input = std::fs::File::open(source)?;
            std::io::copy(&mut input, &mut output)?;
            output.sync_all()
        })();
        drop(output);
        if let Err(error) = copy_result {
            let _ = std::fs::remove_file(&temporary_path);
            return Err(error);
        }

        if let Err(error) = set_windows_file_dacl(&temporary_path, destination_dacl) {
            let _ = std::fs::remove_file(&temporary_path);
            return Err(error);
        }
        if let Err(error) = crate::settings::replace_file(&temporary_path, destination) {
            let _ = std::fs::remove_file(&temporary_path);
            return Err(error);
        }
        return Ok(());
    }

    Err(std::io::Error::new(
        std::io::ErrorKind::AlreadyExists,
        "could not choose a temporary output name",
    ))
}

#[cfg(target_os = "windows")]
fn publish_candidate_output_windows(source: &Path, destination: &Path) -> std::io::Result<()> {
    use windows_sys::Win32::Foundation::ERROR_NOT_SAME_DEVICE;

    // Candidates live in the private cache. Copy the reserved output's DACL
    // onto the candidate before attempting a same-volume rename so the final
    // file keeps the destination folder's access rules.
    let destination_security = read_windows_file_dacl(destination)?;
    set_windows_file_dacl(source, destination_security.dacl)?;
    match crate::settings::replace_file(source, destination) {
        Ok(()) => Ok(()),
        Err(error) if error.raw_os_error() == Some(ERROR_NOT_SAME_DEVICE as i32) => {
            copy_candidate_to_windows_output(source, destination, destination_security.dacl)
        }
        Err(error) => Err(error),
    }
}

#[cfg(unix)]
fn private_destination_path(destination: &Path) -> std::io::Result<PathBuf> {
    let directory = destination
        .parent()
        .filter(|parent| !parent.as_os_str().is_empty())
        .unwrap_or_else(|| Path::new("."));
    let filename = destination.file_name().ok_or_else(|| {
        std::io::Error::new(
            std::io::ErrorKind::InvalidInput,
            "output path does not name a file",
        )
    })?;
    let protected_directory = private_output_parent(directory)
        .map_err(|error| std::io::Error::new(std::io::ErrorKind::PermissionDenied, error))?;
    Ok(protected_directory.join(filename))
}

#[cfg(unix)]
fn restore_published_permissions(path: &Path, permissions: Option<std::fs::Permissions>) {
    if let Some(permissions) = permissions {
        if let Err(error) = std::fs::set_permissions(path, permissions) {
            vidcord_log(&format!(
                "Could not restore published output permissions; it remains private: {error}"
            ));
        }
    }
}

// ---------------------------------------------------------------------------
pub async fn get_lossless_trim_info(
    _app: AppHandle,
    path: String,
    request_id: Option<u64>,
) -> Result<Arc<serde_json::Value>, String> {
    let generation = start_probe_generation();
    let request_id = request_id.unwrap_or(0);
    crate::ffmpeg::register_lossless_trim_probe(request_id, generation);
    tokio::task::spawn_blocking(move || {
        cancel_superseded_probe_jobs(generation);
        probe_lossless_trim_info(&path, generation).map_err(|error| error.to_string())
    })
    .await
    .map_err(|error| error.to_string())?
}

pub async fn cancel_lossless_trim_probe(request_id: u64) -> Result<(), String> {
    tokio::task::spawn_blocking(move || cancel_lossless_trim_probe_job(request_id))
        .await
        .map_err(|error| error.to_string())
}

// Tauri commands — compression
// ---------------------------------------------------------------------------

#[derive(Clone, serde::Deserialize)]
pub struct CompressOptions {
    pub input_path: String,
    pub output_path: String,
    pub encoder: String,
    pub video_bitrate_k: u32,
    pub source_video_bitrate_k: Option<u32>,
    pub target_size_mb: Option<f64>,
    pub start_time: f64,
    pub end_time: f64,
    pub remove_audio: bool,
    pub audio_track_indices: Option<Vec<usize>>,
    pub audio_normalize: Option<bool>,
    pub audio_merge_tracks: Option<bool>,
    pub crop_aspect_ratio: Option<String>,
    pub output_fps: Option<f64>,
    pub source_fps: Option<f64>,
    pub nominal_rate: Option<f64>,
    pub scale_filter: Option<String>,
    pub source_width: Option<u32>,
    pub source_height: Option<u32>,
    #[cfg(any(windows, target_os = "macos", test))]
    pub source_codec: Option<String>,
    pub source_pix_fmt: Option<String>,
    pub source_color_transfer: Option<String>,
    pub vaapi_device: Option<String>,
    pub gif_mode: bool,
    pub gif_output_format: Option<String>,
    pub lossless_trim: bool,
    pub fallback_output_path: Option<String>,
    pub fallback_target_size_mb: Option<f64>,
}

#[derive(Clone, serde::Deserialize)]
pub struct BatchCompressItem {
    pub id: usize,
    pub opts: CompressOptions,
}

pub struct BatchItemResult {
    pub id: usize,
    pub success: bool,
    pub cancelled: bool,
    pub message: String,
    output_path: Option<String>,
}

struct BatchProgressState {
    total: usize,
    item_durations: HashMap<usize, f64>,
    total_work_seconds: f64,
    started_at: Instant,
    item_percents: HashMap<usize, u32>,
    active: HashSet<usize>,
    completed: HashSet<usize>,
    resource_contention: bool,
}

#[derive(Clone)]
struct BatchProgressContext {
    item_id: usize,
    tracker: Arc<Mutex<BatchProgressState>>,
}

struct BatchProgressUpdate<'a> {
    item_percent: u32,
    phase: &'a str,
    status: &'a str,
    eta: &'a str,
    attempt: Option<usize>,
    attempt_total: Option<usize>,
    encoder: Option<&'a str>,
    video_bitrate_k: Option<u32>,
}

impl BatchProgressState {
    fn new(total: usize) -> Self {
        Self {
            total,
            item_durations: HashMap::new(),
            total_work_seconds: total as f64,
            started_at: Instant::now(),
            item_percents: HashMap::new(),
            active: HashSet::new(),
            completed: HashSet::new(),
            resource_contention: false,
        }
    }

    fn set_item_duration(&mut self, item_id: usize, duration: f64) {
        let duration = if duration.is_finite() && duration > 0.0 {
            duration
        } else {
            1.0
        };
        let previous = self.item_durations.insert(item_id, duration).unwrap_or(1.0);
        self.total_work_seconds += duration - previous;
    }

    fn completed_work_seconds(&self) -> f64 {
        self.item_percents
            .iter()
            .map(|(&item_id, &percent)| {
                let duration = self.item_durations.get(&item_id).copied().unwrap_or(1.0);
                duration * f64::from(percent) / 100.0
            })
            .sum()
    }

    fn estimate_eta(&self, completed_work: f64, fallback: &str) -> String {
        let remaining = (self.total_work_seconds - completed_work).max(0.0);
        if remaining <= 0.0 {
            return fallback.to_string();
        }
        let elapsed = self.started_at.elapsed().as_secs_f64();
        estimate_batch_eta_seconds(self.total_work_seconds, completed_work, elapsed)
            .map(format_eta)
            .unwrap_or_else(|| fallback.to_string())
    }

    /// Returns (aggregate percent, active count, completed count,
    /// completed work seconds). The caller passes the work figure into
    /// `estimate_eta` so one emit computes the aggregate exactly once.
    fn update(
        &mut self,
        item_id: usize,
        item_percent: u32,
        phase: &str,
    ) -> (u32, usize, usize, f64) {
        let item_percent = item_percent.min(100);
        self.item_percents.insert(item_id, item_percent);
        if phase == "encoding" {
            self.active.insert(item_id);
        } else {
            self.active.remove(&item_id);
            self.completed.insert(item_id);
            self.item_percents.insert(item_id, 100);
        }
        let completed_work = self.completed_work_seconds();
        let aggregate = if self.total_work_seconds <= 0.0 {
            0
        } else {
            ((completed_work / self.total_work_seconds) * 100.0)
                .floor()
                .min(100.0) as u32
        };
        (
            aggregate.min(100),
            self.active.len(),
            self.completed.len(),
            completed_work,
        )
    }
}

fn emit_batch_progress(
    app: &AppHandle,
    context: &BatchProgressContext,
    update: BatchProgressUpdate<'_>,
) {
    let (percent, active_count, completed_count, total_count, eta) = {
        let mut tracker = context.tracker.lock().unwrap_or_else(|e| e.into_inner());
        let (percent, active_count, completed_count, completed_work) =
            tracker.update(context.item_id, update.item_percent, update.phase);
        let eta = tracker.estimate_eta(completed_work, update.eta);
        (percent, active_count, completed_count, tracker.total, eta)
    };
    let _ = app.emit(
        "batch-progress",
        serde_json::json!({
            "item_id": context.item_id,
            "item_percent": update.item_percent.min(100),
            "percent": percent,
            "eta": eta,
            "status": update.status,
            "phase": update.phase,
            "active_count": active_count,
            "completed_count": completed_count,
            "total_count": total_count,
            "attempt": update.attempt,
            "attempt_total": update.attempt_total,
            "encoder": update.encoder,
            "video_bitrate_k": update.video_bitrate_k
        }),
    );
}

fn mark_batch_resource_contention(context: &BatchProgressContext) {
    context
        .tracker
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .resource_contention = true;
}

/// Returns encoder-specific preset arguments. Without these, software encoders
/// (libx264/libx265) default to "medium" / "slow" and hardware encoders use
/// conservative built-in defaults — measurably slower than "fast" / "p4" for
/// the same target bitrate. Empty vec falls back to the encoder's default.
fn encoder_preset_args(encoder: &str, size_target: bool) -> Vec<String> {
    match encoder {
        // Size-target jobs pair the preset with a VBV bitrate budget, so
        // the budget, not the preset, sets the delivered size: veryfast
        // measured 1.8x faster than fast at an identical output size.
        // Jobs without a size target keep fast for its quality per bit.
        "libx264" if size_target => vec!["-preset".into(), "veryfast".into()],
        "libx264" | "libx265" => vec!["-preset".into(), "fast".into()],
        // NVENC uses p1 (fastest) .. p7 (slowest). p4 is a balanced default
        // that's still significantly faster than the old "medium" preset.
        "h264_nvenc" | "hevc_nvenc" | "av1_nvenc" => {
            vec!["-preset".into(), "p4".into(), "-tune".into(), "hq".into()]
        }
        // QSV / AMF expose libx264-style named presets.
        "h264_qsv" | "hevc_qsv" | "av1_qsv" => vec!["-preset".into(), "veryfast".into()],
        "h264_amf" | "hevc_amf" | "av1_amf" => {
            vec!["-quality".into(), "speed".into()]
        }
        // VAAPI and videotoolbox don't expose a meaningful -preset; their
        // hardware path is already fast. Leave defaults.
        _ => Vec::new(),
    }
}

struct CompressionAttempt {
    encoder: String,
    video_bitrate_k: u32,
    status: String,
    try_hardware_decode: bool,
}

struct FfmpegRunResult {
    exit_status: std::process::ExitStatus,
    last_lines: std::collections::VecDeque<String>,
    cancelled: bool,
}

/// FFmpeg exits 0 when the selected range contains no frames (a trim at
/// or past the real stream end, or a file shortened after probing),
/// leaving a header-only output. That is a failed run, not a result:
/// the diagnostics name it, and a zero-byte output is never valid.
fn run_produced_empty_output(run: &FfmpegRunResult, output_size: u64) -> bool {
    output_size == 0
        || run
            .last_lines
            .iter()
            .any(|line| line.contains("Output file is empty"))
}

const EMPTY_OUTPUT_MESSAGE: &str = "The selected range produced no video frames. The file may have changed since it was probed, or the range starts at or after the end of the video.";

#[derive(Clone)]
struct FfmpegRunContext {
    attempt_index: usize,
    total_attempts: usize,
    clip_duration: f64,
    job_id: u64,
    emit_progress: bool,
    audio_gains_db: Vec<Option<f64>>,
    batch: Option<BatchProgressContext>,
    /// Whether this pass writes the job's reserved output path. Only a
    /// output pass pays for `+faststart` moov relocation. Preflight samples
    /// are only measured and cannot become the delivered file.
    output_needs_faststart: bool,
    /// Per-encode FFmpeg thread budget while several batch items share the
    /// machine (see `batch_encode_threads`). `None` leaves FFmpeg's own
    /// default thread count in place.
    encode_threads: Option<u32>,
}

pub(crate) fn valid_encoder_name(encoder: &str) -> bool {
    !encoder.is_empty()
        && encoder
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '_')
}

fn valid_output_fps(fps: Option<f64>) -> bool {
    match fps {
        Some(value) => value.is_finite() && value > 0.0 && value <= 1000.0,
        None => true,
    }
}

fn valid_gif_fps(gif_mode: bool, fps: Option<f64>) -> bool {
    !gif_mode || matches!(fps, Some(15.0 | 30.0 | 50.0))
}

fn gif_output_format(opts: &CompressOptions) -> &str {
    match opts.gif_output_format.as_deref() {
        Some("webp") => "webp",
        _ => "gif",
    }
}

fn gif_output_extension(opts: &CompressOptions) -> &str {
    gif_output_format(opts)
}

fn valid_gif_output_format(gif_mode: bool, format: Option<&str>) -> bool {
    !gif_mode || matches!(format, None | Some("gif") | Some("webp"))
}

fn valid_scale_filter(filter: Option<&str>) -> bool {
    let Some(filter) = filter else {
        return true;
    };
    if filter == "scale=trunc(iw/2)*2:trunc(ih/2)*2" || filter == "iw:ih" {
        return true;
    }

    let dimensions = filter.strip_prefix("scale=").unwrap_or(filter);
    let mut parts = dimensions.split(':');
    let (Some(width), Some(height), None) = (parts.next(), parts.next(), parts.next()) else {
        return false;
    };
    [width, height].into_iter().all(|value| {
        value
            .parse::<u32>()
            .is_ok_and(|dimension| (1..=32_768).contains(&dimension))
    })
}

fn valid_vaapi_device(device: Option<&str>) -> bool {
    #[cfg(target_os = "linux")]
    {
        let Some(device) = device else { return true };
        let path = std::path::Path::new(device);
        let Some(name) = path.file_name().and_then(|name| name.to_str()) else {
            return false;
        };
        path.parent() == Some(std::path::Path::new("/dev/dri"))
            && name.strip_prefix("renderD").is_some_and(|suffix| {
                !suffix.is_empty() && suffix.bytes().all(|b| b.is_ascii_digit())
            })
    }
    #[cfg(not(target_os = "linux"))]
    {
        device.is_none()
    }
}

fn valid_crop_aspect_ratio(crop: Option<&str>) -> bool {
    matches!(
        crop,
        None | Some("off")
            | Some("16:9")
            | Some("1:1")
            | Some("9:16")
            | Some("4:3")
            | Some("3:4")
            | Some("4:5")
            | Some("5:4")
    )
}

pub(crate) fn crop_filter_expression(crop: &str) -> Option<String> {
    match crop {
        "1:1" => Some("crop=min(iw\\,ih):min(iw\\,ih)".to_string()),
        "16:9" => Some("crop=w='min(iw\\,ih*16/9)':h='min(ih\\,iw*9/16)'".to_string()),
        "9:16" => Some("crop=w='min(iw\\,ih*9/16)':h='min(ih\\,iw*16/9)'".to_string()),
        "4:3" => Some("crop=w='min(iw\\,ih*4/3)':h='min(ih\\,iw*3/4)'".to_string()),
        "3:4" => Some("crop=w='min(iw\\,ih*3/4)':h='min(ih\\,iw*4/3)'".to_string()),
        "4:5" => Some("crop=w='min(iw\\,ih*4/5)':h='min(ih\\,iw*5/4)'".to_string()),
        "5:4" => Some("crop=w='min(iw\\,ih*5/4)':h='min(ih\\,iw*4/5)'".to_string()),
        _ => None,
    }
}

fn format_fps_filter_value(fps: f64) -> String {
    let mut value = format!("{fps:.3}");
    while value.contains('.') && value.ends_with('0') {
        value.pop();
    }
    if value.ends_with('.') {
        value.pop();
    }
    value
}

/// Cached `ffmpeg -h filter=<name>` probes. Filters like `tonemap` and `zscale`
/// are not guaranteed in every system FFmpeg build, so the compress pipeline
/// never emits a filter the local binary does not have.
struct FilterCacheState {
    results: HashMap<String, bool>,
    in_flight: HashSet<String>,
    generation: u64,
}

static FILTER_CACHE: OnceLock<(Mutex<FilterCacheState>, Condvar)> = OnceLock::new();

fn filter_cache() -> &'static (Mutex<FilterCacheState>, Condvar) {
    FILTER_CACHE.get_or_init(|| {
        (
            Mutex::new(FilterCacheState {
                results: HashMap::new(),
                in_flight: HashSet::new(),
                generation: 0,
            }),
            Condvar::new(),
        )
    })
}

/// Drop every cached filter result. Called after a successful FFmpeg
/// install (via `ffmpeg_available_fresh`), so a `false` probed while FFmpeg
/// was missing or broken does not stick for the rest of the session.
pub fn invalidate_filter_cache() {
    if let Some((cache, ready)) = FILTER_CACHE.get() {
        let mut state = cache.lock().unwrap_or_else(|e| e.into_inner());
        state.results.clear();
        state.generation = state.generation.wrapping_add(1);
        ready.notify_all();
    }
}

/// Upper bound for one filter probe (`ffmpeg -h filter=<name>` runs under
/// a 10 s deadline), so a waiter that is never notified re-checks the
/// cache on this cadence instead of hanging forever.
const FILTER_PROBE_WAIT_TIMEOUT: Duration = Duration::from_secs(15);

/// Owns one in-flight filter probe. Dropping it removes the name from
/// `in_flight` and wakes the waiters, so even a panicked probing thread
/// cannot leave every future HDR encode waiting on a probe that will
/// never finish.
struct FilterProbeGuard {
    name: String,
}

impl Drop for FilterProbeGuard {
    fn drop(&mut self) {
        let (cache, ready) = filter_cache();
        let mut state = cache.lock().unwrap_or_else(|e| e.into_inner());
        state.in_flight.remove(&self.name);
        ready.notify_all();
    }
}

fn ffmpeg_has_filter(name: &str) -> bool {
    let (cache, ready) = filter_cache();
    // Single-flight: the first caller for a name probes while concurrent
    // callers wait on the condvar instead of each spawning the same probe.
    let probe_generation = {
        let mut state = cache.lock().unwrap_or_else(|e| e.into_inner());
        loop {
            if let Some(hit) = state.results.get(name) {
                return *hit;
            }
            if !state.in_flight.contains(name) {
                state.in_flight.insert(name.to_string());
                break state.generation;
            }
            // Bounded wait with a re-check loop: after each timeout the
            // loop re-reads the cache and the in-flight set, so a waiter
            // whose prober died without notifying still makes progress
            // (it becomes the next prober once the guard clears the slot).
            let (guard, _wait_result) = ready
                .wait_timeout(state, FILTER_PROBE_WAIT_TIMEOUT)
                .unwrap_or_else(|e| e.into_inner());
            state = guard;
        }
    };
    let _probe_guard = FilterProbeGuard {
        name: name.to_string(),
    };
    #[allow(unused_mut)]
    let mut cmd = Command::new("ffmpeg");
    cmd.args(["-hide_banner", "-h", &format!("filter={name}")]);
    configure_ffmpeg_command(&mut cmd);
    #[cfg(target_os = "windows")]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(0x08000000);
    }
    let available = crate::gpu::spawn_captured_command(&mut cmd)
        .and_then(|child| child.wait_for_output(Duration::from_secs(10)))
        .map(|output| {
            output.is_some_and(|o| {
                filter_help_reports_available(o.status.success(), &o.stdout, &o.stderr)
            })
        })
        .unwrap_or(false);
    let mut state = cache.lock().unwrap_or_else(|e| e.into_inner());
    if state.generation == probe_generation {
        state.results.insert(name.to_string(), available);
    }
    drop(state);
    // `_probe_guard` drops here, clearing `in_flight` and waking waiters
    // only after the result above is visible in the cache.
    available
}

fn filter_help_reports_available(status_success: bool, stdout: &[u8], stderr: &[u8]) -> bool {
    status_success
        && !String::from_utf8_lossy(stdout).contains("Unknown filter")
        && !String::from_utf8_lossy(stderr).contains("Unknown filter")
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct ColorNormalization {
    filter: String,
    tags_bt709: bool,
}

pub fn can_preview_hdr(data: &serde_json::Value) -> bool {
    matches!(
        data["color_transfer"].as_str(),
        Some("smpte2084" | "arib-std-b67")
    ) && data["color_primaries"] == "bt2020"
        && data["color_space"] == "bt2020nc"
        && ffmpeg_has_filter("tonemap")
        && ffmpeg_has_filter("zscale")
}

// Scale inside zscale so preview never needs a full-resolution float RGB buffer.
// 4:4:4 allows odd preview dimensions without changing the raw pipe stride.
pub fn hdr_filter(preview: Option<[usize; 2]>, output: &str) -> String {
    let scale = preview
        .map(|[w, h]| format!("w={w}:h={h}:f=bilinear:"))
        .unwrap_or_default();
    format!("zscale={scale}t=linear:npl=100,format=gbrpf32le,tonemap=hable:desat=0,zscale=p=bt709:t=bt709:m=bt709:r=tv,format={output}")
}

fn has_hdr_color_transfer(opts: &CompressOptions) -> bool {
    matches!(
        opts.source_color_transfer.as_deref(),
        Some("smpte2084") | Some("arib-std-b67")
    )
}

/// Downconvert deep-color sources, and tone-map HDR to SDR BT.709 when the
/// system FFmpeg has both required filters. A plain format conversion does
/// not change color space, so it must keep the source color tags.
fn color_normalization_filter(
    opts: &CompressOptions,
    tonemap_available: bool,
    zscale_available: bool,
) -> Option<ColorNormalization> {
    let pix_fmt = opts.source_pix_fmt.as_deref().unwrap_or("");
    let deep_color = pix_fmt.contains("10") || pix_fmt.contains("12");
    let hdr = has_hdr_color_transfer(opts);
    if !deep_color && !hdr {
        return None;
    }

    if hdr && tonemap_available && zscale_available {
        return Some(ColorNormalization {
            filter: hdr_filter(None, "yuv420p"),
            tags_bt709: true,
        });
    }

    // Keep color metadata when FFmpeg cannot perform a proper HDR transfer.
    // The tonemap filter requires linear floating-point input; using it alone
    // can fail or produce incorrect colors.
    Some(ColorNormalization {
        filter: "format=yuv420p".to_string(),
        tags_bt709: false,
    })
}

#[cfg(test)]
fn video_filter_for_encoder(opts: &CompressOptions, encoder: &str) -> Option<String> {
    let color = color_normalization_filter(opts, false, false);
    video_filter_for_encoder_with_color(opts, encoder, color.as_ref())
}

fn video_filter_for_encoder_with_color(
    opts: &CompressOptions,
    encoder: &str,
    color: Option<&ColorNormalization>,
) -> Option<String> {
    let mut filters = Vec::new();
    let fps_filter = opts
        .output_fps
        .map(|fps| format!("fps={}", format_fps_filter_value(fps)));
    let downsample_before_color = color.is_some()
        && matches!((opts.output_fps, opts.source_fps), (Some(output), Some(source))
            if source.is_finite() && output < source);
    // Drop frames before converting them on a downsample. Color still runs
    // before crop and scale, which rely on the converted pixel format.
    if downsample_before_color {
        filters.extend(fps_filter.iter().cloned());
    }
    if let Some(color) = color {
        filters.push(color.filter.clone());
    }
    let has_crop = opts
        .crop_aspect_ratio
        .as_deref()
        .is_some_and(|crop| crop != "off");
    if let Some(crop_expr) = opts
        .crop_aspect_ratio
        .as_deref()
        .and_then(crop_filter_expression)
    {
        filters.push(crop_expr);
    }
    if !downsample_before_color {
        filters.extend(fps_filter);
    }

    if encoder.ends_with("_vaapi") {
        filters.extend(["format=nv12".to_string(), "hwupload".to_string()]);
        if let Some(filter) = opts.scale_filter.as_deref() {
            let scale = filter.strip_prefix("scale=").unwrap_or(filter);
            filters.push(format!("scale_vaapi={scale}"));
        } else if source_dimensions_need_even_fix(opts) || has_crop {
            filters.push("scale_vaapi=trunc(iw/2)*2:trunc(ih/2)*2".into());
        }
    } else if let Some(filter) = opts.scale_filter.as_deref() {
        filters.push(if filter.contains('=') {
            filter.to_string()
        } else {
            format!("scale={filter}")
        });
    } else if source_dimensions_need_even_fix(opts) || has_crop {
        filters.push("scale=trunc(iw/2)*2:trunc(ih/2)*2".into());
    }
    (!filters.is_empty()).then(|| filters.join(","))
}

fn source_dimensions_need_even_fix(opts: &CompressOptions) -> bool {
    match (opts.source_width, opts.source_height) {
        (Some(width), Some(height)) if width > 0 && height > 0 => width % 2 != 0 || height % 2 != 0,
        _ => true,
    }
}

fn gif_visual_filter(opts: &CompressOptions, attempt: &CompressionAttempt) -> (String, u32) {
    let crop_prefix = opts
        .crop_aspect_ratio
        .as_deref()
        .and_then(crop_filter_expression)
        .map(|c| format!("{c},"))
        .unwrap_or_default();
    let retry_quality = (attempt.video_bitrate_k as f64 / opts.video_bitrate_k.max(1) as f64)
        .clamp(0.04, 1.0)
        .sqrt();
    let fps = opts.output_fps.unwrap_or(15.0);
    let temporal_quality = (15.0 / fps).sqrt().clamp(0.5, 1.0);
    let dimension_scale = retry_quality * temporal_quality;
    let colors = (256.0 * retry_quality).round().clamp(32.0, 256.0) as u32;
    let scale = opts
        .scale_filter
        .as_deref()
        .and_then(|filter| filter.strip_prefix("scale="))
        .and_then(|dimensions| {
            let (width, height) = dimensions.split_once(':')?;
            let width = width.parse::<u32>().ok()?;
            let height = height.parse::<u32>().ok()?;
            let scaled_width = ((width as f64 * dimension_scale).round() as u32).max(2) & !1;
            let scaled_height = ((height as f64 * dimension_scale).round() as u32).max(2) & !1;
            Some(format!("scale={scaled_width}:{scaled_height}:flags=lanczos"))
        })
        .unwrap_or_else(|| {
            format!(
                "scale=trunc(iw*{dimension_scale:.4}/2)*2:trunc(ih*{dimension_scale:.4}/2)*2:flags=lanczos"
            )
        });

    (
        format!("{crop_prefix}fps={},{scale}", format_fps_filter_value(fps)),
        colors,
    )
}

fn webp_quality(opts: &CompressOptions, attempt: &CompressionAttempt) -> u32 {
    let retry_quality = (attempt.video_bitrate_k as f64 / opts.video_bitrate_k.max(1) as f64)
        .clamp(0.04, 1.0)
        .sqrt();
    (78.0 * retry_quality).round().clamp(20.0, 78.0) as u32
}

fn gif_palette_filter(opts: &CompressOptions, attempt: &CompressionAttempt) -> String {
    let (visual, colors) = gif_visual_filter(opts, attempt);
    format!("{visual},palettegen=max_colors={colors}:stats_mode=diff")
}

fn gif_filter(opts: &CompressOptions, attempt: &CompressionAttempt) -> String {
    let (visual, _) = gif_visual_filter(opts, attempt);
    format!("[0:v:0]{visual}[gif_source];[gif_source][1:v]paletteuse=dither=sierra2_4a:diff_mode=rectangle[gif]")
}

const SIZE_RETRY_LIMIT_PER_ENCODER: usize = 2;
/// The one safety factor for size-target bitrate decisions, owned here in
/// the backend. Every adaptive adjustment (the preflight estimate and the
/// post-encode retries, up or down) scales the measured size ratio by this
/// factor, so the next encode aims at 95% of the target: as full as
/// possible without overshooting. The frontend sends the unshrunk budget
/// and the preflight projection carries no margin of its own, so this is
/// the only margin in the size pipeline.
const SIZE_TARGET_SAFETY: f64 = 0.95;
/// Fill level at which a size-target attempt is accepted as the best fit
/// instead of paying for a refinement encode. The refinement used to
/// trigger under 95% of the target, but benchmarking showed its output was
/// discarded every time: delivered size barely responds to a small bitrate
/// step once the VBV ceiling is set, so the extra pass bought nothing.
/// First attempts on the measured content land at 87-88% of the target, so
/// the accept line sits at 85%: genuine misses still refine, the usual
/// best fit does not pay for a second encode.
const UNDERFILL_RETRY_THRESHOLD: f64 = 0.85;
const LOSSLESS_FASTSTART_MAX_INPUT_BYTES: u64 = 256 * 1024 * 1024;
// A second FFmpeg launch and encoder initialization can dominate short
// clips. Go straight to the real output and keep the measured-size retries.
const SIZE_PREFLIGHT_MIN_DURATION_SECONDS: f64 = 30.0;
const SIZE_PREFLIGHT_SAMPLE_SECONDS: f64 = 4.0;
/// A preflight sample only pays for itself when it is a small slice of the
/// clip; at or below this share of the duration it replaces full re-encodes.
const SIZE_PREFLIGHT_MAX_SAMPLE_SHARE: f64 = 0.15;
const GIF_PREFLIGHT_INITIAL_SECONDS: f64 = 1.0;
const GIF_PREFLIGHT_EXTENDED_SECONDS: f64 = 3.0;
const GIF_PREFLIGHT_UNCERTAINTY_LOW: f64 = 0.80;
const GIF_PREFLIGHT_UNCERTAINTY_HIGH: f64 = 1.25;
static GIF_PREFLIGHT_COUNTER: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);

fn should_use_lossless_faststart(input_size: Option<u64>) -> bool {
    input_size
        .map(|size| size <= LOSSLESS_FASTSTART_MAX_INPUT_BYTES)
        .unwrap_or(true)
}

/// `+faststart` makes the MP4 muxer re-read and rewrite the finished file
/// to move the moov atom up front: a full extra read+write of the output.
/// All full output attempts need it because a refinement candidate can be
/// published as the delivered file. Preflight samples are only measured and
/// do not need relocation. Lossless has its own size-based gate.
fn should_apply_faststart(opts: &CompressOptions, output_needs_faststart: bool) -> bool {
    output_needs_faststart
        && !opts.lossless_trim
        && !opts.gif_mode
        && is_mp4_output(&opts.output_path)
}

fn is_mp4_output(path: &str) -> bool {
    Path::new(path)
        .extension()
        .and_then(|extension| extension.to_str())
        .is_some_and(|extension| extension.eq_ignore_ascii_case("mp4"))
}

#[cfg(any(target_os = "macos", test))]
fn acl_text_has_allow_entry(text: &str) -> bool {
    text.split(|character: char| character == ':' || character.is_ascii_whitespace())
        .any(|token| token == "allow")
}

#[cfg(target_os = "macos")]
fn has_allow_extended_acl(path: &Path) -> bool {
    use std::ffi::{CStr, CString};
    use std::os::unix::ffi::OsStrExt;

    #[link(name = "System")]
    extern "C" {
        fn acl_get_file(path: *const libc::c_char, acl_type: libc::c_int) -> *mut libc::c_void;
        fn acl_to_text(acl: *mut libc::c_void, length: *mut libc::ssize_t) -> *mut libc::c_char;
        fn acl_free(object: *mut libc::c_void) -> libc::c_int;
    }

    const ACL_TYPE_EXTENDED: libc::c_int = 0x0000_0100;

    let Ok(path) = CString::new(path.as_os_str().as_bytes()) else {
        return true;
    };
    // Apple reports ENOENT when a filesystem object has no extended ACL.
    // Treat every other lookup failure as unsafe so ACL support failures
    // cannot make an unverified output directory appear private.
    let acl = unsafe { acl_get_file(path.as_ptr(), ACL_TYPE_EXTENDED) };
    if acl.is_null() {
        return std::io::Error::last_os_error().raw_os_error() != Some(libc::ENOENT);
    }

    let acl_text = unsafe { acl_to_text(acl, std::ptr::null_mut()) };
    let has_allow = if acl_text.is_null() {
        true
    } else {
        let text = unsafe { CStr::from_ptr(acl_text) }.to_string_lossy();
        let has_allow = acl_text_has_allow_entry(&text);
        unsafe {
            acl_free(acl_text.cast());
        }
        has_allow
    };
    unsafe {
        acl_free(acl);
    }
    // Reject allow ACEs, including inherited grants that could make a
    // future staged file readable or replaceable. Deny-only ACLs remain
    // compatible with the mode and ownership checks above.
    has_allow
}

/// True when every ancestor (and the path itself) is owned by this user or
/// root, is not group/world-writable unless sticky, and carries no macOS
/// allow ACL that would make a future child readable by someone else.
#[cfg(unix)]
pub(crate) fn parent_protects_entries(path: &Path) -> bool {
    use std::os::unix::fs::{MetadataExt, PermissionsExt};

    let absolute = if path.is_absolute() {
        path.to_path_buf()
    } else {
        let Ok(current_dir) = std::env::current_dir() else {
            return false;
        };
        current_dir.join(path)
    };
    let mut current = PathBuf::new();
    let effective_uid = unsafe { libc::geteuid() };
    for component in absolute.components() {
        match component {
            std::path::Component::CurDir => continue,
            component => current.push(component.as_os_str()),
        }
        let Ok(metadata) = std::fs::metadata(&current) else {
            return false;
        };
        if metadata.uid() != effective_uid && metadata.uid() != 0 {
            return false;
        }
        let mode = metadata.permissions().mode();
        if mode & 0o022 != 0 && mode & 0o1000 == 0 {
            return false;
        }
        #[cfg(target_os = "macos")]
        if has_allow_extended_acl(&current) {
            return false;
        }
    }
    true
}

#[cfg(unix)]
fn private_output_parent(preferred: &Path) -> Result<PathBuf, String> {
    let resolved = std::fs::canonicalize(preferred)
        .map_err(|error| format!("Could not resolve temporary path parent: {error}"))?;
    if parent_protects_entries(&resolved) {
        return Ok(resolved);
    }
    Err("A temporary path ancestor can be changed by other users.".to_string())
}

#[cfg(not(unix))]
fn private_output_parent(_preferred: &Path) -> Result<PathBuf, String> {
    // Keep FFmpeg candidates in the user's application cache, whose ACL is
    // inherited from the per-user profile. Cross-volume publication fails
    // closed rather than staging a replaceable sibling path.
    let directory = dirs::cache_dir()
        .ok_or_else(|| "Could not locate the per-user cache directory.".to_string())?
        .join("vidcord")
        .join("tmp");
    std::fs::create_dir_all(&directory)
        .map_err(|error| format!("Could not prepare private temporary output: {error}"))?;
    Ok(directory)
}

struct TemporaryOutput {
    path: PathBuf,
    private_directory: Option<PathBuf>,
}

impl TemporaryOutput {
    fn create(extension: &str) -> Result<Self, String> {
        use std::sync::atomic::Ordering;

        let directory_parent = private_output_parent(&std::env::temp_dir())?;
        for _ in 0..32 {
            let suffix = GIF_PREFLIGHT_COUNTER.fetch_add(1, Ordering::Relaxed);
            let directory =
                directory_parent.join(format!("vidcord-preflight-{}-{suffix}", std::process::id()));
            #[allow(unused_mut)]
            let mut builder = std::fs::DirBuilder::new();
            #[cfg(unix)]
            {
                use std::os::unix::fs::DirBuilderExt;
                builder.mode(0o700);
            }
            match builder.create(&directory) {
                Ok(()) => {}
                Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => continue,
                Err(error) => {
                    return Err(format!(
                        "Could not prepare private temporary output: {error}"
                    ));
                }
            }

            let path = directory.join(format!("sample.{extension}"));
            let mut options = std::fs::OpenOptions::new();
            options.write(true).create_new(true);
            #[cfg(unix)]
            {
                use std::os::unix::fs::OpenOptionsExt;
                options.mode(0o600);
            }
            match options.open(&path) {
                Ok(file) => {
                    drop(file);
                    return Ok(Self {
                        path,
                        private_directory: Some(directory),
                    });
                }
                Err(error) => {
                    let _ = std::fs::remove_dir(&directory);
                    return Err(format!("Could not reserve temporary output: {error}"));
                }
            }
        }
        Err("Could not choose a private temporary output directory.".to_string())
    }

    fn create_sibling(output_path: &str) -> Result<Self, String> {
        use std::sync::atomic::Ordering;

        let output_path = Path::new(output_path);
        let directory = output_path
            .parent()
            .filter(|parent| !parent.as_os_str().is_empty())
            .unwrap_or_else(|| Path::new("."));
        let extension = output_path
            .extension()
            .and_then(|extension| extension.to_str())
            .filter(|extension| !extension.is_empty())
            .unwrap_or("mp4");
        let directory = match private_output_parent(directory) {
            Ok(directory) => directory,
            Err(_) => private_output_parent(&std::env::temp_dir())?,
        };
        for _ in 0..32 {
            let suffix = GIF_PREFLIGHT_COUNTER.fetch_add(1, Ordering::Relaxed);
            let private_directory =
                directory.join(format!(".vidcord-attempt-{}-{suffix}", std::process::id()));
            #[allow(unused_mut)]
            let mut builder = std::fs::DirBuilder::new();
            #[cfg(unix)]
            {
                use std::os::unix::fs::DirBuilderExt;
                builder.mode(0o700);
            }
            match builder.create(&private_directory) {
                Ok(()) => {}
                Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => continue,
                Err(error) => {
                    return Err(format!(
                        "Could not prepare private encoding attempt directory: {error}"
                    ));
                }
            }

            let path = private_directory.join(format!("sample.{extension}"));
            let mut options = std::fs::OpenOptions::new();
            options.write(true).create_new(true);
            #[cfg(unix)]
            {
                use std::os::unix::fs::OpenOptionsExt;
                options.mode(0o600);
            }
            match options.open(&path) {
                Ok(file) => {
                    drop(file);
                    return Ok(Self {
                        path,
                        private_directory: Some(private_directory),
                    });
                }
                Err(error) => {
                    let _ = std::fs::remove_dir(&private_directory);
                    return Err(format!(
                        "Could not reserve an encoding attempt file: {error}"
                    ));
                }
            }
        }
        Err("Could not choose a temporary encoding filename.".to_string())
    }

    fn as_string(&self) -> String {
        self.path.to_string_lossy().into_owned()
    }

    fn as_path(&self) -> &Path {
        &self.path
    }
}

impl Drop for TemporaryOutput {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.path);
        if let Some(directory) = &self.private_directory {
            let _ = std::fs::remove_dir(directory);
        }
    }
}

// Hardware decode plans retain the same encoder on software decode retry.
// VideoToolbox downloads NV12 to keep the normal software scaler.
#[cfg(target_os = "macos")]
fn av1_hardware_available() -> bool {
    #[link(name = "VideoToolbox", kind = "framework")]
    unsafe extern "C" {
        fn VTIsHardwareDecodeSupported(codec: u32) -> u8;
    }
    static SUPPORTED: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    // SAFETY: this query takes only the CoreMedia AV1 FourCC by value.
    *SUPPORTED
        .get_or_init(|| unsafe { VTIsHardwareDecodeSupported(u32::from_be_bytes(*b"av01")) != 0 })
}

struct DeviceGraph {
    device: &'static str,
    filter: Option<String>,
}

fn device_graph(opts: &CompressOptions, encoder: &str) -> Option<DeviceGraph> {
    if opts.lossless_trim
        || opts.gif_mode
        || opts.crop_aspect_ratio.as_deref().unwrap_or("off") != "off"
        || source_dimensions_need_even_fix(opts)
        || !matches!(opts.source_pix_fmt.as_deref(), Some("yuv420p" | "nv12"))
        || color_normalization_filter(opts, false, false).is_some()
    {
        return None;
    }
    let (device, scaler) = match encoder.rsplit('_').next()? {
        // Download decoded NV12 before the ordinary software scaler. Keep
        // libx264, its input pixel format and rate control unchanged. On
        // low-bitrate captures dav1d beats the GPU readback cost, especially
        // when a trim requires decoding from an earlier keyframe.
        #[cfg(windows)]
        "libx264"
            if opts.source_codec.as_deref() == Some("av1")
                && opts.source_pix_fmt.as_deref() == Some("yuv420p")
                && opts.source_height.is_some_and(|h| h >= 1080)
                && opts
                    .source_video_bitrate_k
                    .is_some_and(|kbps| kbps >= 8_000)
                && opts.scale_filter.is_some() =>
        {
            ("d3d11va", "scale")
        }
        // For large, high-bitrate scaled AV1 jobs, offload decode even
        // when x264 encodes. Short clips rarely amortize device startup.
        #[cfg(target_os = "macos")]
        "libx264"
            if opts.source_codec.as_deref() == Some("av1")
                && opts.source_pix_fmt.as_deref() == Some("yuv420p")
                && opts.source_height.is_some_and(|h| h >= 1080)
                && opts.source_video_bitrate_k.is_some_and(|k| k >= 8_000)
                && opts.end_time - opts.start_time >= 1.0
                && opts.scale_filter.is_some()
                && av1_hardware_available() =>
        {
            ("videotoolbox", "scale")
        }
        #[cfg(target_os = "macos")]
        "videotoolbox"
            if opts.source_codec.as_deref() == Some("av1")
                && opts.source_pix_fmt.as_deref() == Some("yuv420p")
                && av1_hardware_available() =>
        {
            ("videotoolbox", "scale")
        }
        "amf" => ("amf", "vpp_amf"),
        "nvenc" => ("cuda", "scale_cuda"),
        "qsv" => ("qsv", "scale_qsv"),
        "vaapi" if opts.vaapi_device.is_some() => ("vaapi", "scale_vaapi"),
        _ => return None,
    };
    // Only VideoToolbox returns CPU frames for the ordinary fps + scale
    // chain here. Keep every other device and frame duplication on its old path.
    if let Some(output) = opts.output_fps {
        if device != "videotoolbox"
            || opts.scale_filter.is_none()
            || !valid_output_fps(Some(output))
            || !opts
                .source_fps
                .is_some_and(|fps| fps.is_finite() && fps > output)
        {
            return None;
        }
    }
    let filter = if let Some(scale) = &opts.scale_filter {
        let (w, h) = scale
            .strip_prefix("scale=")
            .unwrap_or(scale)
            .split_once(':')?;
        let (w, h) = (w.parse::<u32>().ok()?, h.parse::<u32>().ok()?);
        if w == 0 || h == 0 || (w | h) & 1 != 0 {
            return None;
        }
        if device == "d3d11va" {
            Some(format!("format=yuv420p,scale={w}:{h}"))
        } else if device == "videotoolbox" {
            let fps = opts
                .output_fps
                .map(|rate| format!("fps={},", format_fps_filter_value(rate)))
                .unwrap_or_default();
            // Give the CPU scaler the same planar input as software AV1 decode.
            let planar = if encoder == "libx264" {
                "format=yuv420p,"
            } else {
                ""
            };
            Some(format!("{fps}{planar}scale={w}:{h},format=yuv420p"))
        } else {
            Some(format!("{scaler}=w={w}:h={h}:format=nv12"))
        }
    } else {
        None
    };
    Some(DeviceGraph { device, filter })
}

// For unscaled AVC, decoding and encoding can compete for the same
// hardware engine. Keep the AMF encoder and split work on larger CPUs.
// Never change a scaler, color conversion, batch budget or software retry.
#[cfg(any(windows, test))]
fn split_avc_decode(opts: &CompressOptions, encoder: &str, cores: usize) -> Option<u32> {
    if encoder != "h264_amf"
        || opts.source_codec.as_deref() != Some("h264")
        || opts.source_pix_fmt.as_deref() != Some("yuv420p")
        || opts.scale_filter.is_some()
        || cores < 12
    {
        return None;
    }
    match (opts.source_width?, opts.source_height?) {
        (1..=1920, 1..=1080) => Some(4),
        (1..=3840, 1..=2160) if cores >= 16 => Some(4),
        _ => None,
    }
}

// Keep CPU decode from filling a second full-size frame thread pool
// alongside scaling and x264. Leave batch and hardware fallback budgets alone.
#[cfg(any(windows, test))]
fn limit_avc_decode(opts: &CompressOptions, cores: usize) -> bool {
    cores >= 16
        && opts.encoder == "libx264"
        && !opts.lossless_trim
        && !opts.gif_mode
        && opts.source_codec.as_deref() == Some("h264")
        && opts.source_pix_fmt.as_deref() == Some("yuv420p")
        && matches!(
            (opts.source_width, opts.source_height),
            (Some(1..=1920), Some(1..=1080))
        )
        && opts.scale_filter.is_some()
}

fn resident_export(opts: &CompressOptions, encoder: &str) -> Option<DeviceGraph> {
    if std::env::var_os("VIDCORD_SOFTWARE_EXPORT").is_none() {
        device_graph(opts, encoder)
    } else {
        None
    }
}

fn supports_auto_hardware_decode(opts: &CompressOptions, encoder: &str) -> bool {
    if resident_export(opts, encoder).is_some() {
        return true;
    }
    encoder != "libx264"
        && encoder != "gif"
        && encoder != "libwebp_anim"
        && !encoder.ends_with("_vaapi")
        && !opts.lossless_trim
        && opts.crop_aspect_ratio.as_deref().unwrap_or("off") == "off"
        && opts.output_fps.is_none()
        && opts.scale_filter.is_none()
        && !source_dimensions_need_even_fix(opts)
        && !cfg!(any(target_os = "windows", target_os = "macos"))
}

const HARDWARE_DECODE_SMOKE_TEST_TIMEOUT: Duration = Duration::from_secs(10);
const MAX_CACHED_HARDWARE_DECODE_TESTS: usize = 32;
static HARDWARE_DECODE_SMOKE_TESTS: Mutex<VecDeque<(ProbeCacheKey, bool)>> =
    Mutex::new(VecDeque::new());

fn hardware_decode_smoke_test_args(input_path: &str) -> Vec<String> {
    vec![
        "-hide_banner".into(),
        "-loglevel".into(),
        "error".into(),
        "-nostdin".into(),
        "-hwaccel".into(),
        "auto".into(),
        "-i".into(),
        ffmpeg_path_arg(input_path),
        "-frames:v".into(),
        "1".into(),
        "-an".into(),
        "-sn".into(),
        "-f".into(),
        "null".into(),
        "-".into(),
    ]
}

/// One-frame `-hwaccel auto` decode probe, modelled on the one-frame
/// encoder validation in `ffmpeg::encoders`: bounded through
/// `spawn_captured_command` with a finite deadline and output cap, and no
/// job registration because it decodes a single frame. Some drivers only
/// fail when the first frame is submitted, so decoding one frame to the
/// null muxer exercises the same initialisation the real encode would hit.
fn hardware_decode_initializes(input_path: &str) -> bool {
    #[allow(unused_mut)]
    let mut cmd = Command::new("ffmpeg");
    cmd.args(hardware_decode_smoke_test_args(input_path))
        .stdin(Stdio::null());
    configure_ffmpeg_command(&mut cmd);
    #[cfg(target_os = "windows")]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(0x08000000);
    }
    match crate::gpu::spawn_captured_command(&mut cmd)
        .and_then(|child| child.wait_for_output(HARDWARE_DECODE_SMOKE_TEST_TIMEOUT))
    {
        Ok(Some(output)) => output.status.success(),
        Ok(None) => {
            vidcord_log("Hardware decode smoke test timed out");
            false
        }
        Err(error) => {
            vidcord_log(&format!(
                "Hardware decode smoke test failed to run: {error}"
            ));
            false
        }
    }
}

/// Reuse recent decode probes while the source file is unchanged. Keep
/// filesystem checks and the FFmpeg process off the async command pool.
async fn hardware_decode_available(input_path: &str) -> bool {
    let path = input_path.to_string();
    tokio::task::spawn_blocking(move || {
        let key = probe_cache_key(&path);
        if let Some(key) = &key {
            let cache = HARDWARE_DECODE_SMOKE_TESTS
                .lock()
                .unwrap_or_else(|e| e.into_inner());
            if let Some((_, verdict)) = cache.iter().find(|(cached, _)| cached == key) {
                return *verdict;
            }
        }

        let verdict = hardware_decode_initializes(&path);
        if !verdict {
            vidcord_log(
                "Hardware decode smoke test failed; encoding with software decode for this input",
            );
        }
        if let Some(key) = key {
            let mut cache = HARDWARE_DECODE_SMOKE_TESTS
                .lock()
                .unwrap_or_else(|e| e.into_inner());
            if !cache.iter().any(|(cached, _)| cached == &key) {
                if cache.len() == MAX_CACHED_HARDWARE_DECODE_TESTS {
                    cache.pop_front();
                }
                cache.push_back((key, verdict));
            }
        }
        verdict
    })
    .await
    .unwrap_or(false)
}

fn initial_attempt(opts: &CompressOptions) -> CompressionAttempt {
    let encoder = if opts.gif_mode {
        if gif_output_format(opts) == "webp" {
            "libwebp_anim".into()
        } else {
            "gif".into()
        }
    } else {
        opts.encoder.clone()
    };
    CompressionAttempt {
        try_hardware_decode: supports_auto_hardware_decode(opts, &encoder),
        encoder,
        video_bitrate_k: opts.video_bitrate_k.max(100),
        status: if opts.gif_mode {
            if gif_output_format(opts) == "webp" {
                "Creating animated WebP...".into()
            } else {
                "Creating GIF...".into()
            }
        } else {
            "Compressing...".into()
        },
    }
}

fn max_adaptive_attempts(opts: &CompressOptions, has_target: bool) -> usize {
    if opts.gif_mode {
        return if has_target { 4 } else { 1 };
    }
    // A hardware selection has two encoder phases: the requested encoder and
    // a CPU fallback. Each phase gets its initial encode, and target-size jobs
    // get the same bounded number of size-correction retries per encoder.
    // Deriving the cap from that policy keeps it aligned with
    // `next_oversize_attempt` instead of silently discarding its final CPU
    // retry.
    let encoder_phases = if opts.encoder == "libx264" { 1 } else { 2 };
    let attempts_per_encoder = if has_target {
        1 + SIZE_RETRY_LIMIT_PER_ENCODER
    } else {
        1
    };
    encoder_phases * attempts_per_encoder
        + usize::from(supports_auto_hardware_decode(opts, &opts.encoder))
}

/// Start of a size preflight sample: the middle of the clip, where the
/// content is closest to the full-clip average (the GIF preflight samples
/// the same window). A head-of-file sample over-projects whenever the
/// opening seconds encode hotter than the clip as a whole.
fn preflight_sample_start(clip_start: f64, clip_duration: f64, sample_duration: f64) -> f64 {
    clip_start + ((clip_duration - sample_duration) * 0.5).max(0.0)
}

/// Project a preflight sample's size to the full clip. The projection is
/// deliberately margin-free: SIZE_TARGET_SAFETY is applied once, when the
/// projection is turned into a bitrate decision.
fn projected_size_from_sample(sample_bytes: u64, sample_duration: f64, clip_duration: f64) -> u64 {
    if sample_duration <= 0.0 || !sample_duration.is_finite() || !clip_duration.is_finite() {
        return sample_bytes;
    }
    (sample_bytes as f64 * clip_duration / sample_duration)
        .ceil()
        .min(u64::MAX as f64) as u64
}

/// Sample length for a size preflight: an eighth of the clip, clamped to
/// 1-4 s, so short clips get a proportionally short sample instead of
/// skipping the preflight entirely.
fn preflight_sample_seconds(clip_duration: f64) -> f64 {
    if !clip_duration.is_finite() || clip_duration <= 0.0 {
        return 0.0;
    }
    (clip_duration * 0.125).clamp(1.0, SIZE_PREFLIGHT_SAMPLE_SECONDS)
}

fn should_preflight_standard_size(
    opts: &CompressOptions,
    target_bytes: Option<u64>,
    clip_duration: f64,
) -> bool {
    let Some(target) = target_bytes else {
        return false;
    };
    // When already capped at source rate, a sample cannot increase quality.
    // Skip the extra encode if even the full video budget plus a two-second
    // VBV burst and all AAC tracks leave at least a quarter of the target free.
    // The real output still goes through all size checks and adaptive retries.
    if opts.source_video_bitrate_k == Some(opts.video_bitrate_k) {
        let tracks = if opts.remove_audio {
            0
        } else if should_merge_audio(opts) {
            1
        } else {
            opts.audio_track_indices.as_ref().map_or(1, Vec::len)
        };
        let video = opts.video_bitrate_k as f64 * (clip_duration + 2.);
        let audio = tracks as f64 * 128. * clip_duration;
        if (video + audio) * 125. <= target as f64 * 0.75 {
            return false;
        }
    }
    !opts.gif_mode
        && !opts.lossless_trim
        && (clip_duration >= SIZE_PREFLIGHT_MIN_DURATION_SECONDS
            || short_high_rate_sample(opts, clip_duration))
        && preflight_sample_seconds(clip_duration)
            <= clip_duration * SIZE_PREFLIGHT_MAX_SAMPLE_SHARE
}

// Only pay for a short sample on expensive, highly compressed x264 jobs.
// A source at least eight times the requested video rate has as many bits
// in the sample window as the entire output budget. Ordinary short clips
// keep their single-pass path.
fn short_high_rate_sample(opts: &CompressOptions, duration: f64) -> bool {
    opts.encoder == "libx264"
        && duration >= 8.
        && opts
            .output_fps
            .or(opts.source_fps)
            .is_some_and(|fps| fps * duration >= 600.)
        && opts
            .source_video_bitrate_k
            .is_some_and(|source| u64::from(source) >= 8 * u64::from(opts.video_bitrate_k))
}

// A short x264 sample includes the startup burst. Extrapolating that burst
// across the entire clip would overcorrect and lose detail. Reserve only
// the measured excess bytes once, capped at 2% of the initial rate.
fn sample_bitrate(current: u32, target: u64, projected: u64, duration: f64) -> u32 {
    if duration >= SIZE_PREFLIGHT_MIN_DURATION_SECONDS {
        return adaptive_bitrate_for_oversize(current, target, projected);
    }
    let excess =
        projected.saturating_sub(target) as f64 * preflight_sample_seconds(duration) / duration;
    let adjustment = (excess / target as f64).min(0.02);
    ((current as f64 * (1. - adjustment)).ceil() as u32).max(100)
}

// Some replay recordings report the timestamp clock (e.g. 1 MHz) as
// r_frame_rate. VAAPI uses that rate to budget bits per frame.
fn vaapi_rate_override(opts: &CompressOptions, encoder: &str) -> Option<f64> {
    if encoder.ends_with("_vaapi")
        && opts.output_fps.is_none()
        && opts.nominal_rate? > 1000.0
        && valid_output_fps(opts.source_fps)
    {
        return opts.source_fps;
    }
    None
}

fn target_rate_control_args(encoder: &str, bitrate_k: u32, has_target: bool) -> Vec<String> {
    if !has_target || encoder == "gif" {
        return Vec::new();
    }
    let bitrate_k = bitrate_k.max(100);
    vec![
        "-maxrate".into(),
        format!("{bitrate_k}k"),
        "-bufsize".into(),
        format!("{}k", bitrate_k.saturating_mul(2)),
    ]
}

fn next_gif_attempt(
    current: &CompressionAttempt,
    target_bytes: u64,
    output_bytes: u64,
    retry_count: usize,
) -> Option<(CompressionAttempt, usize)> {
    if retry_count >= 3 {
        return None;
    }
    let next_bitrate =
        adaptive_bitrate_for_oversize(current.video_bitrate_k, target_bytes, output_bytes);
    (next_bitrate < current.video_bitrate_k).then(|| {
        (
            CompressionAttempt {
                encoder: current.encoder.clone(),
                video_bitrate_k: next_bitrate,
                status: if current.encoder == "libwebp_anim" {
                    "Optimizing WebP to fit...".into()
                } else {
                    "Optimizing GIF to fit...".into()
                },
                try_hardware_decode: false,
            },
            retry_count + 1,
        )
    })
}

fn cpu_fallback_attempt(video_bitrate_k: u32, status: String) -> CompressionAttempt {
    CompressionAttempt {
        encoder: "libx264".into(),
        video_bitrate_k: video_bitrate_k.max(100),
        status,
        try_hardware_decode: false,
    }
}

fn adaptive_bitrate_for_oversize(
    current_bitrate_k: u32,
    target_bytes: u64,
    output_bytes: u64,
) -> u32 {
    if output_bytes == 0 {
        return current_bitrate_k.max(100);
    }
    let ratio = target_bytes as f64 / output_bytes as f64;
    ((current_bitrate_k as f64 * ratio * SIZE_TARGET_SAFETY).floor() as u32).max(100)
}

fn adaptive_bitrate_for_underfill(
    current_bitrate_k: u32,
    target_bytes: u64,
    output_bytes: u64,
    source_bitrate_k: Option<u32>,
) -> u32 {
    if output_bytes == 0 || target_bytes == 0 {
        return current_bitrate_k.max(100);
    }
    let ratio = target_bytes as f64 / output_bytes as f64;
    let estimated = (current_bitrate_k as f64 * ratio * SIZE_TARGET_SAFETY)
        .floor()
        .min(u32::MAX as f64) as u32;
    // 1.5x per-pass step cap, matching the browser export planner.
    let step_limit = current_bitrate_k.saturating_mul(3) / 2;
    let source_limit = source_bitrate_k.unwrap_or(u32::MAX);
    estimated
        .min(step_limit)
        .min(source_limit)
        .max(current_bitrate_k)
}

fn next_underfill_attempt(
    current: &CompressionAttempt,
    target_bytes: u64,
    output_bytes: u64,
    size_retries_for_encoder: usize,
    source_bitrate_k: Option<u32>,
) -> Option<(CompressionAttempt, usize)> {
    if size_retries_for_encoder >= SIZE_RETRY_LIMIT_PER_ENCODER
        || output_bytes == 0
        || output_bytes as f64 >= target_bytes as f64 * UNDERFILL_RETRY_THRESHOLD
    {
        return None;
    }
    let next_bitrate = adaptive_bitrate_for_underfill(
        current.video_bitrate_k,
        target_bytes,
        output_bytes,
        source_bitrate_k,
    );
    (next_bitrate > current.video_bitrate_k).then(|| {
        (
            CompressionAttempt {
                encoder: current.encoder.clone(),
                video_bitrate_k: next_bitrate,
                status: format!("Using more of the target at {next_bitrate} kbps..."),
                try_hardware_decode: current.try_hardware_decode,
            },
            size_retries_for_encoder + 1,
        )
    })
}

fn projected_gif_size(sample_bytes: u64, sample_duration: f64, clip_duration: f64) -> u64 {
    if sample_duration <= 0.0 || !sample_duration.is_finite() || !clip_duration.is_finite() {
        return sample_bytes;
    }
    ((sample_bytes as f64 * clip_duration / sample_duration) * 1.10)
        .ceil()
        .min(u64::MAX as f64) as u64
}

fn gif_projection_needs_extended_sample(projected_bytes: u64, target_bytes: u64) -> bool {
    if target_bytes == 0 {
        return false;
    }
    let ratio = projected_bytes as f64 / target_bytes as f64;
    (GIF_PREFLIGHT_UNCERTAINTY_LOW..=GIF_PREFLIGHT_UNCERTAINTY_HIGH).contains(&ratio)
}

fn next_oversize_attempt(
    current: &CompressionAttempt,
    target_bytes: u64,
    output_bytes: u64,
    size_retries_for_encoder: usize,
    cpu_fallback_used: bool,
) -> Option<(CompressionAttempt, usize, bool)> {
    let next_bitrate =
        adaptive_bitrate_for_oversize(current.video_bitrate_k, target_bytes, output_bytes);

    if size_retries_for_encoder < SIZE_RETRY_LIMIT_PER_ENCODER
        && next_bitrate < current.video_bitrate_k
    {
        return Some((
            CompressionAttempt {
                encoder: current.encoder.clone(),
                video_bitrate_k: next_bitrate,
                status: format!("Retrying at {next_bitrate} kbps after size check..."),
                try_hardware_decode: current.try_hardware_decode,
            },
            size_retries_for_encoder + 1,
            cpu_fallback_used,
        ));
    }

    if !cpu_fallback_used && current.encoder != "libx264" {
        return Some((
            cpu_fallback_attempt(
                next_bitrate.min(current.video_bitrate_k),
                format!(
                    "Retrying with CPU encoder at {} kbps...",
                    next_bitrate.min(current.video_bitrate_k)
                ),
            ),
            0,
            true,
        ));
    }

    None
}

fn target_size_bytes(target_size_mb: Option<f64>) -> Result<Option<u64>, String> {
    match target_size_mb {
        Some(size)
            if size.is_finite() && size > 0.0 && size <= u64::MAX as f64 / (1024.0 * 1024.0) =>
        {
            Ok(Some((size * 1024.0 * 1024.0) as u64))
        }
        Some(_) => Err("Invalid target size".to_string()),
        None => Ok(None),
    }
}

fn valid_time_range(start_time: f64, end_time: f64) -> bool {
    start_time.is_finite() && end_time.is_finite() && start_time >= 0.0 && end_time > start_time
}

struct ChildProcessGuard {
    child: std::process::Child,
    finished: bool,
}

impl ChildProcessGuard {
    fn new(child: std::process::Child) -> Self {
        Self {
            child,
            finished: false,
        }
    }

    fn wait(&mut self) -> std::io::Result<std::process::ExitStatus> {
        let result = self.child.wait();
        if result.is_ok() {
            self.finished = true;
        }
        result
    }
}

impl Drop for ChildProcessGuard {
    fn drop(&mut self) {
        if self.finished {
            return;
        }

        // Dropping std::process::Child does not terminate or reap it. Ensure a
        // stderr read error, wait error, or panic cannot leave an unowned
        // encoder running after the compression job state is released.
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

fn remove_partial_output(output_path: &str) {
    let p = std::path::Path::new(output_path);
    if p.exists() {
        if let Err(e) = std::fs::remove_file(p) {
            vidcord_log(&format!("Failed to remove partial file {output_path}: {e}"));
        } else {
            vidcord_log(&format!("Cleaned up partial file: {output_path}"));
        }
    }
}

fn discard_cancelled_batch_outputs(results: &mut [BatchItemResult]) {
    for result in results.iter_mut().filter(|result| result.success) {
        if let Some(output_path) = result.output_path.take() {
            remove_partial_output(&output_path);
        }
        result.success = false;
        result.cancelled = true;
        result.message = "Discarded because batch processing was cancelled.".to_string();
    }
}

fn was_cancelled(job_id: u64) -> bool {
    let state = compression_state()
        .lock()
        .unwrap_or_else(|e| e.into_inner());
    state.is_cancelled(job_id)
}

fn prioritized_audio_map(audio_idx: Option<usize>) -> String {
    format!("0:a:{}?", audio_idx.unwrap_or(0))
}

fn selected_audio_maps(audio_indices: Option<&[usize]>) -> Vec<String> {
    match audio_indices {
        Some(indices) => indices.iter().map(|index| format!("0:a:{index}")).collect(),
        None => vec![prioritized_audio_map(None)],
    }
}

/// Merging applies only to an explicit selection of two or more tracks in a
/// re-encode; the default single-track selection and audio removal keep the
/// existing per-track mapping untouched.
fn should_merge_audio(opts: &CompressOptions) -> bool {
    opts.audio_merge_tracks == Some(true)
        && !opts.remove_audio
        && opts
            .audio_track_indices
            .as_deref()
            .is_some_and(|indices| indices.len() > 1)
}

/// Apply each measured gain to its input before mixing. Every mix
/// uses fixed 1/N headroom to avoid clipping when input peaks coincide.
fn merged_audio_filter(audio_indices: &[usize], gains_db: &[Option<f64>]) -> String {
    let mut filter = String::new();
    let mut inputs = String::new();
    for (ordinal, index) in audio_indices.iter().enumerate() {
        if let Some(gain_db) = gains_db.get(ordinal).copied().flatten() {
            filter.push_str(&format!(
                "[0:a:{index}]{}[anorm{ordinal}];",
                peak_normalization_filter(gain_db)
            ));
            inputs.push_str(&format!("[anorm{ordinal}]"));
        } else {
            inputs.push_str(&format!("[0:a:{index}]"));
        }
    }
    let count = audio_indices.len();
    filter.push_str(&format!(
        "{inputs}amix=inputs={count}:duration=longest:normalize=0,volume=1/{count}[aout]"
    ));
    filter
}

fn should_peak_normalize_audio(opts: &CompressOptions) -> bool {
    opts.audio_normalize == Some(true)
        && !opts.remove_audio
        && !opts.gif_mode
        && !opts.lossless_trim
        && !opts
            .audio_track_indices
            .as_deref()
            .is_some_and(|indices| indices.is_empty())
}

fn parse_max_volume_db(stderr: &[u8]) -> Result<Option<f64>, String> {
    let text = String::from_utf8_lossy(stderr);
    let mut found_report = false;
    let mut max_volume_db: Option<f64> = None;

    for line in text.lines() {
        let Some((_, value)) = line
            .split_once("max_volume:")
            .or_else(|| line.split_once("Peak level dB:"))
        else {
            continue;
        };
        found_report = true;
        let value = value
            .split_whitespace()
            .next()
            .ok_or_else(|| "FFmpeg returned an empty audio peak value.".to_string())?;
        if value.eq_ignore_ascii_case("-inf") {
            continue;
        }
        let value = value
            .parse::<f64>()
            .map_err(|_| format!("FFmpeg returned an invalid audio peak value: {value}"))?;
        if !value.is_finite() {
            return Err("FFmpeg returned a non-finite audio peak value.".to_string());
        }
        max_volume_db = Some(max_volume_db.map_or(value, |current| current.max(value)));
    }

    if found_report {
        Ok(max_volume_db)
    } else {
        Err("FFmpeg did not report an audio peak.".to_string())
    }
}

fn peak_normalization_gain_db(max_volume_db: Option<f64>) -> Option<f64> {
    max_volume_db.map(|peak| {
        let gain = -peak;
        if gain.abs() < 0.000_001 {
            0.0
        } else {
            gain
        }
    })
}

fn peak_normalization_filter(gain_db: f64) -> String {
    format!("volume={gain_db:.6}dB")
}

// Filter teardown order depends on the decoder. Associate each report
// with its output ordinal, including when the selection skips tracks.
fn audio_peak_gains(stderr: &[u8], count: usize) -> Result<Vec<Option<f64>>, String> {
    if count == 1 {
        return Ok(vec![peak_normalization_gain_db(parse_max_volume_db(
            stderr,
        )?)]);
    }
    let mut reports = vec![None; count];
    for line in String::from_utf8_lossy(stderr).lines() {
        let Some((_, tag)) = line.split_once("volumedetect@peak") else {
            continue;
        };
        if !tag.contains("max_volume:") {
            continue;
        }
        let Some(slot) = tag
            .split_whitespace()
            .next()
            .and_then(|n| n.parse::<usize>().ok())
            .and_then(|index| reports.get_mut(index))
        else {
            continue;
        };
        *slot = Some(peak_normalization_gain_db(parse_max_volume_db(
            line.as_bytes(),
        )?));
    }
    reports
        .into_iter()
        .collect::<Option<_>>()
        .ok_or_else(|| "FFmpeg did not report all selected audio peaks.".to_string())
}

fn measure_audio_peak_gains_db(
    opts: &CompressOptions,
    job_id: u64,
) -> Result<Vec<Option<f64>>, String> {
    if was_cancelled(job_id) {
        return Err("Cancelled".to_string());
    }

    let duration = format!("{:.6}", opts.end_time - opts.start_time);
    let start_time = format!("{:.6}", opts.start_time);
    let mut cmd_args = vec![
        "-hide_banner".to_string(),
        "-nostdin".to_string(),
        "-ss".to_string(),
        start_time,
        "-t".to_string(),
        duration,
        "-i".to_string(),
        ffmpeg_path_arg(&opts.input_path),
        "-vn".to_string(),
        "-sn".to_string(),
        "-dn".to_string(),
        "-nostats".to_string(),
    ];
    let maps = selected_audio_maps(opts.audio_track_indices.as_deref());
    for (ordinal, map) in maps.iter().enumerate() {
        cmd_args.extend([
            "-map".into(),
            map.clone(),
            format!("-filter:a:{ordinal}"),
            format!("volumedetect@peak{ordinal}"),
        ]);
    }
    cmd_args.extend(["-f".into(), "null".into(), "-".into()]);

    let mut cmd = Command::new("ffmpeg");
    cmd.args(&cmd_args)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    configure_ffmpeg_command(&mut cmd);

    #[cfg(target_os = "windows")]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(0x08000000);
    }

    let child = crate::gpu::spawn_captured_command(&mut cmd).map_err(|error| {
        if error.kind() == std::io::ErrorKind::NotFound {
            ffmpeg_missing_error()
        } else {
            format!("Failed to start FFmpeg audio peak analysis: {error}")
        }
    })?;
    let pid = child.id();
    let registered = {
        let mut state = compression_state()
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        state.register_process(job_id, pid)
    };
    if !registered {
        drop(child);
        return Err("Cancelled".to_string());
    }

    let output_result =
        child.wait_for_output_with_limit(AUDIO_PEAK_TIMEOUT, AUDIO_PEAK_STDERR_LIMIT);
    let cancelled = {
        let mut state = compression_state()
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        state.clear_process_pid(job_id, pid);
        state.is_cancelled(job_id)
    };
    if cancelled {
        return Err("Cancelled".to_string());
    }

    let output = output_result.map_err(|error| {
        format!("FFmpeg audio peak analysis failed while reading output: {error}")
    })?;
    let Some(output) = output else {
        return Err(format!(
            "FFmpeg audio peak analysis timed out after {} seconds.",
            AUDIO_PEAK_TIMEOUT.as_secs()
        ));
    };
    if !output.status.success() {
        let stderr = String::from_utf8_lossy(&output.stderr);
        if contains_ascii_ci(&stderr, b"output file does not contain any stream") {
            return Ok(Vec::new());
        }
        return Err(format!(
            "FFmpeg audio peak analysis failed: {}",
            stderr.trim()
        ));
    }

    audio_peak_gains(&output.stderr, maps.len())
}

async fn analyze_audio_peak_gains_db(
    opts: &CompressOptions,
    job_id: u64,
) -> Result<Vec<Option<f64>>, String> {
    let opts = opts.clone();
    tokio::task::spawn_blocking(move || measure_audio_peak_gains_db(&opts, job_id))
        .await
        .map_err(|error| format!("Audio peak analysis worker failed: {error}"))?
}

async fn run_ffmpeg_attempt(
    app: &AppHandle,
    opts: &CompressOptions,
    attempt: &CompressionAttempt,
    context: FfmpegRunContext,
) -> Result<FfmpegRunResult, String> {
    if !opts.gif_mode || gif_output_format(opts) == "webp" {
        return run_ffmpeg_pass(app, opts, attempt, context, None).await;
    }

    // Finish palette generation before rendering so paletteuse never queues
    // the entire decoded clip while waiting for palettegen's final frame.
    let palette = tokio::task::spawn_blocking(|| TemporaryOutput::create("png"))
        .await
        .map_err(|error| error.to_string())??;
    let palette_path = palette.as_string();
    let generated = run_ffmpeg_pass(
        app,
        opts,
        attempt,
        context.clone(),
        Some(GifPass::Palette(&palette_path)),
    )
    .await?;
    if generated.cancelled || !generated.exit_status.success() {
        return Ok(generated);
    }
    run_ffmpeg_pass(
        app,
        opts,
        attempt,
        context,
        Some(GifPass::Render(&palette_path)),
    )
    .await
}

#[derive(Clone, Copy)]
enum GifPass<'a> {
    Palette(&'a str),
    Render(&'a str),
}

async fn run_ffmpeg_pass(
    app: &AppHandle,
    opts: &CompressOptions,
    attempt: &CompressionAttempt,
    context: FfmpegRunContext,
    gif_pass: Option<GifPass<'_>>,
) -> Result<FfmpegRunResult, String> {
    if was_cancelled(context.job_id) {
        return Ok(FfmpegRunResult {
            exit_status: cancelled_exit_status(),
            last_lines: std::collections::VecDeque::new(),
            cancelled: true,
        });
    }

    let mut cmd_args: Vec<String> = Vec::new();
    // Skip stream dumps and encoder summaries, preserving fallback diagnostics.
    cmd_args.extend(
        [
            "-hide_banner",
            "-nostdin",
            "-y",
            "-loglevel",
            "warning",
            if context.emit_progress {
                "-stats"
            } else {
                "-nostats"
            },
        ]
        .map(String::from),
    );

    if attempt.encoder.ends_with("_vaapi") {
        if let Some(ref dev) = opts.vaapi_device {
            cmd_args.extend([
                "-init_hw_device".into(),
                format!("vaapi=va:{dev}"),
                "-filter_hw_device".into(),
                "va".into(),
            ]);
        }
    }
    let graph = attempt
        .try_hardware_decode
        .then(|| resident_export(opts, &attempt.encoder))
        .flatten();
    if let Some(g) = &graph {
        // AMF scales on device. A CPU filter pool adds threads without
        // parallelizing the video work. Leave software retries unrestricted.
        if g.device == "amf" {
            cmd_args.extend(["-filter_threads".into(), "1".into()]);
        }
        #[cfg(not(windows))]
        let decode_threads: Option<u32> = None;
        #[cfg(windows)]
        let decode_threads = if g.device == "amf"
            && g.filter.is_none()
            && context.batch.is_none()
            && crate::gpu::decode_headroom()
        {
            split_avc_decode(
                opts,
                &attempt.encoder,
                std::thread::available_parallelism().map_or(1, usize::from),
            )
        } else {
            None
        };
        if let Some(threads) = decode_threads {
            cmd_args.extend(["-threads:v".into(), threads.to_string()]);
        } else if matches!(g.device, "videotoolbox" | "d3d11va") {
            // libdav1d cannot submit to these devices. Select FFmpeg's AV1
            // decoder only for this attempt and keep the default CPU output.
            cmd_args.extend([
                "-hwaccel".into(),
                g.device.into(),
                "-c:v:0".into(),
                "av1".into(),
            ]);
        } else {
            cmd_args.extend([
                "-hwaccel".into(),
                g.device.into(),
                "-hwaccel_output_format".into(),
                g.device.into(),
            ]);
        }
        if g.device == "vaapi" {
            cmd_args.extend(["-hwaccel_device".into(), "va".into()]);
        }
    } else if attempt.try_hardware_decode {
        cmd_args.extend(["-hwaccel".into(), "auto".into()]);
    }

    #[cfg(windows)]
    if context.batch.is_none()
        && attempt.encoder == "libx264"
        && limit_avc_decode(
            opts,
            std::thread::available_parallelism().map_or(1, usize::from),
        )
    {
        cmd_args.extend(["-threads:v".into(), "8".into()]);
    }
    let duration = format!("{:.6}", context.clip_duration);
    let start_time = format!("{:.6}", opts.start_time);

    if opts.lossless_trim {
        cmd_args.extend([
            "-ss".into(),
            start_time,
            "-i".into(),
            ffmpeg_path_arg(&opts.input_path),
            "-t".into(),
            duration,
            // Map everything except data streams: camera files (e.g. Sony
            // XAVC S) can carry timed-metadata tracks such as rtmd gyro data
            // that the MP4 muxer cannot write, which fails the whole copy and
            // forces a fallback to re-encoding.
            "-map".into(),
            "0".into(),
            "-map".into(),
            "-0:d".into(),
            "-c".into(),
            "copy".into(),
            "-avoid_negative_ts".into(),
            "make_zero".into(),
        ]);
        if opts.remove_audio {
            cmd_args.push("-an".into());
        }
        if should_use_lossless_faststart(
            std::fs::metadata(&opts.input_path)
                .ok()
                .map(|metadata| metadata.len()),
        ) && is_mp4_output(&opts.output_path)
        {
            cmd_args.extend(["-movflags".into(), "+faststart".into()]);
        }
    } else {
        cmd_args.extend([
            "-ss".into(),
            start_time,
            "-t".into(),
            duration,
            "-i".into(),
            ffmpeg_path_arg(&opts.input_path),
            "-sn".into(),
        ]);
    }

    if opts.lossless_trim {
        // Stream-copy arguments are complete above. Audio removal remains
        // compatible because `-an` drops audio streams without re-encoding.
    } else if opts.gif_mode {
        if gif_output_format(opts) == "webp" {
            if gif_pass.is_some() {
                return Err("WebP encoding does not use a palette pass.".into());
            }
            cmd_args.extend([
                "-map".into(),
                "0:v:0".into(),
                "-vf".into(),
                gif_visual_filter(opts, attempt).0,
                "-c:v".into(),
                "libwebp_anim".into(),
                "-quality".into(),
                webp_quality(opts, attempt).to_string(),
                "-loop".into(),
                "0".into(),
                "-an".into(),
            ]);
        } else {
            match gif_pass {
                Some(GifPass::Palette(_)) => cmd_args.extend([
                    "-vf".into(),
                    gif_palette_filter(opts, attempt),
                    "-frames:v".into(),
                    "1".into(),
                    "-an".into(),
                ]),
                Some(GifPass::Render(palette)) => cmd_args.extend([
                    "-i".into(),
                    palette.into(),
                    "-filter_complex".into(),
                    gif_filter(opts, attempt),
                    "-map".into(),
                    "[gif]".into(),
                    "-loop".into(),
                    "0".into(),
                    "-an".into(),
                ]),
                None => return Err("GIF encoding requires a palette pass.".into()),
            }
        }
    } else {
        cmd_args.extend([
            "-map".into(),
            "0:v:0".into(),
            "-c:v".into(),
            attempt.encoder.clone(),
            "-b:v".into(),
            format!("{}k", attempt.video_bitrate_k),
        ]);
        // Limit queued GPU surfaces on the native AMF path only. This
        // leaves rate control, reference frames and lookahead unchanged.
        if attempt.encoder == "h264_amf" && graph.is_some() {
            cmd_args.extend(["-async_depth".into(), "4".into()]);
        }
        let (video_filter, tags_bt709) = if let Some(g) = graph {
            (g.filter, false)
        } else if has_hdr_color_transfer(opts) {
            let filter_opts = opts.clone();
            let filter_encoder = attempt.encoder.clone();
            tokio::task::spawn_blocking(move || {
                let tonemap_available = ffmpeg_has_filter("tonemap");
                let zscale_available = tonemap_available && ffmpeg_has_filter("zscale");
                let color =
                    color_normalization_filter(&filter_opts, tonemap_available, zscale_available);
                let video_filter = video_filter_for_encoder_with_color(
                    &filter_opts,
                    &filter_encoder,
                    color.as_ref(),
                );
                let tags_bt709 = color
                    .as_ref()
                    .is_some_and(|normalization| normalization.tags_bt709);
                (video_filter, tags_bt709)
            })
            .await
            .map_err(|error| format!("Color filter setup failed: {error}"))?
        } else {
            let color = color_normalization_filter(opts, false, false);
            let video_filter =
                video_filter_for_encoder_with_color(opts, &attempt.encoder, color.as_ref());
            let tags_bt709 = color
                .as_ref()
                .is_some_and(|normalization| normalization.tags_bt709);
            (video_filter, tags_bt709)
        };
        if let Some(vf) = video_filter {
            cmd_args.extend(["-vf".into(), vf]);
        }
        if tags_bt709 {
            // HDR frames were converted to SDR BT.709 above; tag the stream
            // to match the transformed pixels.
            cmd_args.extend([
                "-colorspace".into(),
                "bt709".into(),
                "-color_primaries".into(),
                "bt709".into(),
                "-color_trc".into(),
                "bt709".into(),
            ]);
        }
        if let Some(rate) = vaapi_rate_override(opts, &attempt.encoder) {
            cmd_args.extend(["-r:v".into(), rate.to_string()]);
        }
        cmd_args.extend(target_rate_control_args(
            &attempt.encoder,
            attempt.video_bitrate_k,
            opts.target_size_mb.is_some(),
        ));
        cmd_args.extend(encoder_preset_args(
            &attempt.encoder,
            opts.target_size_mb.is_some(),
        ));

        if opts.remove_audio {
            cmd_args.push("-an".into());
        } else if should_merge_audio(opts) {
            let audio_indices = opts.audio_track_indices.as_deref().unwrap_or(&[]);
            cmd_args.extend([
                "-filter_complex".into(),
                merged_audio_filter(audio_indices, &context.audio_gains_db),
                "-map".into(),
                "[aout]".into(),
                "-c:a".into(),
                "aac".into(),
                "-b:a".into(),
                "128k".into(),
            ]);
        } else {
            let audio_maps = selected_audio_maps(opts.audio_track_indices.as_deref());
            if audio_maps.is_empty() {
                cmd_args.push("-an".into());
            } else {
                for audio_map in audio_maps {
                    cmd_args.extend(["-map".into(), audio_map]);
                }
                cmd_args.extend(["-c:a".into(), "aac".into(), "-b:a".into(), "128k".into()]);
                for (ordinal, gain_db) in context.audio_gains_db.iter().enumerate() {
                    if let Some(gain_db) = gain_db {
                        cmd_args.extend([
                            format!("-filter:a:{ordinal}"),
                            peak_normalization_filter(*gain_db),
                        ]);
                    }
                }
            }
        }
    }

    // Batch items sharing the machine carry a thread budget for software
    // encodes (see `batch_encode_threads`); without one, concurrent FFmpeg
    // processes oversubscribe the CPU.
    if let Some(threads) = context.encode_threads {
        if encoder_uses_cpu_threads(&attempt.encoder) {
            cmd_args.extend(["-threads".into(), threads.to_string()]);
        }
    }
    if should_apply_faststart(opts, context.output_needs_faststart) {
        cmd_args.extend(["-movflags".into(), "+faststart".into()]);
    }
    if !opts.lossless_trim {
        cmd_args.extend([
            "-metadata".into(),
            "comment=Compressed with vidcord - vidcord.app".into(),
        ]);
    }
    cmd_args.push(match gif_pass {
        Some(GifPass::Palette(path)) => path.to_string(),
        _ => ffmpeg_path_arg(&opts.output_path),
    });

    if was_cancelled(context.job_id) {
        return Ok(FfmpegRunResult {
            exit_status: cancelled_exit_status(),
            last_lines: std::collections::VecDeque::new(),
            cancelled: true,
        });
    }

    // Log file names only: absolute paths embed the user's home directory,
    // and this log is often shared for debugging. Redact by substring so
    // paths inside larger arguments are covered too, not just whole
    // arguments that exactly equal the input or output path.
    let mut log_line =
        redact_path_substrings(&cmd_args.join(" "), &[&opts.input_path, &opts.output_path]);
    if let Some(pass) = &gif_pass {
        let pass_path = match pass {
            GifPass::Palette(path) | GifPass::Render(path) => *path,
        };
        if !pass_path.is_empty() {
            log_line = log_line.replace(pass_path, "<palette>");
        }
    }
    vidcord_log(&format!("FFmpeg command: ffmpeg {log_line}"));

    #[allow(unused_mut)]
    let mut cmd = std::process::Command::new("ffmpeg");
    cmd.args(&cmd_args)
        .stderr(Stdio::piped())
        .stdout(Stdio::null());
    configure_ffmpeg_command(&mut cmd);

    #[cfg(target_os = "windows")]
    {
        use std::os::windows::process::CommandExt;
        use windows_sys::Win32::System::Threading::{
            BELOW_NORMAL_PRIORITY_CLASS, CREATE_NO_WINDOW,
        };
        // Apply the same priority at creation, without reopening the child by PID.
        cmd.creation_flags(CREATE_NO_WINDOW | BELOW_NORMAL_PRIORITY_CLASS);
    }

    let mut child = cmd.spawn().map_err(|e| {
        vidcord_log(&format!("Failed to start ffmpeg: {e}"));
        if e.kind() == std::io::ErrorKind::NotFound {
            ffmpeg_missing_error()
        } else {
            format!("Failed to start ffmpeg: {e}")
        }
    })?;

    let pid = child.id();
    #[cfg(unix)]
    lower_compression_process_priority(pid);
    let registered = {
        let mut state = compression_state()
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        state.register_process(context.job_id, pid)
    };
    if !registered {
        let _ = child.kill();
        let exit_status = child.wait().map_err(|e| e.to_string())?;
        return Ok(FfmpegRunResult {
            exit_status,
            last_lines: std::collections::VecDeque::new(),
            cancelled: true,
        });
    }

    let stderr = match child.stderr.take() {
        Some(stderr) => stderr,
        None => {
            // `panic = "abort"` in release: never unwrap here. Reap the
            // child exactly like the not-registered branch above and fail
            // the attempt with an ordinary error. Also drop the reaped PID
            // from the job's process table, like the normal completion
            // path does: leaving it registered would let a later cancel
            // signal a dead, potentially reused PID until `finish_job`.
            let _ = child.kill();
            let _ = child.wait();
            compression_state()
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .clear_process_pid(context.job_id, pid);
            return Err("FFmpeg did not provide a stderr stream to monitor.".to_string());
        }
    };
    let app_for_progress = app.clone();
    let attempt_number = context.attempt_index + 1;
    let attempt_total = context.total_attempts;
    let encoder_name = attempt.encoder.clone();
    let video_bitrate_k = attempt.video_bitrate_k;
    let gif_mode = opts.gif_mode;
    let lossless_trim = opts.lossless_trim;
    let status_text = attempt.status.clone();
    let should_emit_progress = context.emit_progress;
    let clip_duration = context.clip_duration;
    let batch_context = context.batch.clone();
    let redact_paths = [opts.input_path.clone(), opts.output_path.clone()];
    let (progress_start, progress_span) = match gif_pass {
        Some(GifPass::Palette(_)) => (0.0, 40.0),
        Some(GifPass::Render(_)) => (40.0, 60.0),
        None => (0.0, 100.0),
    };

    let run_result = tokio::task::spawn_blocking(move || -> Result<_, std::io::Error> {
        let mut child = ChildProcessGuard::new(child);
        let mut reader = BufReader::new(stderr);
        let start_instant = std::time::Instant::now();
        let mut last_progress_emit: Option<std::time::Instant> = None;
        let mut completion_emitted = false;
        let mut last_lines: std::collections::VecDeque<String> =
            std::collections::VecDeque::with_capacity(MAX_FFMPEG_DIAGNOSTIC_LINES);
        let mut last_lines_bytes = 0usize;

        read_bounded_records(&mut reader, |record, truncated| {
            let line = String::from_utf8_lossy(record);
            let line = line.trim();
            if line.is_empty() {
                return;
            }

            let is_progress = line.contains("time=");
            if !is_progress {
                // Allocate the owned diagnostic only for lines that can use
                // it; `time=` progress lines arrive constantly and never do.
                // FFmpeg's own headers embed absolute paths; redact them
                // here so every downstream log and error tail is covered.
                let diagnostic = if truncated {
                    format!("{line} … [truncated]")
                } else {
                    line.to_string()
                };
                let diagnostic =
                    redact_path_substrings(&diagnostic, &[&redact_paths[0], &redact_paths[1]]);
                if contains_ascii_ci_any(line, &[b"error", b"warning"]) {
                    vidcord_log(&format!("FFMPEG: {diagnostic}"));
                }
                while !last_lines.is_empty()
                    && (last_lines.len() >= MAX_FFMPEG_DIAGNOSTIC_LINES
                        || last_lines_bytes.saturating_add(diagnostic.len())
                            > MAX_FFMPEG_DIAGNOSTIC_BYTES)
                {
                    if let Some(removed) = last_lines.pop_front() {
                        last_lines_bytes = last_lines_bytes.saturating_sub(removed.len());
                    }
                }
                if diagnostic.len() <= MAX_FFMPEG_DIAGNOSTIC_BYTES {
                    last_lines_bytes += diagnostic.len();
                    last_lines.push_back(diagnostic);
                }
                return;
            }

            let Some(time_str) = parse_ffmpeg_time(line) else {
                return;
            };
            if !should_emit_progress {
                return;
            }
            let pct = progress_start + (time_str / clip_duration).clamp(0.0, 1.0) * progress_span;
            let now = std::time::Instant::now();
            let should_emit = last_progress_emit
                .map(|last| now.duration_since(last).as_millis() >= 250)
                .unwrap_or(true)
                || (pct >= 99.9 && !completion_emitted);
            if !should_emit {
                return;
            }
            if pct >= 99.9 {
                completion_emitted = true;
            }
            last_progress_emit = Some(now);
            let elapsed = start_instant.elapsed().as_secs_f64();
            let eta = if time_str > 0.0 && elapsed > 0.0 {
                let rate = time_str / elapsed;
                let remaining = clip_duration - time_str;
                format_eta(remaining / rate)
            } else {
                "Calculating...".to_string()
            };
            if let Some(batch_context) = batch_context.as_ref() {
                emit_batch_progress(
                    &app_for_progress,
                    batch_context,
                    BatchProgressUpdate {
                        item_percent: pct as u32,
                        phase: "encoding",
                        status: status_text.as_str(),
                        eta: &eta,
                        attempt: Some(attempt_number),
                        attempt_total: Some(attempt_total),
                        encoder: Some(encoder_name.as_str()),
                        video_bitrate_k: Some(video_bitrate_k),
                    },
                );
            } else {
                let _ = app_for_progress.emit(
                    "compress-progress",
                    serde_json::json!({
                        "percent": pct as u32,
                        "eta": eta,
                        "status": status_text.as_str(),
                        "attempt": attempt_number,
                        "attempt_total": attempt_total,
                        "encoder": encoder_name.as_str(),
                        "video_bitrate_k": video_bitrate_k,
                        "gif_mode": gif_mode,
                        "lossless_trim": lossless_trim
                    }),
                );
            }
        })?;

        let status = child.wait()?;
        Ok((status, last_lines))
    })
    .await;

    let cancelled = {
        let mut state = compression_state()
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        let c = state.is_cancelled(context.job_id);
        state.clear_process_pid(context.job_id, pid);
        c
    };

    let (exit_status, last_lines) = run_result
        .map_err(|e| format!("FFmpeg worker failed: {e}"))?
        .map_err(|e| format!("Failed while monitoring FFmpeg: {e}"))?;

    Ok(FfmpegRunResult {
        exit_status,
        last_lines,
        cancelled,
    })
}

async fn estimate_size_from_sample(
    app: &AppHandle,
    opts: &CompressOptions,
    attempt: &CompressionAttempt,
    sample_duration: f64,
    mut run_context: FfmpegRunContext,
) -> Result<Option<u64>, String> {
    let sample_output = tokio::task::spawn_blocking(|| TemporaryOutput::create("mp4"))
        .await
        .map_err(|error| error.to_string())??;
    let clip_duration = opts.end_time - opts.start_time;
    let mut sample_opts = opts.clone();
    sample_opts.start_time =
        preflight_sample_start(opts.start_time, clip_duration, sample_duration);
    sample_opts.end_time = sample_opts.start_time + sample_duration;
    sample_opts.output_path = sample_output.as_string();
    run_context.attempt_index = 0;
    run_context.clip_duration = sample_duration;
    run_context.emit_progress = false;
    // The sample output is only measured for size, then deleted: never pay
    // for faststart relocation on it.
    run_context.output_needs_faststart = false;
    let run = run_ffmpeg_attempt(app, &sample_opts, attempt, run_context).await?;

    if run.cancelled {
        return Err("Cancelled".to_string());
    }
    if !run.exit_status.success() {
        return Ok(None);
    }

    let Ok(metadata) = std::fs::metadata(sample_output.as_path()) else {
        return Ok(None);
    };
    if metadata.len() == 0 || sample_duration <= 0.0 || !sample_duration.is_finite() {
        return Ok(None);
    }
    if run_produced_empty_output(&run, metadata.len()) {
        return Ok(None);
    }

    let projected = projected_size_from_sample(metadata.len(), sample_duration, clip_duration);
    Ok(Some(projected))
}

#[cfg(unix)]
fn lower_compression_process_priority(pid: u32) {
    // Let UI and desktop compositor work pre-empt long software encodes while
    // still allowing FFmpeg to use all otherwise-idle CPU capacity.
    let result = unsafe { libc::setpriority(libc::PRIO_PROCESS, pid, 5) };
    if result != 0 {
        vidcord_log(&format!(
            "Could not lower FFmpeg process priority: {}",
            std::io::Error::last_os_error()
        ));
    }
}

fn valid_lossless_trim_options(opts: &CompressOptions) -> bool {
    !opts.gif_mode
        && opts.target_size_mb.is_none()
        && opts.output_fps.is_none()
        && opts.scale_filter.is_none()
        && opts.audio_normalize != Some(true)
        && matches!(opts.crop_aspect_ratio.as_deref(), None | Some("off"))
}

fn lossless_copy_attempt() -> CompressionAttempt {
    CompressionAttempt {
        encoder: "copy".into(),
        video_bitrate_k: 0,
        status: "Trimming without re-encoding...".into(),
        try_hardware_decode: false,
    }
}

async fn try_lossless_trim(
    app: &AppHandle,
    opts: CompressOptions,
) -> Result<Option<String>, String> {
    let job_id = begin_compression_job()?;
    let _job_guard = CompressionJobGuard(job_id);
    let input_path = opts.input_path.clone();
    let input_size_bytes = tokio::task::spawn_blocking(move || {
        std::fs::metadata(input_path)
            .ok()
            .map(|metadata| metadata.len())
    })
    .await
    .unwrap_or(None);

    let mut candidates = vec![opts.output_path.clone()];
    if let Some(fallback) = opts
        .fallback_output_path
        .as_deref()
        .filter(|path| !path.is_empty() && *path != opts.output_path)
    {
        candidates.push(fallback.to_string());
    }

    let total_attempts = candidates.len();
    let mut ran_any_candidate = false;
    for (attempt_index, output_path) in candidates.into_iter().enumerate() {
        let mut attempt_opts = opts.clone();
        attempt_opts.output_path = output_path.clone();
        let reservation_result = tokio::task::spawn_blocking({
            let reservation_path = output_path.clone();
            move || OutputReservation::create(reservation_path)
        })
        .await
        .map_err(|error| error.to_string())?;
        let mut reservation = match reservation_result {
            Ok(reservation) => reservation,
            Err(error) => {
                // A candidate that cannot be reserved (e.g. its folder
                // vanished) must not veto the fallback output path.
                if attempt_index + 1 < total_attempts {
                    vidcord_log(&format!(
                        "Lossless Trim: could not reserve {output_path}: {error}; trying the next candidate"
                    ));
                    continue;
                }
                // A previous candidate was actually attempted and its
                // reservation is gone, so the primary path is free again:
                // fall back to normal compression instead of failing.
                if ran_any_candidate {
                    vidcord_log(&format!(
                        "Lossless Trim: could not reserve the fallback candidate ({error}) after an earlier attempt; using normal compression"
                    ));
                    return Ok(None);
                }
                return Err(error);
            }
        };
        ran_any_candidate = true;

        let run = run_ffmpeg_attempt(
            app,
            &attempt_opts,
            &lossless_copy_attempt(),
            FfmpegRunContext {
                attempt_index,
                total_attempts,
                clip_duration: attempt_opts.end_time - attempt_opts.start_time,
                job_id,
                emit_progress: true,
                audio_gains_db: Vec::new(),
                batch: None,
                // The lossless branch applies its own faststart gate and
                // ignores this flag; each candidate writes a deliverable
                // path directly.
                output_needs_faststart: true,
                encode_threads: None,
            },
        )
        .await;

        let run = match run {
            Ok(run) => run,
            Err(error) => {
                vidcord_log(&format!("Lossless trim attempt failed: {error}"));
                continue;
            }
        };
        if run.cancelled {
            remove_partial_output(&output_path);
            let _ = app.emit(
                "compress-done",
                serde_json::json!({
                    "success": false,
                    "cancelled": true,
                    "message": "Cancelled."
                }),
            );
            return Err("Cancelled".to_string());
        }
        if !run.exit_status.success() {
            let diagnostics: Vec<&str> = run.last_lines.iter().map(String::as_str).collect();
            vidcord_log(&format!(
                "Lossless trim attempt exited with rc={:?}:\n{}",
                run.exit_status.code(),
                diagnostics.join("\n")
            ));
            continue;
        }

        let output_size = match std::fs::metadata(&output_path) {
            Ok(metadata) => metadata.len(),
            Err(error) => {
                vidcord_log(&format!("Lossless trim output could not be read: {error}"));
                continue;
            }
        };
        if run_produced_empty_output(&run, output_size) {
            remove_partial_output(&output_path);
            vidcord_log(
                "Lossless trim produced an empty output; the selected range has no frames.",
            );
            let _ = app.emit(
                "compress-done",
                serde_json::json!({"success": false, "message": EMPTY_OUTPUT_MESSAGE}),
            );
            return Err(EMPTY_OUTPUT_MESSAGE.to_string());
        }
        let output_extension = std::path::Path::new(&output_path)
            .extension()
            .and_then(|extension| extension.to_str())
            .unwrap_or("mp4");
        let message = format!(
            "Trimmed without re-encoding to {} (keyframe-aligned).",
            format_size_mb(output_size)
        );
        let _ = app.emit(
            "compress-done",
            serde_json::json!({
                "success": true,
                "message": message,
                "output_path": &output_path,
                "input_size_bytes": input_size_bytes,
                "output_size_bytes": output_size,
                "lossless_trim": true,
                "actual_start_time": opts.start_time,
                "actual_end_time": opts.end_time,
                "output_extension": output_extension
            }),
        );
        reservation.commit();
        return Ok(Some(output_path));
    }

    Ok(None)
}

#[cfg(unix)]
fn cancelled_exit_status() -> std::process::ExitStatus {
    use std::os::unix::process::ExitStatusExt;
    std::process::ExitStatus::from_raw(130 << 8)
}

#[cfg(windows)]
fn cancelled_exit_status() -> std::process::ExitStatus {
    use std::os::windows::process::ExitStatusExt;
    std::process::ExitStatus::from_raw(1)
}

fn format_size_mb(bytes: u64) -> String {
    let mb = bytes as f64 / (1024.0 * 1024.0);
    if mb >= 100.0 {
        format!("{mb:.0} MB")
    } else if mb >= 10.0 {
        format!("{mb:.1} MB")
    } else {
        format!("{mb:.2} MB")
    }
}

fn validate_batch_options(opts: &CompressOptions) -> Result<(), String> {
    if opts.gif_mode || opts.lossless_trim {
        return Err("Batch mode supports standard Compress controls only.".to_string());
    }
    if opts.encoder.eq_ignore_ascii_case("gif")
        || !std::path::Path::new(&opts.output_path)
            .extension()
            .and_then(|extension| extension.to_str())
            .is_some_and(|extension| extension.eq_ignore_ascii_case("mp4"))
        || opts.fallback_output_path.is_some()
        || opts.fallback_target_size_mb.is_some()
    {
        return Err("Batch mode only supports MP4 compression outputs.".to_string());
    }
    if !valid_encoder_name(&opts.encoder) {
        return Err(format!("Invalid encoder name: {}", opts.encoder));
    }
    if !valid_output_fps(opts.output_fps) {
        return Err("Invalid output FPS".to_string());
    }
    if !valid_scale_filter(opts.scale_filter.as_deref()) {
        return Err("Invalid scale filter".to_string());
    }
    if !valid_crop_aspect_ratio(opts.crop_aspect_ratio.as_deref()) {
        return Err("Invalid crop aspect ratio".to_string());
    }
    if !valid_vaapi_device(opts.vaapi_device.as_deref()) {
        return Err("Invalid VAAPI device".to_string());
    }
    if !valid_time_range(opts.start_time, opts.end_time) {
        return Err("Invalid clip time range".to_string());
    }
    Ok(())
}

fn is_resource_contention_error(message: &str) -> bool {
    let message = message.to_ascii_lowercase();
    [
        "device busy",
        "resource temporarily unavailable",
        "resource exhausted",
        "cannot allocate memory",
        "no free surfaces",
        "too many sessions",
        "session limit",
        "out of memory",
        "no capable devices",
        "no device available",
        "device creation failed",
        "failed to create a hardware device",
        "could not create a hardware device",
        "surface allocation failed",
        "encoder is busy",
        "failed to initialize encoder",
        "failed to init encoder",
    ]
    .iter()
    .any(|needle| message.contains(needle))
}

const DEFAULT_BATCH_CONCURRENCY: usize = 2;

fn batch_can_launch(serial_mode: bool, active_count: usize) -> bool {
    if serial_mode {
        active_count == 0
    } else {
        active_count < DEFAULT_BATCH_CONCURRENCY
    }
}

/// Whether an encoder runs on the CPU and so competes with sibling batch
/// encodes for cores. Hardware encoders (NVENC, QSV, AMF, VAAPI,
/// VideoToolbox) do their work on fixed-function units, and the GIF, WebP,
/// and stream-copy paths have no meaningful thread pool to budget.
fn encoder_uses_cpu_threads(encoder: &str) -> bool {
    matches!(encoder, "libx264" | "libx265")
}

/// Split the machine's cores across the batch concurrency limit. Returns
/// `None` when there is nothing to split (too few cores, an unknown core
/// count, or a concurrency of one), leaving FFmpeg's default in place.
fn thread_budget_for_cores(cores: usize, concurrency: usize) -> Option<u32> {
    if concurrency == 0 {
        return None;
    }
    let budget = cores / concurrency;
    if budget == 0 || budget >= cores {
        return None;
    }
    u32::try_from(budget).ok()
}

/// Per-encode thread budget for a batch item launched alongside siblings.
/// Without one, each software FFmpeg defaults to roughly 1.5x the core
/// count, so two concurrent encodes oversubscribe the CPU: each file takes
/// about twice as long and total throughput stays flat or worsens while
/// peak memory doubles (two frame-thread pools and lookahead buffers).
/// The budget split preserves the parallelism without the oversubscription.
/// Serial mode (one active item, including the resource-contention
/// fallback) leaves the default untouched.
fn batch_encode_threads(serial_mode: bool) -> Option<u32> {
    if serial_mode {
        return None;
    }
    let cores = std::thread::available_parallelism().ok()?.get();
    thread_budget_for_cores(cores, DEFAULT_BATCH_CONCURRENCY)
}

struct BatchEncodedOutput {
    output_path: String,
    message: String,
}

async fn run_batch_item(
    app: &AppHandle,
    mut opts: CompressOptions,
    context: BatchProgressContext,
    job_id: u64,
    encode_threads: Option<u32>,
) -> Result<BatchEncodedOutput, String> {
    let target_bytes = target_size_bytes(opts.target_size_mb)?;
    let reservation_path = PathBuf::from(&opts.output_path);
    let mut output_reservation =
        tokio::task::spawn_blocking(move || OutputReservation::batch(reservation_path))
            .await
            .map_err(|error| error.to_string())??;
    opts.output_path = output_reservation.path.to_string_lossy().into_owned();
    let clip_duration = opts.end_time - opts.start_time;
    let total_attempts = max_adaptive_attempts(&opts, target_bytes.is_some());
    let mut smallest_oversize_bytes: Option<u64> = None;
    let mut attempt = initial_attempt(&opts);
    if attempt.try_hardware_decode
        && resident_export(&opts, &attempt.encoder).is_none()
        && !hardware_decode_available(&opts.input_path).await
    {
        // The smoke test already proved this input's hardware decode path
        // cannot initialise, so the first attempt goes straight to software
        // decode instead of failing mid-encode and restarting from zero.
        attempt.try_hardware_decode = false;
    }
    let mut attempt_index = 0usize;
    let mut size_retries_for_encoder = 0usize;
    let mut cpu_fallback_used = opts.encoder == "libx264";
    let mut best_fit_bytes = None;
    let mut best_fit_bitrate_k = None;
    let mut seen_attempts: HashSet<(String, u32, bool)> = HashSet::new();

    let audio_gains_db = if should_peak_normalize_audio(&opts) {
        emit_batch_progress(
            app,
            &context,
            BatchProgressUpdate {
                item_percent: 0,
                phase: "encoding",
                status: "Analyzing audio peak...",
                eta: "Calculating...",
                attempt: Some(1),
                attempt_total: Some(total_attempts),
                encoder: Some(attempt.encoder.as_str()),
                video_bitrate_k: Some(attempt.video_bitrate_k),
            },
        );
        match analyze_audio_peak_gains_db(&opts, job_id).await {
            Ok(gains_db) => gains_db,
            Err(error) => {
                if is_resource_contention_error(&error) {
                    mark_batch_resource_contention(&context);
                }
                if error == "Cancelled" {
                    remove_partial_output(&opts.output_path);
                    return Err(error);
                }
                // Peak analysis is optional polish: a timeout or an
                // unparseable report degrades to encoding without gain
                // instead of failing the whole export.
                vidcord_log(&format!(
                    "Audio peak analysis failed; encoding without normalization gain: {error}"
                ));
                Vec::new()
            }
        }
    } else {
        Vec::new()
    };

    if should_preflight_standard_size(&opts, target_bytes, clip_duration) {
        emit_batch_progress(
            app,
            &context,
            BatchProgressUpdate {
                item_percent: 0,
                phase: "encoding",
                status: "Estimating output size…",
                eta: "Calculating…",
                attempt: Some(1),
                attempt_total: Some(total_attempts),
                encoder: Some(attempt.encoder.as_str()),
                video_bitrate_k: Some(attempt.video_bitrate_k),
            },
        );
        match estimate_size_from_sample(
            app,
            &opts,
            &attempt,
            preflight_sample_seconds(clip_duration),
            FfmpegRunContext {
                attempt_index: 0,
                total_attempts,
                clip_duration,
                job_id,
                emit_progress: false,
                audio_gains_db: audio_gains_db.clone(),
                batch: Some(context.clone()),
                // Template for the size preflight; the estimator marks its
                // own sample context non-final before running.
                output_needs_faststart: true,
                encode_threads,
            },
        )
        .await
        {
            Ok(Some(projected_bytes)) => {
                let target_bytes = target_bytes.expect("preflight requires a target size");
                if projected_bytes > target_bytes {
                    let next_bitrate = sample_bitrate(
                        attempt.video_bitrate_k,
                        target_bytes,
                        projected_bytes,
                        clip_duration,
                    );
                    if next_bitrate < attempt.video_bitrate_k {
                        attempt.video_bitrate_k = next_bitrate;
                        attempt.status =
                            format!("Compressing at {next_bitrate} kbps after size estimate...");
                    }
                } else if clip_duration >= SIZE_PREFLIGHT_MIN_DURATION_SECONDS
                    && (projected_bytes as f64) < target_bytes as f64 * UNDERFILL_RETRY_THRESHOLD
                {
                    let next_bitrate = adaptive_bitrate_for_underfill(
                        attempt.video_bitrate_k,
                        target_bytes,
                        projected_bytes,
                        opts.source_video_bitrate_k,
                    );
                    if next_bitrate > attempt.video_bitrate_k {
                        attempt.video_bitrate_k = next_bitrate;
                        attempt.status =
                            format!("Using more of the target at {next_bitrate} kbps...");
                    }
                }
            }
            Ok(None) => {}
            Err(error) if error == "Cancelled" => return Err(error),
            Err(error) => {
                if is_resource_contention_error(&error) {
                    mark_batch_resource_contention(&context);
                }
                vidcord_log(&format!(
                    "Batch size estimate could not run; continuing with normal encoding: {error}"
                ));
            }
        }
    }

    loop {
        if attempt_index >= total_attempts {
            break;
        }
        if !seen_attempts.insert((
            attempt.encoder.clone(),
            attempt.video_bitrate_k,
            attempt.try_hardware_decode,
        )) {
            break;
        }

        let candidate_output = if best_fit_bytes.is_some() {
            let output_path = opts.output_path.clone();
            match tokio::task::spawn_blocking(move || TemporaryOutput::create_sibling(&output_path))
                .await
            {
                Ok(Ok(output)) => Some(output),
                Ok(Err(error)) => {
                    vidcord_log(&format!(
                        "Could not reserve a refinement output; keeping the best target fit: {error}"
                    ));
                    break;
                }
                Err(error) => {
                    vidcord_log(&format!(
                        "Could not reserve a refinement output; keeping the best target fit: {error}"
                    ));
                    break;
                }
            }
        } else {
            None
        };
        let mut attempt_opts = std::borrow::Cow::Borrowed(&opts);
        if let Some(output) = &candidate_output {
            attempt_opts.to_mut().output_path = output.as_string();
        }

        emit_batch_progress(
            app,
            &context,
            BatchProgressUpdate {
                item_percent: 0,
                phase: "encoding",
                status: attempt.status.as_str(),
                eta: "Calculating...",
                attempt: Some(attempt_index + 1),
                attempt_total: Some(total_attempts),
                encoder: Some(attempt.encoder.as_str()),
                video_bitrate_k: Some(attempt.video_bitrate_k),
            },
        );

        let run = match run_ffmpeg_attempt(
            app,
            &attempt_opts,
            &attempt,
            FfmpegRunContext {
                attempt_index,
                total_attempts,
                clip_duration,
                job_id,
                emit_progress: true,
                audio_gains_db: audio_gains_db.clone(),
                batch: Some(context.clone()),
                output_needs_faststart: true,
                encode_threads,
            },
        )
        .await
        {
            Ok(run) => run,
            Err(error) => {
                if is_resource_contention_error(&error) {
                    mark_batch_resource_contention(&context);
                }
                if best_fit_bytes.is_some() {
                    vidcord_log(&format!(
                        "Target-size refinement failed; keeping the previous in-range output: {error}"
                    ));
                    break;
                }
                remove_partial_output(&opts.output_path);
                return Err(error);
            }
        };
        if run.cancelled {
            remove_partial_output(&opts.output_path);
            return Err("Cancelled".to_string());
        }

        if !run.exit_status.success() {
            let diagnostics = run
                .last_lines
                .iter()
                .map(String::as_str)
                .collect::<Vec<_>>()
                .join("\n");
            if is_resource_contention_error(&diagnostics) {
                mark_batch_resource_contention(&context);
            }
            if attempt.try_hardware_decode {
                attempt_index += 1;
                attempt.try_hardware_decode = false;
                attempt.status = "Retrying with software decode...".into();
                continue;
            }
            if !cpu_fallback_used && attempt.encoder != "libx264" {
                cpu_fallback_used = true;
                size_retries_for_encoder = 0;
                attempt_index += 1;
                attempt = cpu_fallback_attempt(
                    attempt.video_bitrate_k,
                    "Retrying with CPU encoder...".into(),
                );
                continue;
            }

            let err_lines: Vec<&str> = run
                .last_lines
                .iter()
                .rev()
                .take(5)
                .map(String::as_str)
                .collect();
            let message = format!(
                "Compression failed.\n\nFFmpeg Error:\n{}",
                err_lines.join("\n")
            );
            if best_fit_bytes.is_some() {
                vidcord_log(&format!(
                    "Target-size refinement failed; keeping the previous in-range output: {message}"
                ));
                break;
            }
            remove_partial_output(&opts.output_path);
            return Err(message);
        }

        let output_size = match std::fs::metadata(&attempt_opts.output_path) {
            Ok(metadata) => metadata.len(),
            Err(error) => {
                let message =
                    format!("Compression finished but output file could not be read: {error}");
                if best_fit_bytes.is_some() {
                    vidcord_log(&format!(
                        "Target-size refinement output could not be read; keeping the previous in-range output: {message}"
                    ));
                    break;
                }
                remove_partial_output(&opts.output_path);
                return Err(message);
            }
        };
        if run_produced_empty_output(&run, output_size) {
            if best_fit_bytes.is_some() {
                vidcord_log(
                    "Target-size refinement produced an empty output; keeping the previous in-range output.",
                );
                break;
            }
            remove_partial_output(&opts.output_path);
            return Err(EMPTY_OUTPUT_MESSAGE.to_string());
        }
        let output_is_small_enough = match target_bytes {
            Some(limit) => output_size <= limit,
            None => true,
        };
        if output_is_small_enough {
            let Some(limit) = target_bytes else {
                output_reservation.commit();
                return Ok(BatchEncodedOutput {
                    output_path: opts.output_path,
                    message: format!("Compressed to {}.", format_size_mb(output_size)),
                });
            };
            let improved = match best_fit_bytes {
                Some(best) => output_size > best,
                None => true,
            };
            if improved {
                if let Some(candidate) = &candidate_output {
                    if let Err(error) = publish_candidate_output_blocking(
                        candidate.as_path(),
                        Path::new(&opts.output_path),
                    )
                    .await
                    {
                        vidcord_log(&format!(
                            "Could not publish a better in-range output; keeping the previous target fit: {error}"
                        ));
                        break;
                    }
                }
                best_fit_bytes = Some(output_size);
                best_fit_bitrate_k = Some(attempt.video_bitrate_k);
            }

            if improved {
                if let Some((next_attempt, next_retries)) = next_underfill_attempt(
                    &attempt,
                    limit,
                    output_size,
                    size_retries_for_encoder,
                    opts.source_video_bitrate_k,
                ) {
                    if !seen_attempts.contains(&(
                        next_attempt.encoder.clone(),
                        next_attempt.video_bitrate_k,
                        next_attempt.try_hardware_decode,
                    )) {
                        attempt_index += 1;
                        attempt = next_attempt;
                        size_retries_for_encoder = next_retries;
                        continue;
                    }
                }
            }
            break;
        }

        smallest_oversize_bytes = match smallest_oversize_bytes {
            Some(current) if current <= output_size => Some(current),
            _ => Some(output_size),
        };
        let limit = target_bytes.expect("oversize output requires a target size");
        let Some((next_attempt, next_retries, next_cpu_fallback_used)) = next_oversize_attempt(
            &attempt,
            limit,
            output_size,
            size_retries_for_encoder,
            cpu_fallback_used,
        ) else {
            break;
        };
        if best_fit_bytes.is_some()
            && (next_attempt.encoder != attempt.encoder
                || next_attempt.video_bitrate_k <= best_fit_bitrate_k.unwrap_or(0))
        {
            break;
        }
        attempt_index += 1;
        attempt = next_attempt;
        size_retries_for_encoder = next_retries;
        cpu_fallback_used = next_cpu_fallback_used;
    }

    if let Some(output_size_bytes) = best_fit_bytes {
        output_reservation.commit();
        return Ok(BatchEncodedOutput {
            output_path: opts.output_path,
            message: format!("Compressed to {}.", format_size_mb(output_size_bytes)),
        });
    }

    remove_partial_output(&opts.output_path);
    Err(match (smallest_oversize_bytes, target_bytes) {
        (Some(smallest), Some(limit)) => format!(
            "Compression could not reach target size. Smallest result was {}, above target {}.",
            format_size_mb(smallest),
            format_size_mb(limit)
        ),
        _ => "Compression could not reach the requested target size after retrying lower bitrates."
            .to_string(),
    })
}

pub async fn compress_batch(
    app: AppHandle,
    items: Vec<BatchCompressItem>,
) -> Result<Vec<PathBuf>, String> {
    if items.is_empty() {
        return Err("Batch mode requires at least one video.".to_string());
    }
    let mut ids = HashSet::new();
    for item in &items {
        if !ids.insert(item.id) {
            return Err("Batch item identifiers must be unique.".to_string());
        }
        validate_batch_options(&item.opts)?;
    }

    let job_id = begin_compression_job()?;
    let _job_guard = CompressionJobGuard(job_id);

    let mut tracker_state = BatchProgressState::new(items.len());
    for item in &items {
        tracker_state.set_item_duration(item.id, item.opts.end_time - item.opts.start_time);
    }
    let tracker = Arc::new(Mutex::new(tracker_state));
    let mut workers = tokio::task::JoinSet::new();
    let mut pending = items.into_iter();
    let mut active_count = 0usize;
    let mut serial_mode = false;
    let mut cancellation_requested = false;
    let mut results = Vec::with_capacity(pending.len());

    loop {
        if tracker
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .resource_contention
        {
            serial_mode = true;
        }
        if was_cancelled(job_id) {
            cancellation_requested = true;
        }

        while !pending.as_slice().is_empty()
            && !cancellation_requested
            && batch_can_launch(serial_mode, active_count)
        {
            let item = pending.next().unwrap();
            let context = BatchProgressContext {
                item_id: item.id,
                tracker: Arc::clone(&tracker),
            };
            emit_batch_progress(
                &app,
                &context,
                BatchProgressUpdate {
                    item_percent: 0,
                    phase: "encoding",
                    status: "Starting...",
                    eta: "Calculating...",
                    attempt: Some(1),
                    attempt_total: None,
                    encoder: Some(item.opts.encoder.as_str()),
                    video_bitrate_k: Some(item.opts.video_bitrate_k),
                },
            );
            // An item launched while a sibling is running (or still queued
            // behind it) shares the machine, so its software encodes get an
            // explicit thread budget; an item that will run alone keeps
            // FFmpeg's default. See `batch_encode_threads`.
            let encode_threads = if active_count > 0 || !pending.as_slice().is_empty() {
                batch_encode_threads(serial_mode)
            } else {
                None
            };
            let app_for_worker = app.clone();
            workers.spawn(async move {
                let result =
                    run_batch_item(&app_for_worker, item.opts, context, job_id, encode_threads)
                        .await;
                (item.id, result)
            });
            active_count += 1;
        }

        if active_count == 0 {
            break;
        }

        let Some(joined) = workers.join_next().await else {
            break;
        };
        active_count = active_count.saturating_sub(1);
        let (id, result) = joined.map_err(|error| format!("Batch worker failed: {error}"))?;
        match result {
            Ok(output) => {
                emit_batch_progress(
                    &app,
                    &BatchProgressContext {
                        item_id: id,
                        tracker: Arc::clone(&tracker),
                    },
                    BatchProgressUpdate {
                        item_percent: 100,
                        phase: "completed",
                        status: output.message.as_str(),
                        eta: "Done",
                        attempt: None,
                        attempt_total: None,
                        encoder: None,
                        video_bitrate_k: None,
                    },
                );
                results.push(BatchItemResult {
                    id,
                    success: true,
                    cancelled: false,
                    message: output.message,
                    output_path: Some(output.output_path),
                });
            }
            Err(error) => {
                let cancelled = error == "Cancelled" || was_cancelled(job_id);
                if cancelled {
                    cancellation_requested = true;
                }
                if is_resource_contention_error(&error) {
                    serial_mode = true;
                }
                emit_batch_progress(
                    &app,
                    &BatchProgressContext {
                        item_id: id,
                        tracker: Arc::clone(&tracker),
                    },
                    BatchProgressUpdate {
                        item_percent: 100,
                        phase: if cancelled { "cancelled" } else { "failed" },
                        status: error.as_str(),
                        eta: if cancelled { "Cancelled" } else { "Failed" },
                        attempt: None,
                        attempt_total: None,
                        encoder: None,
                        video_bitrate_k: None,
                    },
                );
                results.push(BatchItemResult {
                    id,
                    success: false,
                    cancelled,
                    message: error,
                    output_path: None,
                });
            }
        }
    }

    while let Some(joined) = workers.join_next().await {
        let (id, result) = joined.map_err(|error| format!("Batch worker failed: {error}"))?;
        let message = result
            .err()
            .unwrap_or_else(|| "Batch worker completed after cancellation.".to_string());
        results.push(BatchItemResult {
            id,
            success: false,
            cancelled: true,
            message,
            output_path: None,
        });
    }

    for item in pending {
        let id = item.id;
        let message = "Skipped because batch processing was cancelled.".to_string();
        emit_batch_progress(
            &app,
            &BatchProgressContext {
                item_id: id,
                tracker: Arc::clone(&tracker),
            },
            BatchProgressUpdate {
                item_percent: 100,
                phase: "cancelled",
                status: message.as_str(),
                eta: "Cancelled",
                attempt: None,
                attempt_total: None,
                encoder: None,
                video_bitrate_k: None,
            },
        );
        results.push(BatchItemResult {
            id,
            success: false,
            cancelled: true,
            message,
            output_path: None,
        });
    }

    results.sort_by_key(|result| result.id);
    let cancelled = cancellation_requested || results.iter().any(|result| result.cancelled);
    if cancelled {
        discard_cancelled_batch_outputs(&mut results);
    }
    let succeeded = results.iter().filter(|result| result.success).count();
    // Move the paths to the completion handler and the ordered rows to
    // the UI. Neither needs a serialized copy of the entire batch.
    let paths = results
        .iter_mut()
        .filter(|r| r.success)
        .filter_map(|r| r.output_path.take().map(PathBuf::from))
        .collect();
    let total = results.len();
    app.send(crate::events::Event::BatchDone(results));
    if cancelled {
        Err("Cancelled".into())
    } else if succeeded == 0 {
        Err(format!("Batch complete: 0 succeeded, {total} failed."))
    } else {
        Ok(paths)
    }
}

pub async fn compress_video(app: AppHandle, opts: CompressOptions) -> Result<String, String> {
    // Validate encoder name: only alphanumeric characters and underscores are valid.
    if !valid_encoder_name(&opts.encoder) {
        return Err(format!("Invalid encoder name: {}", opts.encoder));
    }
    if !valid_output_fps(opts.output_fps) {
        return Err("Invalid output FPS".to_string());
    }
    if !valid_gif_output_format(opts.gif_mode, opts.gif_output_format.as_deref()) {
        return Err("GIF output format must be gif or webp".to_string());
    }
    if opts.gif_mode && gif_output_format(&opts) == "webp" {
        let available = tokio::task::spawn_blocking(|| supports_video_encoder("libwebp_anim"))
            .await
            .map_err(|error| format!("Failed to check FFmpeg encoders: {error}"))??;
        if !available {
            return Err(
                "WebP output requires FFmpeg's libwebp_anim encoder. Install an FFmpeg build with libwebp support or choose GIF output."
                    .to_string(),
            );
        }
    }
    if !valid_gif_fps(opts.gif_mode, opts.output_fps) {
        return Err("GIF FPS must be 15, 30, or 50".to_string());
    }
    if !valid_scale_filter(opts.scale_filter.as_deref()) {
        return Err("Invalid scale filter".to_string());
    }
    if !valid_crop_aspect_ratio(opts.crop_aspect_ratio.as_deref()) {
        return Err("Invalid crop aspect ratio".to_string());
    }
    if !valid_vaapi_device(opts.vaapi_device.as_deref()) {
        return Err("Invalid VAAPI device".to_string());
    }
    if !valid_time_range(opts.start_time, opts.end_time) {
        return Err("Invalid clip time range".to_string());
    }
    let clip_duration = opts.end_time - opts.start_time;

    if opts.lossless_trim {
        if !valid_lossless_trim_options(&opts) {
            return Err(
                "Lossless Trim requires original video resolution and frame rate.".to_string(),
            );
        }
        if let Some(output_path) = try_lossless_trim(&app, opts.clone()).await? {
            return Ok(output_path);
        }

        let _ = app.emit(
            "compress-progress",
            serde_json::json!({
                "percent": 0,
                "eta": "Calculating...",
                "status": "Lossless trim unavailable; compressing instead...",
                "attempt": 1,
                "attempt_total": 1,
                "encoder": opts.encoder.as_str(),
                "video_bitrate_k": opts.video_bitrate_k,
                "gif_mode": false
            }),
        );
        let mut fallback_opts = opts;
        fallback_opts.lossless_trim = false;
        fallback_opts.fallback_output_path = None;
        fallback_opts.target_size_mb = fallback_opts.fallback_target_size_mb;
        fallback_opts.fallback_target_size_mb = None;
        return Box::pin(compress_video(app, fallback_opts)).await;
    }

    let target_bytes = target_size_bytes(opts.target_size_mb)?;
    let job_id = begin_compression_job()?;
    let _job_guard = CompressionJobGuard(job_id);
    let input_path = opts.input_path.clone();

    // resolve_output_path is advisory; atomically reserve the selected name
    // before FFmpeg's `-y` can touch it. The reservation remains owned across
    // adaptive retries, so another process cannot claim a retry gap. Begin the
    // owned job first so an immediate Cancel cannot race this async reservation.
    let reservation_path = opts.output_path.clone();
    let (input_size_bytes, reservation) = tokio::task::spawn_blocking(move || {
        let size = std::fs::metadata(input_path)
            .ok()
            .map(|metadata| metadata.len());
        (size, OutputReservation::create(reservation_path))
    })
    .await
    .map_err(|error| error.to_string())?;
    let mut output_reservation = reservation?;
    let total_attempts = max_adaptive_attempts(&opts, target_bytes.is_some());
    let mut smallest_oversize_bytes: Option<u64> = None;
    let mut attempt = initial_attempt(&opts);
    if attempt.try_hardware_decode
        && resident_export(&opts, &attempt.encoder).is_none()
        && !hardware_decode_available(&opts.input_path).await
    {
        // The smoke test already proved this input's hardware decode path
        // cannot initialise, so the first attempt goes straight to software
        // decode instead of failing mid-encode and restarting from zero.
        attempt.try_hardware_decode = false;
    }
    let mut attempt_index = 0usize;
    let mut size_retries_for_encoder = 0usize;
    let mut cpu_fallback_used = opts.gif_mode || opts.encoder == "libx264";
    let mut best_fit_bytes = None;
    let mut best_fit_bitrate_k = None;
    let mut best_fit_attempt: Option<CompressionAttempt> = None;
    let mut best_fit_attempt_index = None;
    let mut seen_attempts: std::collections::HashSet<(String, u32, bool)> =
        std::collections::HashSet::new();

    let audio_gains_db = if should_peak_normalize_audio(&opts) {
        let _ = app.emit(
            "compress-progress",
            serde_json::json!({
                "percent": 0,
                "eta": "Calculating...",
                "status": "Analyzing audio peak...",
                "attempt": 1,
                "attempt_total": total_attempts,
                "encoder": attempt.encoder.as_str(),
                "video_bitrate_k": attempt.video_bitrate_k,
                "gif_mode": false
            }),
        );
        match analyze_audio_peak_gains_db(&opts, job_id).await {
            Ok(gains_db) => gains_db,
            Err(error) if error == "Cancelled" => {
                vidcord_log("Compression cancelled during audio peak analysis.");
                remove_partial_output(&opts.output_path);
                let _ = app.emit(
                    "compress-done",
                    serde_json::json!({
                        "success": false,
                        "cancelled": true,
                        "message": "Cancelled."
                    }),
                );
                return Err(error);
            }
            Err(error) => {
                // Peak analysis is optional polish: a timeout or an
                // unparseable report degrades to encoding without gain
                // instead of failing the whole export.
                vidcord_log(&format!(
                    "Audio peak analysis failed; encoding without normalization gain: {error}"
                ));
                Vec::new()
            }
        }
    } else {
        Vec::new()
    };

    if opts.gif_mode
        && target_bytes.is_some()
        && clip_duration > GIF_PREFLIGHT_INITIAL_SECONDS * 2.0
    {
        // Flatten the join error into the creation error so both failure
        // shapes share the single log arm below instead of duplicating it.
        let sample_extension = gif_output_extension(&opts).to_string();
        match tokio::task::spawn_blocking(move || TemporaryOutput::create(&sample_extension))
            .await
            .map_err(|error| error.to_string())
            .and_then(|created| created)
        {
            Ok(preflight_output) => {
                let mut sample_duration = GIF_PREFLIGHT_INITIAL_SECONDS.min(clip_duration);
                loop {
                    let mut preflight_opts = opts.clone();
                    preflight_opts.start_time =
                        opts.start_time + ((clip_duration - sample_duration) * 0.5);
                    preflight_opts.end_time = preflight_opts.start_time + sample_duration;
                    preflight_opts.output_path = preflight_output.as_string();
                    let preflight_attempt = initial_attempt(&preflight_opts);
                    match run_ffmpeg_attempt(
                        &app,
                        &preflight_opts,
                        &preflight_attempt,
                        FfmpegRunContext {
                            attempt_index: 0,
                            total_attempts,
                            clip_duration: sample_duration,
                            job_id,
                            emit_progress: false,
                            audio_gains_db: Vec::new(),
                            batch: None,
                            // Sizing sample in a temporary output; discarded.
                            output_needs_faststart: false,
                            encode_threads: None,
                        },
                    )
                    .await
                    {
                        Ok(run) if run.cancelled => {
                            vidcord_log("Compression cancelled during GIF sizing sample.");
                            remove_partial_output(&opts.output_path);
                            let _ = app.emit(
                                "compress-done",
                                serde_json::json!({
                                    "success": false,
                                    "cancelled": true,
                                    "message": "Cancelled."
                                }),
                            );
                            return Err("Cancelled".to_string());
                        }
                        Ok(run) if run.exit_status.success() => {
                            let (Some(limit), Ok(metadata)) =
                                (target_bytes, std::fs::metadata(&preflight_opts.output_path))
                            else {
                                break;
                            };
                            let projected =
                                projected_gif_size(metadata.len(), sample_duration, clip_duration);
                            let can_extend = sample_duration < GIF_PREFLIGHT_EXTENDED_SECONDS
                                && clip_duration > GIF_PREFLIGHT_EXTENDED_SECONDS * 2.0;
                            if can_extend
                                && gif_projection_needs_extended_sample(projected, limit)
                            {
                                vidcord_log(&format!(
                                    "One-second GIF sizing sample projected {projected} bytes near the {limit}-byte target; extending the sample."
                                ));
                                sample_duration =
                                    GIF_PREFLIGHT_EXTENDED_SECONDS.min(clip_duration);
                                continue;
                            }
                            if let Some((adjusted, retries)) =
                                next_gif_attempt(&attempt, limit, projected, 0)
                            {
                                vidcord_log(&format!(
                                    "GIF sizing sample projected {projected} bytes; starting the full encode at quality step {retries}."
                                ));
                                attempt = adjusted;
                                size_retries_for_encoder = retries;
                            }
                            break;
                        }
                        Ok(run) => {
                            vidcord_log(&format!(
                                "GIF sizing sample failed (rc={:?}); continuing with the normal encode.",
                                run.exit_status.code()
                            ));
                            break;
                        }
                        Err(error) => {
                            vidcord_log(&format!(
                                "GIF sizing sample could not run ({error}); continuing with the normal encode."
                            ));
                            break;
                        }
                    }
                }
            }
            Err(error) => vidcord_log(&format!(
                "GIF sizing sample could not reserve temporary output ({error}); continuing with the normal encode."
            )),
        }
    }

    if should_preflight_standard_size(&opts, target_bytes, clip_duration) {
        let _ = app.emit(
            "compress-progress",
            serde_json::json!({
                "percent": 0,
                "eta": "Calculating...",
                "status": "Estimating output size…",
                "attempt": 1,
                "attempt_total": total_attempts,
                "encoder": attempt.encoder.as_str(),
                "video_bitrate_k": attempt.video_bitrate_k,
                "gif_mode": false,
                "lossless_trim": false
            }),
        );
        match estimate_size_from_sample(
            &app,
            &opts,
            &attempt,
            preflight_sample_seconds(clip_duration),
            FfmpegRunContext {
                attempt_index: 0,
                total_attempts,
                clip_duration,
                job_id,
                emit_progress: false,
                audio_gains_db: audio_gains_db.clone(),
                batch: None,
                // Template for the size preflight; the estimator marks its
                // own sample context non-final before running.
                output_needs_faststart: true,
                encode_threads: None,
            },
        )
        .await
        {
            Ok(Some(projected_bytes)) => {
                let target_bytes = target_bytes.expect("preflight requires a target size");
                if projected_bytes > target_bytes {
                    let next_bitrate = sample_bitrate(
                        attempt.video_bitrate_k,
                        target_bytes,
                        projected_bytes,
                        clip_duration,
                    );
                    if next_bitrate < attempt.video_bitrate_k {
                        attempt.video_bitrate_k = next_bitrate;
                        attempt.status =
                            format!("Compressing at {next_bitrate} kbps after size estimate...");
                    }
                } else if clip_duration >= SIZE_PREFLIGHT_MIN_DURATION_SECONDS
                    && (projected_bytes as f64) < target_bytes as f64 * UNDERFILL_RETRY_THRESHOLD
                {
                    let next_bitrate = adaptive_bitrate_for_underfill(
                        attempt.video_bitrate_k,
                        target_bytes,
                        projected_bytes,
                        opts.source_video_bitrate_k,
                    );
                    if next_bitrate > attempt.video_bitrate_k {
                        attempt.video_bitrate_k = next_bitrate;
                        attempt.status =
                            format!("Using more of the target at {next_bitrate} kbps...");
                    }
                }
            }
            Ok(None) => {}
            Err(error) if error == "Cancelled" => {
                remove_partial_output(&opts.output_path);
                let _ = app.emit(
                    "compress-done",
                    serde_json::json!({
                        "success": false,
                        "cancelled": true,
                        "message": "Cancelled."
                    }),
                );
                return Err(error);
            }
            Err(error) => vidcord_log(&format!(
                "Size estimate could not run; continuing with normal encoding: {error}"
            )),
        }
    }

    loop {
        if attempt_index >= total_attempts {
            break;
        }
        if !seen_attempts.insert((
            attempt.encoder.clone(),
            attempt.video_bitrate_k,
            attempt.try_hardware_decode,
        )) {
            break;
        }

        let candidate_output = if best_fit_bytes.is_some() {
            let output_path = opts.output_path.clone();
            match tokio::task::spawn_blocking(move || TemporaryOutput::create_sibling(&output_path))
                .await
            {
                Ok(Ok(output)) => Some(output),
                Ok(Err(error)) => {
                    vidcord_log(&format!(
                        "Could not reserve a refinement output; keeping the best target fit: {error}"
                    ));
                    break;
                }
                Err(error) => {
                    vidcord_log(&format!(
                        "Could not reserve a refinement output; keeping the best target fit: {error}"
                    ));
                    break;
                }
            }
        } else {
            None
        };
        let mut attempt_opts = std::borrow::Cow::Borrowed(&opts);
        if let Some(output) = &candidate_output {
            attempt_opts.to_mut().output_path = output.as_string();
        }

        let _ = app.emit(
            "compress-progress",
            serde_json::json!({
                "percent": 0,
                "eta": "Calculating...",
                "status": attempt.status.as_str(),
                "attempt": attempt_index + 1,
                "attempt_total": total_attempts,
                "encoder": attempt.encoder.as_str(),
                "video_bitrate_k": attempt.video_bitrate_k,
                "gif_mode": opts.gif_mode
            }),
        );

        let run = match run_ffmpeg_attempt(
            &app,
            &attempt_opts,
            &attempt,
            FfmpegRunContext {
                attempt_index,
                total_attempts,
                clip_duration,
                job_id,
                emit_progress: true,
                audio_gains_db: audio_gains_db.clone(),
                batch: None,
                output_needs_faststart: true,
                encode_threads: None,
            },
        )
        .await
        {
            Ok(run) => run,
            Err(error) => {
                vidcord_log(&format!("Compression worker failed: {error}"));
                if best_fit_bytes.is_some() {
                    vidcord_log(&format!(
                        "Target-size refinement failed; keeping the previous in-range output: {error}"
                    ));
                    break;
                }
                remove_partial_output(&opts.output_path);
                let _ = app.emit(
                    "compress-done",
                    serde_json::json!({"success": false, "message": error}),
                );
                return Err(error);
            }
        };
        if run.cancelled {
            vidcord_log("Compression cancelled by user.");
            remove_partial_output(&opts.output_path);
            let _ = app.emit(
                "compress-done",
                serde_json::json!({"success": false, "cancelled": true, "message": "Cancelled."}),
            );
            return Err("Cancelled".to_string());
        }

        if !run.exit_status.success() {
            if attempt.try_hardware_decode {
                let all_lines: Vec<&str> = run.last_lines.iter().map(String::as_str).collect();
                vidcord_log(&format!(
                    "Hardware decode failed with {}; retrying the same encoder with software decode. rc={:?}\n{}",
                    attempt.encoder,
                    run.exit_status.code(),
                    all_lines.join("\n")
                ));
                attempt_index += 1;
                attempt.try_hardware_decode = false;
                attempt.status = "Retrying with software decode...".into();
                continue;
            }
            if !cpu_fallback_used && attempt.encoder != "libx264" {
                let all_lines: Vec<&str> = run.last_lines.iter().map(String::as_str).collect();
                vidcord_log(&format!(
                    "Compression attempt failed with {}; retrying CPU fallback. rc={:?}\n{}",
                    attempt.encoder,
                    run.exit_status.code(),
                    all_lines.join("\n")
                ));
                cpu_fallback_used = true;
                size_retries_for_encoder = 0;
                attempt_index += 1;
                attempt = cpu_fallback_attempt(
                    attempt.video_bitrate_k,
                    "Retrying with CPU encoder...".into(),
                );
                continue;
            }

            let err_lines: Vec<&str> = run
                .last_lines
                .iter()
                .rev()
                .take(5)
                .map(String::as_str)
                .collect();
            let err_msg = format!(
                "Compression failed.\n\nFFmpeg Error:\n{}",
                err_lines.join("\n")
            );
            let all_lines: Vec<&str> = run.last_lines.iter().map(String::as_str).collect();
            vidcord_log(&format!(
                "Compression failed (rc={:?}):\n{}",
                run.exit_status.code(),
                all_lines.join("\n")
            ));
            if best_fit_bytes.is_some() {
                vidcord_log("Target-size refinement failed; keeping the previous in-range output.");
                break;
            }
            remove_partial_output(&opts.output_path);
            let _ = app.emit(
                "compress-done",
                serde_json::json!({"success": false, "message": err_msg}),
            );
            return Err(err_msg);
        }

        let output_size = match std::fs::metadata(&attempt_opts.output_path) {
            Ok(metadata) => metadata.len(),
            Err(error) => {
                let message =
                    format!("Compression finished but output file could not be read: {error}");
                vidcord_log(&message);
                if best_fit_bytes.is_some() {
                    vidcord_log(
                        "Target-size refinement output could not be read; keeping the previous in-range output.",
                    );
                    break;
                }
                remove_partial_output(&opts.output_path);
                let _ = app.emit(
                    "compress-done",
                    serde_json::json!({"success": false, "message": message}),
                );
                return Err(message);
            }
        };
        if run_produced_empty_output(&run, output_size) {
            if best_fit_bytes.is_some() {
                vidcord_log(
                    "Target-size refinement produced an empty output; keeping the previous in-range output.",
                );
                break;
            }
            vidcord_log("Compression produced an empty output; the selected range has no frames.");
            remove_partial_output(&opts.output_path);
            let _ = app.emit(
                "compress-done",
                serde_json::json!({"success": false, "message": EMPTY_OUTPUT_MESSAGE}),
            );
            return Err(EMPTY_OUTPUT_MESSAGE.to_string());
        }
        let output_is_small_enough = match target_bytes {
            Some(limit) => output_size <= limit,
            None => true,
        };
        if output_is_small_enough {
            let Some(limit) = target_bytes else {
                let message = format!("Compressed to {}.", format_size_mb(output_size));
                vidcord_log(&format!(
                    "Compression finished successfully: {} bytes with {} at {}k.",
                    output_size, attempt.encoder, attempt.video_bitrate_k
                ));
                let _ = app.emit(
                    "compress-done",
                    serde_json::json!({
                        "success": true,
                        "message": message,
                        "output_path": &opts.output_path,
                        "input_size_bytes": input_size_bytes,
                        "output_size_bytes": output_size,
                        "target_size_bytes": target_bytes,
                        "attempt": attempt_index + 1,
                        "attempt_total": total_attempts,
                        "encoder": attempt.encoder.as_str(),
                        "video_bitrate_k": attempt.video_bitrate_k
                    }),
                );
                output_reservation.commit();
                return Ok(opts.output_path);
            };

            let improved = match best_fit_bytes {
                Some(best) => output_size > best,
                None => true,
            };
            if improved {
                if let Some(candidate) = &candidate_output {
                    if let Err(error) = publish_candidate_output_blocking(
                        candidate.as_path(),
                        Path::new(&opts.output_path),
                    )
                    .await
                    {
                        vidcord_log(&format!(
                            "Could not publish a better in-range output; keeping the previous target fit: {error}"
                        ));
                        break;
                    }
                }
                best_fit_bytes = Some(output_size);
                best_fit_bitrate_k = Some(attempt.video_bitrate_k);
                best_fit_attempt = Some(CompressionAttempt {
                    encoder: attempt.encoder.clone(),
                    video_bitrate_k: attempt.video_bitrate_k,
                    status: attempt.status.clone(),
                    try_hardware_decode: attempt.try_hardware_decode,
                });
                best_fit_attempt_index = Some(attempt_index + 1);
            }

            if improved && !opts.gif_mode {
                if let Some((next_attempt, next_retries)) = next_underfill_attempt(
                    &attempt,
                    limit,
                    output_size,
                    size_retries_for_encoder,
                    opts.source_video_bitrate_k,
                ) {
                    if !seen_attempts.contains(&(
                        next_attempt.encoder.clone(),
                        next_attempt.video_bitrate_k,
                        next_attempt.try_hardware_decode,
                    )) {
                        attempt_index += 1;
                        attempt = next_attempt;
                        size_retries_for_encoder = next_retries;
                        continue;
                    }
                }
            }
            break;
        }

        smallest_oversize_bytes = match smallest_oversize_bytes {
            Some(current) if current <= output_size => Some(current),
            _ => Some(output_size),
        };

        vidcord_log(&format!(
            "Output too large ({} bytes > {} bytes); retrying.",
            output_size,
            target_bytes.unwrap_or(0)
        ));

        let limit = target_bytes.expect("oversize output requires a target size");
        let (next_attempt, next_oversize_retries, next_cpu_fallback_used) = if opts.gif_mode {
            let Some((next, retries)) =
                next_gif_attempt(&attempt, limit, output_size, size_retries_for_encoder)
            else {
                break;
            };
            (next, retries, true)
        } else {
            let Some(next) = next_oversize_attempt(
                &attempt,
                limit,
                output_size,
                size_retries_for_encoder,
                cpu_fallback_used,
            ) else {
                break;
            };
            next
        };
        if best_fit_bytes.is_some()
            && (next_attempt.encoder != attempt.encoder
                || next_attempt.video_bitrate_k <= best_fit_bitrate_k.unwrap_or(0))
        {
            break;
        }
        attempt_index += 1;
        attempt = next_attempt;
        size_retries_for_encoder = next_oversize_retries;
        cpu_fallback_used = next_cpu_fallback_used;
    }

    if let Some(output_size) = best_fit_bytes {
        let selected_attempt = best_fit_attempt
            .as_ref()
            .expect("a saved best fit has an encoder attempt");
        let selected_attempt_index = best_fit_attempt_index.unwrap_or(attempt_index + 1);
        let message = format!("Compressed to {}.", format_size_mb(output_size));
        vidcord_log(&format!(
            "Compression finished within the size target: {output_size} bytes with {} at {}k.",
            selected_attempt.encoder, selected_attempt.video_bitrate_k
        ));
        let _ = app.emit(
            "compress-done",
            serde_json::json!({
                "success": true,
                "message": message,
                "output_path": &opts.output_path,
                "input_size_bytes": input_size_bytes,
                "output_size_bytes": output_size,
                "target_size_bytes": target_bytes,
                "attempt": selected_attempt_index,
                "attempt_total": total_attempts,
                "encoder": selected_attempt.encoder.as_str(),
                "video_bitrate_k": selected_attempt.video_bitrate_k
            }),
        );
        output_reservation.commit();
        return Ok(opts.output_path);
    }

    let err_msg = match (smallest_oversize_bytes, target_bytes) {
        (Some(smallest), Some(limit)) => format!(
            "Compression could not reach target size. Smallest result was {}, above target {}.",
            format_size_mb(smallest),
            format_size_mb(limit)
        ),
        _ => "Compression could not reach the requested target size after retrying lower bitrates."
            .to_string(),
    };
    let _ = app.emit(
        "compress-done",
        serde_json::json!({
            "success": false,
            "message": err_msg,
            "smallest_output_size_bytes": smallest_oversize_bytes,
            "target_size_bytes": target_bytes
        }),
    );
    Err(err_msg)
}

pub async fn cancel_compression(_app: AppHandle) -> bool {
    let pids = {
        let mut state = compression_state()
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        let had_active_job = state.active_job_id.is_some();
        let pids = state.cancel_active();
        if !had_active_job {
            return false;
        }
        pids
    };

    if !pids.is_empty() {
        let _ = tokio::task::spawn_blocking(move || terminate_compression_processes(pids)).await;
    }
    true
}

fn still_owns_cancelled_process(job_id: u64, pid: u32) -> bool {
    compression_state()
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .owns_cancelled_process(job_id, pid)
}

/// Signal every owned process first, then share one graceful-exit window
/// across all of them: in a batch, the second FFmpeg must not keep encoding
/// while the first one uses up its full grace period alone.
fn terminate_compression_processes(pids: Vec<(u64, u32)>) {
    for &(_, pid) in &pids {
        signal_compression_process(pid);
    }
    let deadline = Instant::now() + Duration::from_secs(2);
    while Instant::now() < deadline {
        if pids
            .iter()
            .all(|&(job_id, pid)| !still_owns_cancelled_process(job_id, pid))
        {
            return;
        }
        std::thread::sleep(Duration::from_millis(25));
    }
    for &(job_id, pid) in &pids {
        if still_owns_cancelled_process(job_id, pid) {
            force_kill_compression_process(pid);
        }
    }
}

#[cfg(unix)]
fn signal_compression_process(pid: u32) {
    unsafe {
        libc::kill(pid as i32, libc::SIGTERM);
    }
}

#[cfg(unix)]
fn force_kill_compression_process(pid: u32) {
    vidcord_log("Compression did not exit after SIGTERM; sending SIGKILL.");
    unsafe {
        libc::kill(pid as i32, libc::SIGKILL);
    }
}

#[cfg(windows)]
fn signal_compression_process(pid: u32) {
    let _ = run_taskkill(pid, false, Duration::from_secs(2));
}

#[cfg(windows)]
fn force_kill_compression_process(pid: u32) {
    vidcord_log("Compression did not exit after taskkill; forcing process-tree termination.");
    let _ = run_taskkill(pid, true, Duration::from_secs(2));
}

#[cfg(windows)]
fn run_taskkill(pid: u32, force: bool, timeout: Duration) -> std::io::Result<bool> {
    use std::os::windows::process::CommandExt;
    let mut command = std::process::Command::new("taskkill");
    command
        .args(["/PID", &pid.to_string(), "/T"])
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .creation_flags(0x08000000)
        .stdin(Stdio::null());
    if force {
        command.arg("/F");
    }
    let mut child = command.spawn()?;
    let deadline = Instant::now() + timeout;
    loop {
        if let Some(status) = child.try_wait()? {
            return Ok(status.success());
        }
        if Instant::now() >= deadline {
            let _ = child.kill();
            let _ = child.wait();
            return Ok(false);
        }
        std::thread::sleep(Duration::from_millis(25));
    }
}

// ---------------------------------------------------------------------------
// Helpers
// ---------------------------------------------------------------------------

/// Case-insensitive ASCII substring search that avoids allocating a lowercased
/// copy of the haystack. Hot path during FFmpeg progress parsing.
pub fn contains_ascii_ci(haystack: &str, needle: &[u8]) -> bool {
    if needle.is_empty() {
        return true;
    }
    let hb = haystack.as_bytes();
    if hb.len() < needle.len() {
        return false;
    }
    hb.windows(needle.len())
        .any(|w| w.eq_ignore_ascii_case(needle))
}

/// Case-insensitive ASCII substring search against multiple needles in a
/// single pass. Returns true if ANY needle is found. This avoids walking the
/// same line twice when checking for both "error" and "warning".
pub fn contains_ascii_ci_any(haystack: &str, needles: &[&[u8]]) -> bool {
    let hb = haystack.as_bytes();
    needles.iter().any(|needle| {
        needle.is_empty()
            || (hb.len() >= needle.len()
                && hb
                    .windows(needle.len())
                    .any(|window| window.eq_ignore_ascii_case(needle)))
    })
}

pub fn parse_ffmpeg_time(line: &str) -> Option<f64> {
    let idx = line.find("time=")?;
    let rest = &line[idx + 5..];
    let end = rest.find(' ').unwrap_or(rest.len());
    let t = &rest[..end];
    if t == "N/A" {
        return None;
    }
    // Stream-copy status lines for sources with a negative start time
    // report negative times (time=-00:00:08.20); dropping the sign would
    // corrupt progress and ETA, so keep it.
    let (sign, t) = match t.strip_prefix('-') {
        Some(stripped) => (-1.0, stripped),
        None => (1.0, t),
    };
    // Avoid the per-line Vec<&str> allocation from `.split(':').collect()`.
    // FFmpeg emits dozens of progress lines per second; this runs on every one.
    let mut it = t.split(':');
    let h: f64 = it.next()?.parse().ok()?;
    let m: f64 = it.next()?.parse().ok()?;
    let s: f64 = it.next()?.parse().ok()?;
    if it.next().is_some() {
        return None;
    }
    Some(sign * (h * 3600.0 + m * 60.0 + s))
}

fn estimate_batch_eta_seconds(
    total_work_seconds: f64,
    completed_work_seconds: f64,
    elapsed_seconds: f64,
) -> Option<f64> {
    if !total_work_seconds.is_finite()
        || total_work_seconds <= 0.0
        || !completed_work_seconds.is_finite()
        || completed_work_seconds <= 0.0
        || !elapsed_seconds.is_finite()
        || elapsed_seconds <= 0.0
    {
        return None;
    }
    let remaining_work_seconds = (total_work_seconds - completed_work_seconds).max(0.0);
    if remaining_work_seconds <= 0.0 {
        return Some(0.0);
    }
    let rate = completed_work_seconds / elapsed_seconds;
    if !rate.is_finite() || rate <= 0.0 {
        return None;
    }
    Some(remaining_work_seconds / rate)
}

pub fn format_eta(secs: f64) -> String {
    if secs < 0.0 {
        return "Calculating...".to_string();
    }
    let s = secs as u64;
    let mins = s / 60;
    let secs = s % 60;
    if mins >= 60 {
        let h = mins / 60;
        let m = mins % 60;
        format!("{h}h {m}m {secs}s")
    } else {
        format!("{mins}m {secs}s")
    }
}

// Tests
// ---------------------------------------------------------------------------

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn acl_text_detection_handles_colon_delimited_allow_entries() {
        assert!(acl_text_has_allow_entry("group:alice:admin:80:allow:write"));
        assert!(!acl_text_has_allow_entry("group:everyone:deny:delete"));
    }

    #[cfg(unix)]
    #[test]
    fn temporary_output_uses_private_directory_and_cleans_up() {
        use std::os::unix::fs::PermissionsExt;

        let (path, directory) = {
            let output = TemporaryOutput::create("gif").unwrap();
            let path = output.path.clone();
            let directory = output.private_directory.clone().unwrap();
            assert!(path.ends_with("sample.gif"));
            assert_eq!(
                std::fs::metadata(&directory).unwrap().permissions().mode() & 0o077,
                0
            );
            assert_eq!(
                std::fs::metadata(&path).unwrap().permissions().mode() & 0o077,
                0
            );
            (path, directory)
        };

        assert!(!path.exists());
        assert!(!directory.exists());
    }

    #[cfg(unix)]
    #[test]
    fn private_output_parent_rejects_shared_non_sticky_directories() {
        use std::os::unix::fs::PermissionsExt;

        let unique = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let shared_parent = std::env::temp_dir().join(format!(
            "vidcord-shared-output-test-{}-{unique}",
            std::process::id()
        ));
        let protected_child = shared_parent.join("protected");
        std::fs::create_dir(&shared_parent).unwrap();
        std::fs::set_permissions(&shared_parent, std::fs::Permissions::from_mode(0o777)).unwrap();
        std::fs::create_dir(&protected_child).unwrap();
        std::fs::set_permissions(&protected_child, std::fs::Permissions::from_mode(0o700)).unwrap();

        assert!(private_output_parent(&protected_child).is_err());
        std::fs::set_permissions(&shared_parent, std::fs::Permissions::from_mode(0o700)).unwrap();
        std::fs::remove_dir(&protected_child).unwrap();
        std::fs::remove_dir(shared_parent).unwrap();
    }

    #[cfg(unix)]
    #[test]
    fn private_output_parent_resolves_symlinks_before_validation() {
        use std::os::unix::fs::PermissionsExt;

        let unique = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let temp_dir = std::env::temp_dir();
        let target = temp_dir.join(format!(
            "vidcord-private-target-{}-{unique}",
            std::process::id()
        ));
        let alias = temp_dir.join(format!(
            "vidcord-private-alias-{}-{unique}",
            std::process::id()
        ));
        std::fs::create_dir(&target).unwrap();
        std::fs::set_permissions(&target, std::fs::Permissions::from_mode(0o700)).unwrap();
        std::os::unix::fs::symlink(&target, &alias).unwrap();

        let resolved = private_output_parent(&alias).unwrap();
        assert_eq!(resolved, std::fs::canonicalize(&target).unwrap());

        std::fs::remove_file(alias).unwrap();
        std::fs::remove_dir(target).unwrap();
    }

    #[cfg(unix)]
    #[test]
    fn candidate_publish_does_not_inherit_symlink_target_permissions() {
        use std::os::unix::fs::PermissionsExt;

        let unique = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let directory = std::env::temp_dir().join(format!(
            "vidcord-publish-symlink-test-{}-{unique}",
            std::process::id()
        ));
        std::fs::create_dir(&directory).unwrap();
        std::fs::set_permissions(&directory, std::fs::Permissions::from_mode(0o700)).unwrap();
        let target = directory.join("target.txt");
        let destination = directory.join("output.mp4");
        let candidate = directory.join("candidate.mp4");
        std::fs::write(&target, b"private target").unwrap();
        std::fs::set_permissions(&target, std::fs::Permissions::from_mode(0o644)).unwrap();
        std::os::unix::fs::symlink(&target, &destination).unwrap();
        std::fs::write(&candidate, b"candidate output").unwrap();

        publish_candidate_output(&candidate, &destination).unwrap();

        assert!(!std::fs::symlink_metadata(&destination)
            .unwrap()
            .file_type()
            .is_symlink());
        assert_eq!(
            std::fs::metadata(&destination)
                .unwrap()
                .permissions()
                .mode()
                & 0o777,
            0o600
        );
        assert_eq!(std::fs::read(&target).unwrap(), b"private target");

        std::fs::remove_file(destination).unwrap();
        std::fs::remove_file(target).unwrap();
        std::fs::remove_dir(directory).unwrap();
    }

    #[cfg(unix)]
    #[test]
    fn candidate_publish_recreates_a_missing_destination() {
        let unique = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let temp_dir = std::env::temp_dir();
        let candidate = temp_dir.join(format!(
            "vidcord-missing-candidate-{}-{unique}.tmp",
            std::process::id()
        ));
        let destination = temp_dir.join(format!(
            "vidcord-missing-output-{}-{unique}.tmp",
            std::process::id()
        ));
        std::fs::write(&candidate, b"candidate").unwrap();

        publish_candidate_output(&candidate, &destination).unwrap();

        assert_eq!(std::fs::read(&destination).unwrap(), b"candidate");
        std::fs::remove_file(destination).unwrap();
    }

    #[cfg(unix)]
    #[test]
    fn candidate_copy_replaces_output_without_changing_unix_permissions() {
        let unique = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let temp_dir = std::env::temp_dir();
        let candidate = temp_dir.join(format!(
            "vidcord-candidate-test-{}-{unique}.tmp",
            std::process::id()
        ));
        let destination = temp_dir.join(format!(
            "vidcord-destination-test-{}-{unique}.tmp",
            std::process::id()
        ));
        std::fs::write(&candidate, b"candidate").unwrap();
        std::fs::write(&destination, b"previous output").unwrap();
        #[cfg(unix)]
        let permissions = {
            use std::os::unix::fs::PermissionsExt;
            std::fs::metadata(&destination)
                .unwrap()
                .permissions()
                .mode()
                & 0o777
        };

        copy_candidate_to_output(&candidate, &destination).unwrap();

        assert_eq!(std::fs::read(&destination).unwrap(), b"candidate");
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            assert_eq!(
                std::fs::metadata(&destination)
                    .unwrap()
                    .permissions()
                    .mode()
                    & 0o777,
                permissions
            );
        }
        std::fs::remove_file(candidate).unwrap();
        std::fs::remove_file(destination).unwrap();
    }

    #[test]
    fn test_parse_ffmpeg_time_normal() {
        let line = "frame=  120 fps= 30 q=28.0 size=    512kB time=00:00:04.00 bitrate=1048.6kbits/s speed=1.5x";
        assert_eq!(parse_ffmpeg_time(line), Some(4.0));
    }

    #[test]
    fn test_parse_ffmpeg_time_with_hours() {
        let line = "time=01:02:03.50 bitrate=500kbits/s";
        assert_eq!(parse_ffmpeg_time(line), Some(3723.5));
    }

    #[test]
    fn test_parse_ffmpeg_time_na() {
        let line = "time=N/A bitrate=N/A";
        assert_eq!(parse_ffmpeg_time(line), None);
    }

    #[test]
    fn test_parse_ffmpeg_time_negative() {
        let line = "time=-00:00:08.20 bitrate=500kbits/s";
        assert_eq!(parse_ffmpeg_time(line), Some(-8.2));
    }

    #[test]
    fn empty_output_detection_uses_diagnostics_and_size() {
        let run = |lines: &[&str]| FfmpegRunResult {
            exit_status: cancelled_exit_status(),
            last_lines: lines.iter().map(|line| line.to_string()).collect(),
            cancelled: false,
        };
        assert!(run_produced_empty_output(&run(&[]), 0));
        assert!(run_produced_empty_output(
            &run(&["[out#0/mp4 @ 0x1] Output file is empty, nothing was encoded"]),
            262
        ));
        assert!(!run_produced_empty_output(&run(&["frame= 10"]), 262));
        assert!(!run_produced_empty_output(&run(&[]), 1024));
    }

    #[test]
    fn path_redaction_replaces_full_paths_inside_text() {
        let text = "Input #0, mov,mp4, from '/home/user/Videos/clip.mp4':";
        let redacted = redact_path_substrings(text, &["/home/user/Videos/clip.mp4"]);
        assert_eq!(redacted, "Input #0, mov,mp4, from 'clip.mp4':");
        assert_eq!(
            redact_path_substrings("no paths here", &["/home/user/Videos/clip.mp4"]),
            "no paths here"
        );
        assert_eq!(redact_path_substrings("unchanged", &[""]), "unchanged");
    }

    #[test]
    fn test_parse_ffmpeg_time_missing() {
        let line = "frame=  10 fps=30";
        assert_eq!(parse_ffmpeg_time(line), None);
    }

    #[test]
    fn prioritized_audio_map_always_selects_exactly_one_stream() {
        assert_eq!(prioritized_audio_map(Some(2)), "0:a:2?");
        assert_eq!(prioritized_audio_map(None), "0:a:0?");
    }

    #[test]
    fn selected_audio_maps_preserve_manual_order_and_allow_no_audio() {
        assert_eq!(selected_audio_maps(Some(&[2, 0])), vec!["0:a:2", "0:a:0"]);
        assert!(selected_audio_maps(Some(&[])).is_empty());
    }

    #[test]
    fn merged_audio_filter_applies_each_gain_before_mixing() {
        assert_eq!(
            merged_audio_filter(&[0, 2], &[]),
            "[0:a:0][0:a:2]amix=inputs=2:duration=longest:normalize=0,volume=1/2[aout]"
        );
        assert_eq!(
            merged_audio_filter(&[1, 0, 3], &[Some(3.5), None, Some(12.0)]),
            concat!(
                "[0:a:1]volume=3.500000dB[anorm0];[0:a:3]volume=12.000000dB[anorm2];",
                "[anorm0][0:a:0][anorm2]amix=inputs=3:duration=longest:normalize=0,volume=1/3[aout]"
            )
        );
    }

    #[test]
    fn merge_requires_an_explicit_multi_track_selection() {
        let mut opts = retry_test_options("libx264", None);
        assert!(!should_merge_audio(&opts));
        opts.audio_merge_tracks = Some(true);
        assert!(!should_merge_audio(&opts));
        opts.audio_track_indices = Some(vec![1]);
        assert!(!should_merge_audio(&opts));
        opts.audio_track_indices = Some(vec![0, 1]);
        assert!(should_merge_audio(&opts));
        opts.remove_audio = true;
        assert!(!should_merge_audio(&opts));
    }

    #[test]
    fn audio_peak_reports_follow_selection_order_and_require_all_tracks() {
        let stderr = b"[volumedetect@peak1 @ 0x2] max_volume: -inf dB\n[volumedetect@peak0 @ 0x1] max_volume: -6.1 dB\n";
        assert_eq!(audio_peak_gains(stderr, 2), Ok(vec![Some(6.1), None]));
        assert!(audio_peak_gains(stderr, 3).is_err());
    }

    #[test]
    fn max_volume_parser_chooses_the_highest_sample_peak() {
        let stderr = b"[Parsed_volumedetect_0] max_volume: -12.5 dB\n[Parsed_volumedetect_1] max_volume: -2.0 dB\n";
        assert_eq!(parse_max_volume_db(stderr), Ok(Some(-2.0)));
        assert_eq!(peak_normalization_gain_db(Some(-2.0)), Some(2.0));
        assert_eq!(peak_normalization_filter(2.0), "volume=2.000000dB");
    }

    #[test]
    fn max_volume_parser_treats_silence_as_having_no_gain() {
        assert_eq!(
            parse_max_volume_db(b"[Parsed_volumedetect_0] max_volume: -inf dB\n"),
            Ok(None)
        );
        assert_eq!(peak_normalization_gain_db(None), None);
    }

    #[test]
    fn mixed_audio_peak_above_full_scale_is_attenuated() {
        let peak = parse_max_volume_db(b"[Parsed_astats_1] Peak level dB: 4.082397").unwrap();
        assert_eq!(peak_normalization_gain_db(peak), Some(-4.082397));
    }

    #[test]
    fn max_volume_parser_rejects_missing_reports() {
        assert!(parse_max_volume_db(b"mean_volume: -20.0 dB\n").is_err());
    }

    #[test]
    fn short_sample_only_reserves_one_burst_on_heavy_compression() {
        let mut opts = retry_test_options("libx264", Some(20.));
        opts.source_fps = Some(60.);
        opts.source_video_bitrate_k = Some(9000);
        assert!(should_preflight_standard_size(
            &opts,
            Some(20 * 1024 * 1024),
            12.
        ));
        assert!(!should_preflight_standard_size(
            &opts,
            Some(20 * 1024 * 1024),
            8.
        ));
        opts.output_fps = Some(30.);
        assert!(!should_preflight_standard_size(
            &opts,
            Some(20 * 1024 * 1024),
            12.
        ));
        opts.output_fps = None;
        opts.source_video_bitrate_k = Some(1000);
        assert!(!should_preflight_standard_size(
            &opts,
            Some(20 * 1024 * 1024),
            12.
        ));
        assert_eq!(sample_bitrate(10000, 1000, 1080, 12.), 9900);
        assert_eq!(sample_bitrate(10000, 1000, 1500, 12.), 9800);
        assert_eq!(
            sample_bitrate(10000, 1000, 1500, 60.),
            adaptive_bitrate_for_oversize(10000, 1000, 1500)
        );
    }

    #[test]
    fn source_capped_preflight_counts_audio_and_keeps_tight_targets() {
        let mut opts = retry_test_options("libx264", Some(8.));
        let target = Some(8 * 1024 * 1024);
        assert!(should_preflight_standard_size(&opts, target, 40.));
        opts.source_video_bitrate_k = Some(opts.video_bitrate_k);
        assert!(!should_preflight_standard_size(&opts, target, 40.));
        assert!(should_preflight_standard_size(&opts, target, 60.));
        opts.audio_track_indices = Some(vec![0, 1, 2, 3]);
        assert!(should_preflight_standard_size(&opts, target, 40.));
        opts.audio_merge_tracks = Some(true);
        assert!(!should_preflight_standard_size(&opts, target, 40.));
        opts.source_video_bitrate_k = Some(opts.video_bitrate_k + 1);
        assert!(should_preflight_standard_size(&opts, target, 40.));
    }

    #[test]
    fn target_size_preflight_skips_short_clips_and_scales_longer_samples() {
        let opts = retry_test_options("libx264", Some(8.0));
        assert!(!should_preflight_standard_size(&opts, Some(1024), 29.99));
        assert!(should_preflight_standard_size(&opts, Some(1024), 30.0));
        assert_eq!(preflight_sample_seconds(30.0), 3.75);
        assert_eq!(
            preflight_sample_seconds(600.0),
            SIZE_PREFLIGHT_SAMPLE_SECONDS
        );
        assert!(should_preflight_standard_size(&opts, Some(1024), 600.0));
        // No target, or a clip too short for a sample to beat a full encode.
        assert!(!should_preflight_standard_size(&opts, None, 30.0));
        assert!(!should_preflight_standard_size(&opts, Some(1024), 4.0));
    }

    #[test]
    fn bounded_record_reader_splits_cr_and_lf() {
        let mut reader = std::io::Cursor::new(b"first\nsecond\r\nthird".as_slice());
        let mut records = Vec::new();
        read_bounded_records(&mut reader, |record, truncated| {
            records.push((record.to_vec(), truncated));
        })
        .unwrap();

        assert_eq!(
            records,
            vec![
                (b"first".to_vec(), false),
                (b"second".to_vec(), false),
                (b"third".to_vec(), false),
            ]
        );
    }

    #[test]
    fn bounded_record_reader_discards_oversized_record_tail() {
        let mut input = vec![b'x'; MAX_FFMPEG_STDERR_RECORD_BYTES + 4096];
        input.extend_from_slice(b"\nnext\r");
        let mut reader = std::io::Cursor::new(input);
        let mut records = Vec::new();
        read_bounded_records(&mut reader, |record, truncated| {
            records.push((record.len(), truncated));
        })
        .unwrap();

        assert_eq!(
            records,
            vec![(MAX_FFMPEG_STDERR_RECORD_BYTES, true), (4, false)]
        );
    }

    #[test]
    fn test_format_eta_seconds_only() {
        assert_eq!(format_eta(45.0), "0m 45s");
    }

    #[test]
    fn test_format_eta_minutes_and_seconds() {
        assert_eq!(format_eta(125.0), "2m 5s");
    }

    #[test]
    fn test_format_eta_hours() {
        assert_eq!(format_eta(3661.0), "1h 1m 1s");
    }

    #[test]
    fn test_format_eta_negative() {
        assert_eq!(format_eta(-1.0), "Calculating...");
    }

    #[test]
    fn batch_eta_uses_remaining_work_and_elapsed_batch_throughput() {
        assert_eq!(estimate_batch_eta_seconds(120.0, 60.0, 10.0), Some(10.0));
        assert_eq!(estimate_batch_eta_seconds(120.0, 0.0, 10.0), None);
        assert_eq!(estimate_batch_eta_seconds(120.0, 120.0, 10.0), Some(0.0));
    }

    #[test]
    fn batch_progress_weights_aggregate_percent_by_clip_duration() {
        let mut tracker = BatchProgressState::new(2);
        tracker.set_item_duration(0, 60.0);
        tracker.set_item_duration(1, 180.0);
        assert_eq!(tracker.update(0, 50, "encoding").0, 12);
    }

    fn retry_test_options(encoder: &str, target_size_mb: Option<f64>) -> CompressOptions {
        CompressOptions {
            input_path: "input.mp4".into(),
            output_path: "output.mp4".into(),
            encoder: encoder.into(),
            video_bitrate_k: 900,
            source_video_bitrate_k: None,
            target_size_mb,
            start_time: 0.0,
            end_time: 60.0,
            remove_audio: false,
            audio_track_indices: None,
            audio_normalize: None,
            audio_merge_tracks: None,
            crop_aspect_ratio: None,
            output_fps: None,
            source_fps: None,
            nominal_rate: None,
            scale_filter: None,
            source_width: Some(1920),
            source_height: Some(1080),
            source_codec: None,
            source_pix_fmt: None,
            source_color_transfer: None,
            vaapi_device: None,
            gif_mode: false,
            gif_output_format: None,
            lossless_trim: false,
            fallback_output_path: None,
            fallback_target_size_mb: None,
        }
    }

    #[test]
    fn cpu_decode_budget_is_specific_to_scaled_avc() {
        let mut o = retry_test_options("libx264", Some(20.));
        o.source_codec = Some("h264".into());
        o.source_pix_fmt = Some("yuv420p".into());
        assert!(!limit_avc_decode(&o, 16));
        o.scale_filter = Some("854:480".into());
        assert!(limit_avc_decode(&o, 16));
        assert!(!limit_avc_decode(&o, 8));
        o.source_width = Some(3840);
        assert!(!limit_avc_decode(&o, 16));
        o.source_width = Some(1920);
        o.encoder = "h264_amf".into();
        assert!(!limit_avc_decode(&o, 16));
        o.encoder = "libx264".into();
        o.source_codec = Some("hevc".into());
        assert!(!limit_avc_decode(&o, 16));
    }

    #[test]
    fn split_decode_preserves_device_scaling_and_limits_cpu_load() {
        let mut o = retry_test_options("h264_amf", None);
        o.source_codec = Some("h264".into());
        o.source_pix_fmt = Some("yuv420p".into());
        assert_eq!(split_avc_decode(&o, &o.encoder, 12), Some(4));
        assert_eq!(split_avc_decode(&o, &o.encoder, 8), None);
        assert_eq!(split_avc_decode(&o, "hevc_amf", 16), None);
        o.source_width = Some(3840);
        o.source_height = Some(2160);
        assert_eq!(split_avc_decode(&o, &o.encoder, 16), Some(4));
        assert_eq!(split_avc_decode(&o, &o.encoder, 12), None);
        o.scale_filter = Some("854:480".into());
        assert_eq!(split_avc_decode(&o, &o.encoder, 16), None);
        o.scale_filter = None;
        o.source_codec = Some("hevc".into());
        assert_eq!(split_avc_decode(&o, &o.encoder, 16), None);
    }

    #[cfg(windows)]
    #[test]
    fn d3d11_av1_decode_preserves_software_scale_and_encoder_fallback() {
        let mut o = retry_test_options("libx264", None);
        o.source_codec = Some("av1".into());
        o.source_pix_fmt = Some("yuv420p".into());
        assert!(device_graph(&o, &o.encoder).is_none());
        o.scale_filter = Some("scale=854:480".into());
        assert!(device_graph(&o, &o.encoder).is_none());
        o.source_video_bitrate_k = Some(790);
        assert!(device_graph(&o, &o.encoder).is_none());
        o.source_video_bitrate_k = Some(8_000);
        let plan = device_graph(&o, &o.encoder).unwrap();
        assert_eq!(plan.device, "d3d11va");
        assert_eq!(plan.filter.as_deref(), Some("format=yuv420p,scale=854:480"));
        o.source_color_transfer = Some("smpte2084".into());
        assert!(device_graph(&o, &o.encoder).is_none());
        o.source_color_transfer = None;
        o.source_pix_fmt = Some("yuv420p10le".into());
        assert!(device_graph(&o, &o.encoder).is_none());
        o.source_pix_fmt = Some("yuv420p".into());
        o.source_codec = Some("h264".into());
        assert!(device_graph(&o, &o.encoder).is_none());
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn scaled_x264_mac_decode_preserves_filter_order_and_software_fallback() {
        let mut o = retry_test_options("libx264", None);
        o.source_codec = Some("av1".into());
        o.source_pix_fmt = Some("yuv420p".into());
        o.source_video_bitrate_k = Some(32_000);
        o.source_fps = Some(60.);
        assert!(device_graph(&o, &o.encoder).is_none());
        o.scale_filter = Some("854:480".into());
        for (rate, prefix) in [(None, ""), (Some(24.), "fps=24,")] {
            o.output_fps = rate;
            let plan = device_graph(&o, &o.encoder);
            assert_eq!(plan.is_some(), av1_hardware_available());
            if let Some(g) = plan {
                assert_eq!(g.device, "videotoolbox");
                assert_eq!(
                    g.filter.unwrap(),
                    format!("{prefix}format=yuv420p,scale=854:480,format=yuv420p")
                );
            }
        }
        o.output_fps = Some(90.);
        assert!(device_graph(&o, &o.encoder).is_none());
        o.output_fps = None;
        o.end_time = 0.5;
        assert!(device_graph(&o, &o.encoder).is_none());
        o.end_time = 10.;
        o.source_video_bitrate_k = Some(7999);
        assert!(device_graph(&o, &o.encoder).is_none());
        o.source_video_bitrate_k = Some(32_000);
        o.source_color_transfer = Some("smpte2084".into());
        assert!(device_graph(&o, &o.encoder).is_none());
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn videotoolbox_decode_requires_supported_sdr_av1() {
        let mut opts = retry_test_options("h264_videotoolbox", None);
        opts.scale_filter = Some("854:480".into());
        opts.source_pix_fmt = Some("yuv420p".into());
        assert!(device_graph(&opts, &opts.encoder).is_none());
        opts.source_codec = Some("av1".into());
        let plan = device_graph(&opts, &opts.encoder);
        assert_eq!(plan.is_some(), av1_hardware_available());
        if let Some(plan) = plan {
            assert_eq!(plan.device, "videotoolbox");
            assert_eq!(plan.filter.as_deref(), Some("scale=854:480,format=yuv420p"));
            opts.source_fps = Some(60.);
            opts.output_fps = Some(24.);
            let scaled = device_graph(&opts, &opts.encoder).unwrap();
            assert_eq!(
                scaled.filter.as_deref(),
                Some("fps=24,scale=854:480,format=yuv420p")
            );
            opts.output_fps = Some(120.);
            assert!(device_graph(&opts, &opts.encoder).is_none());
            opts.output_fps = None;
        }
        opts.source_color_transfer = Some("smpte2084".into());
        assert!(device_graph(&opts, &opts.encoder).is_none());
        opts.source_color_transfer = None;
        opts.source_pix_fmt = Some("yuv420p10le".into());
        assert!(device_graph(&opts, &opts.encoder).is_none());
    }

    #[test]
    fn device_graph_requires_compatible_filters_and_pixels() {
        let mut o = retry_test_options("h264_amf", None);
        assert!(device_graph(&o, &o.encoder).is_none());
        o.source_pix_fmt = Some("yuv420p".into());
        assert!(device_graph(&o, &o.encoder).unwrap().filter.is_none());
        o.scale_filter = Some("854:480".into());
        o.vaapi_device = Some("/dev/dri/renderD128".into());
        for (encoder, device, scale) in [
            ("h264_amf", "amf", "vpp_amf"),
            ("hevc_nvenc", "cuda", "scale_cuda"),
            ("h264_vaapi", "vaapi", "scale_vaapi"),
            ("h264_qsv", "qsv", "scale_qsv"),
        ] {
            let g = device_graph(&o, encoder).unwrap();
            assert_eq!(g.device, device);
            assert_eq!(
                g.filter.unwrap(),
                format!("{scale}=w=854:h=480:format=nv12")
            );
        }
        assert!(device_graph(&o, "libx264").is_none());
        for scale in ["853:480", "854:480,fps=24", "-2:480"] {
            o.scale_filter = Some(scale.into());
            assert!(device_graph(&o, &o.encoder).is_none());
        }
        o.scale_filter = None;
        o.output_fps = Some(24.);
        assert!(device_graph(&o, &o.encoder).is_none());
        o.output_fps = None;
        o.crop_aspect_ratio = Some("1:1".into());
        assert!(device_graph(&o, &o.encoder).is_none());
        o.crop_aspect_ratio = None;
        o.source_color_transfer = Some("smpte2084".into());
        assert!(device_graph(&o, &o.encoder).is_none());
    }

    #[test]
    fn test_valid_crop_aspect_ratio() {
        assert!(valid_crop_aspect_ratio(None));
        assert!(valid_crop_aspect_ratio(Some("off")));
        assert!(valid_crop_aspect_ratio(Some("16:9")));
        assert!(valid_crop_aspect_ratio(Some("1:1")));
        assert!(valid_crop_aspect_ratio(Some("9:16")));
        assert!(valid_crop_aspect_ratio(Some("4:3")));
        assert!(valid_crop_aspect_ratio(Some("3:4")));
        assert!(valid_crop_aspect_ratio(Some("4:5")));
        assert!(valid_crop_aspect_ratio(Some("5:4")));
        assert!(!valid_crop_aspect_ratio(Some("21:9")));
        assert!(!valid_crop_aspect_ratio(Some("invalid_crop")));
    }

    #[test]
    fn test_video_filter_adds_crop_before_fps_and_scale() {
        let mut opts = retry_test_options("libx264", None);
        opts.crop_aspect_ratio = Some("1:1".into());
        opts.output_fps = Some(30.0);
        opts.scale_filter = Some("scale=1280:720".into());

        assert_eq!(
            video_filter_for_encoder(&opts, "libx264"),
            Some("crop=min(iw\\,ih):min(iw\\,ih),fps=30,scale=1280:720".into())
        );
    }

    #[test]
    fn test_video_filter_adds_fps_before_software_scale() {
        let mut opts = retry_test_options("libx264", None);
        opts.output_fps = Some(30.0);
        opts.scale_filter = Some("scale=1280:720".into());

        assert_eq!(
            video_filter_for_encoder(&opts, "libx264"),
            Some("fps=30,scale=1280:720".into())
        );
    }

    #[test]
    fn test_video_filter_keeps_crop_dimensions_even_without_explicit_scale() {
        let mut opts = retry_test_options("libx264", None);
        opts.crop_aspect_ratio = Some("1:1".into());

        assert_eq!(
            video_filter_for_encoder(&opts, "libx264"),
            Some("crop=min(iw\\,ih):min(iw\\,ih),scale=trunc(iw/2)*2:trunc(ih/2)*2".into())
        );
    }

    #[test]
    fn test_video_filter_adds_fps_before_vaapi_upload() {
        let mut opts = retry_test_options("h264_vaapi", None);
        opts.output_fps = Some(24.0);
        opts.scale_filter = Some("1280:720".into());

        assert_eq!(
            video_filter_for_encoder(&opts, "h264_vaapi"),
            Some("fps=24,format=nv12,hwupload,scale_vaapi=1280:720".into())
        );
    }

    #[test]
    fn test_color_normalization_skips_standard_8bit_sdr() {
        let mut opts = retry_test_options("libx264", None);
        opts.source_pix_fmt = Some("yuv420p".into());
        opts.source_color_transfer = Some("bt709".into());

        assert_eq!(color_normalization_filter(&opts, false, false), None);
        assert_eq!(video_filter_for_encoder(&opts, "libx264"), None);
    }

    #[test]
    fn test_filter_help_rejects_unknown_filter_even_with_success_exit_status() {
        assert!(!filter_help_reports_available(
            true,
            b"",
            b"Unknown filter 'zscale'."
        ));
        assert!(filter_help_reports_available(true, b"Filter tonemap", b""));
        assert!(!filter_help_reports_available(
            false,
            b"Filter tonemap",
            b""
        ));
    }

    #[test]
    fn test_color_normalization_downconverts_10bit_sdr() {
        let mut opts = retry_test_options("libx264", None);
        opts.source_pix_fmt = Some("yuv422p10le".into());
        opts.source_color_transfer = Some("bt709".into());

        let color = color_normalization_filter(&opts, false, false).unwrap();
        assert_eq!(color.filter, "format=yuv420p");
        assert!(!color.tags_bt709);
        assert_eq!(
            video_filter_for_encoder(&opts, "libx264"),
            Some("format=yuv420p".into())
        );
    }

    #[test]
    fn test_hdr_color_normalization_requires_zscale_and_float_input() {
        let mut opts = retry_test_options("libx264", None);
        opts.source_pix_fmt = Some("yuv420p10le".into());
        opts.source_color_transfer = Some("smpte2084".into());

        let normalized = color_normalization_filter(&opts, true, true).unwrap();
        assert!(normalized.filter.contains("format=gbrpf32le,tonemap=hable"));
        assert!(normalized.filter.ends_with("format=yuv420p"));
        assert!(normalized.tags_bt709);

        let fallback = color_normalization_filter(&opts, true, false).unwrap();
        assert_eq!(fallback.filter, "format=yuv420p");
        assert!(!fallback.tags_bt709);
    }

    #[test]
    fn test_color_normalization_runs_before_crop_and_scale() {
        let mut opts = retry_test_options("libx264", None);
        opts.source_pix_fmt = Some("yuv422p10le".into());
        opts.crop_aspect_ratio = Some("1:1".into());
        opts.scale_filter = Some("scale=1280:720".into());

        assert_eq!(
            video_filter_for_encoder(&opts, "libx264"),
            Some("format=yuv420p,crop=min(iw\\,ih):min(iw\\,ih),scale=1280:720".into())
        );
    }

    #[test]
    fn test_downsampling_skips_color_conversion_for_discarded_frames() {
        let mut opts = retry_test_options("libx264", None);
        opts.source_pix_fmt = Some("yuv422p10le".into());
        opts.source_fps = Some(60.0);
        opts.output_fps = Some(30.0);

        assert_eq!(
            video_filter_for_encoder(&opts, "libx264").as_deref(),
            Some("fps=30,format=yuv420p")
        );
        opts.output_fps = Some(120.0);
        assert_eq!(
            video_filter_for_encoder(&opts, "libx264").as_deref(),
            Some("format=yuv420p,fps=120")
        );
    }

    #[test]
    fn test_gif_filter_uses_palette_and_reduces_quality_for_retry() {
        let mut opts = retry_test_options("gif", Some(10.0));
        opts.gif_mode = true;
        opts.output_fps = Some(15.0);
        opts.scale_filter = Some("scale=854:480".into());
        let first = initial_attempt(&opts);
        let retry = CompressionAttempt {
            encoder: "gif".into(),
            video_bitrate_k: 225,
            status: String::new(),
            try_hardware_decode: false,
        };

        assert!(gif_filter(&opts, &first).contains("scale=854:480"));
        let retry_filter = gif_filter(&opts, &retry);
        let palette_filter = gif_palette_filter(&opts, &retry);
        assert!(palette_filter.contains("palettegen"));
        assert!(palette_filter.contains("scale=426:240"));
        assert!(!palette_filter.contains("split"));
        assert!(!retry_filter.contains("palettegen"));
        assert!(!retry_filter.contains("split"));
        assert!(retry_filter.contains("paletteuse"));
        assert!(retry_filter.contains("scale=426:240"));
        assert!(retry_filter.contains("fps=15,"));
    }

    #[test]
    fn test_gif_filter_preserves_selected_fps_and_trades_spatial_quality() {
        let mut opts = retry_test_options("gif", Some(10.0));
        opts.gif_mode = true;
        opts.output_fps = Some(50.0);
        opts.scale_filter = Some("scale=854:480".into());
        let first = initial_attempt(&opts);
        let filter = gif_filter(&opts, &first);

        assert!(filter.contains("fps=50,"));
        assert!(filter.contains("scale=468:262"));
    }

    #[test]
    fn test_output_fps_validation_rejects_invalid_values() {
        assert!(valid_output_fps(None));
        assert!(valid_output_fps(Some(60.0)));
        assert!(!valid_output_fps(Some(0.0)));
        assert!(!valid_output_fps(Some(f64::INFINITY)));
        assert!(!valid_output_fps(Some(1000.1)));
        assert!(valid_gif_fps(true, Some(15.0)));
        assert!(valid_gif_fps(true, Some(30.0)));
        assert!(valid_gif_fps(true, Some(50.0)));
        assert!(!valid_gif_fps(true, Some(60.0)));
        assert!(!valid_gif_fps(true, Some(24.0)));
        assert!(!valid_gif_fps(true, None));
        assert!(valid_gif_fps(false, Some(24.0)));
    }

    #[test]
    fn test_scale_filter_validation_accepts_only_generated_forms() {
        assert!(valid_scale_filter(None));
        assert!(valid_scale_filter(Some("scale=1280:720")));
        assert!(valid_scale_filter(Some("1280:720")));
        assert!(valid_scale_filter(Some(
            "scale=trunc(iw/2)*2:trunc(ih/2)*2"
        )));
        assert!(valid_scale_filter(Some("iw:ih")));
        assert!(!valid_scale_filter(Some("scale=0:720")));
        assert!(!valid_scale_filter(Some("scale=1280:720,movie=secret")));
        assert!(!valid_scale_filter(Some("movie=/tmp/secret")));
    }

    #[test]
    fn vaapi_uses_average_for_timestamp_clock_rates_only() {
        let mut opts = retry_test_options("h264_vaapi", Some(20.0));
        opts.source_fps = Some(90.003);
        opts.nominal_rate = Some(1_000_000.0);
        assert_eq!(vaapi_rate_override(&opts, "h264_vaapi"), opts.source_fps);
        assert_eq!(vaapi_rate_override(&opts, "libx264"), None);
        opts.output_fps = Some(30.0);
        assert_eq!(vaapi_rate_override(&opts, "h264_vaapi"), None);
        opts.output_fps = None;
        opts.nominal_rate = Some(120.0);
        assert_eq!(vaapi_rate_override(&opts, "h264_vaapi"), None);
        opts.source_fps = Some(1_000_000.0);
        opts.nominal_rate = opts.source_fps;
        assert_eq!(vaapi_rate_override(&opts, "h264_vaapi"), None);
    }

    #[test]
    fn target_size_rate_control_caps_peak_bitrate() {
        assert_eq!(
            target_rate_control_args("h264_nvenc", 900, true),
            vec!["-maxrate", "900k", "-bufsize", "1800k"]
                .into_iter()
                .map(String::from)
                .collect::<Vec<_>>()
        );
        assert!(target_rate_control_args("h264_nvenc", 900, false).is_empty());
    }

    #[test]
    fn lossless_faststart_skips_large_inputs() {
        assert!(should_use_lossless_faststart(Some(256 * 1024 * 1024)));
        assert!(!should_use_lossless_faststart(Some(256 * 1024 * 1024 + 1)));
        assert!(should_use_lossless_faststart(None));
    }

    #[test]
    fn encode_faststart_skips_samples_and_non_mp4_outputs() {
        let opts = retry_test_options("libx264", Some(25.0));
        // The delivered file pays for moov relocation; samples and
        // refinement candidates do not.
        assert!(should_apply_faststart(&opts, true));
        assert!(!should_apply_faststart(&opts, false));

        let mut webm = retry_test_options("libx264", None);
        webm.output_path = "output.webm".into();
        assert!(!should_apply_faststart(&webm, true));

        let mut gif = retry_test_options("gif", None);
        gif.gif_mode = true;
        assert!(!should_apply_faststart(&gif, true));

        let mut lossless = retry_test_options("libx264", None);
        lossless.lossless_trim = true;
        assert!(!should_apply_faststart(&lossless, true));
    }

    #[test]
    fn batch_thread_budget_splits_cores_across_concurrent_encodes() {
        assert_eq!(thread_budget_for_cores(16, 2), Some(8));
        assert_eq!(thread_budget_for_cores(8, 2), Some(4));
        assert_eq!(thread_budget_for_cores(3, 2), Some(1));
        // Nothing worth splitting: leave FFmpeg's default alone.
        assert_eq!(thread_budget_for_cores(1, 2), None);
        assert_eq!(thread_budget_for_cores(0, 2), None);
        assert_eq!(thread_budget_for_cores(8, 1), None);
        assert_eq!(thread_budget_for_cores(8, 0), None);
        // Serial batch mode never budgets.
        assert_eq!(batch_encode_threads(true), None);
    }

    #[test]
    fn only_software_encoders_use_cpu_thread_budgets() {
        assert!(encoder_uses_cpu_threads("libx264"));
        assert!(encoder_uses_cpu_threads("libx265"));
        assert!(!encoder_uses_cpu_threads("h264_nvenc"));
        assert!(!encoder_uses_cpu_threads("hevc_qsv"));
        assert!(!encoder_uses_cpu_threads("h264_vaapi"));
        assert!(!encoder_uses_cpu_threads("h264_videotoolbox"));
        assert!(!encoder_uses_cpu_threads("gif"));
        assert!(!encoder_uses_cpu_threads("copy"));
    }

    #[test]
    fn hardware_decode_smoke_test_decodes_one_frame_with_hwaccel_auto() {
        let args = hardware_decode_smoke_test_args("input.mp4");
        assert!(args.windows(2).any(|pair| pair == ["-hwaccel", "auto"]));
        assert!(args.windows(2).any(|pair| pair == ["-frames:v", "1"]));
        // Bounded and discarded: one frame into the null muxer, never a
        // real output file.
        let tail: Vec<&str> = args.iter().rev().take(3).map(String::as_str).collect();
        assert_eq!(tail, vec!["-", "null", "-f"]);
        assert!(args.iter().any(|arg| arg == "input.mp4"));
    }

    #[test]
    fn mp4_output_detection_is_case_insensitive_and_container_specific() {
        assert!(is_mp4_output("/tmp/output.mp4"));
        assert!(is_mp4_output("/tmp/output.MP4"));
        assert!(!is_mp4_output("/tmp/output.mov"));
        assert!(!is_mp4_output("/tmp/output"));
    }

    #[test]
    fn test_vaapi_device_validation_rejects_untrusted_values() {
        assert!(valid_vaapi_device(None));
        #[cfg(target_os = "linux")]
        {
            assert!(valid_vaapi_device(Some("/dev/dri/renderD128")));
            assert!(!valid_vaapi_device(Some("/dev/dri/card0")));
            assert!(!valid_vaapi_device(Some("/tmp/renderD128")));
            assert!(!valid_vaapi_device(Some("/dev/dri/renderD128,extra=value")));
        }
        #[cfg(not(target_os = "linux"))]
        assert!(!valid_vaapi_device(Some("/dev/dri/renderD128")));
    }

    #[test]
    fn test_time_range_validation_rejects_non_finite_and_negative_values() {
        assert!(valid_time_range(0.0, 60.0));
        assert!(valid_time_range(10.0, 10.001));
        assert!(!valid_time_range(-1.0, 60.0));
        assert!(!valid_time_range(10.0, 10.0));
        assert!(!valid_time_range(10.0, 9.0));
        assert!(!valid_time_range(f64::NAN, 60.0));
        assert!(!valid_time_range(0.0, f64::INFINITY));
    }

    #[test]
    fn lossless_trim_requires_unmodified_media_settings() {
        let mut opts = retry_test_options("libx264", None);
        opts.lossless_trim = true;
        assert!(valid_lossless_trim_options(&opts));

        opts.output_fps = Some(30.0);
        assert!(!valid_lossless_trim_options(&opts));

        opts.output_fps = None;
        opts.remove_audio = true;
        assert!(valid_lossless_trim_options(&opts));

        opts.remove_audio = false;
        opts.crop_aspect_ratio = Some("1:1".into());
        assert!(!valid_lossless_trim_options(&opts));
    }

    #[test]
    fn test_target_size_validation_rejects_invalid_and_overflowing_values() {
        assert_eq!(target_size_bytes(None), Ok(None));
        assert_eq!(target_size_bytes(Some(1.0)), Ok(Some(1024 * 1024)));
        assert!(target_size_bytes(Some(0.0)).is_err());
        assert!(target_size_bytes(Some(f64::NAN)).is_err());
        assert!(target_size_bytes(Some(f64::MAX)).is_err());
    }

    #[test]
    fn test_adaptive_retry_reduces_selected_encoder_before_cpu_fallback() {
        let mut attempt = CompressionAttempt {
            encoder: "h264_nvenc".into(),
            video_bitrate_k: 900,
            status: "Compressing...".into(),
            try_hardware_decode: true,
        };

        let (next, retries, cpu_used) =
            next_oversize_attempt(&attempt, 1_000, 2_000, 0, false).unwrap();
        assert_eq!(next.encoder, "h264_nvenc");
        assert_eq!(next.video_bitrate_k, 427);
        assert_eq!(retries, 1);
        assert!(!cpu_used);

        attempt = next;
        let (next, retries, cpu_used) =
            next_oversize_attempt(&attempt, 1_000, 1_500, retries, cpu_used).unwrap();
        assert_eq!(next.encoder, "h264_nvenc");
        assert_eq!(next.video_bitrate_k, 270);
        assert_eq!(retries, 2);
        assert!(!cpu_used);

        attempt = next;
        let (next, retries, cpu_used) =
            next_oversize_attempt(&attempt, 1_000, 1_500, retries, cpu_used).unwrap();
        assert_eq!(next.encoder, "libx264");
        assert_eq!(next.video_bitrate_k, 171);
        assert_eq!(retries, 0);
        assert!(cpu_used);
    }

    #[test]
    fn test_cpu_adaptive_retry_caps_without_cpu_fallback_duplication() {
        let first = CompressionAttempt {
            encoder: "libx264".into(),
            video_bitrate_k: 900,
            status: "Compressing...".into(),
            try_hardware_decode: false,
        };
        let (second, retries, cpu_used) =
            next_oversize_attempt(&first, 1_000, 2_000, 0, true).unwrap();
        assert_eq!(second.encoder, "libx264");
        assert_eq!(second.video_bitrate_k, 427);
        assert_eq!(retries, 1);
        assert!(cpu_used);

        let (third, retries, cpu_used) =
            next_oversize_attempt(&second, 1_000, 2_000, retries, cpu_used).unwrap();
        assert_eq!(third.video_bitrate_k, 202);
        assert_eq!(retries, 2);
        assert!(next_oversize_attempt(&third, 1_000, 2_000, retries, cpu_used).is_none());
    }

    #[test]
    fn test_adaptive_bitrate_has_safety_margin_and_minimum() {
        assert_eq!(adaptive_bitrate_for_oversize(1_000, 900, 1_000), 855);
        assert_eq!(adaptive_bitrate_for_oversize(120, 1, 10_000), 100);
    }

    #[test]
    fn test_adaptive_bitrate_for_underfill_scales_with_measured_ratio() {
        // Delivered 80% of the target: scale by the measured ratio with the
        // shared size safety factor (1000 * 1.25 * 0.95).
        assert_eq!(
            adaptive_bitrate_for_underfill(1_000, 1_000, 800, None),
            1_187
        );
        // The 1.5x per-pass step cap still bounds a single refinement.
        assert_eq!(
            adaptive_bitrate_for_underfill(1_000, 1_000, 500, None),
            1_500
        );
        // The source bitrate still caps the refinement.
        assert_eq!(
            adaptive_bitrate_for_underfill(1_000, 1_000, 800, Some(1_100)),
            1_100
        );
        // A zero-byte output never scales the bitrate.
        assert_eq!(adaptive_bitrate_for_underfill(1_000, 1_000, 0, None), 1_000);
    }

    #[test]
    fn test_underfill_retry_accepts_attempts_at_eighty_five_percent_fill() {
        let attempt = CompressionAttempt {
            encoder: "libx264".into(),
            video_bitrate_k: 1_000,
            status: "Compressing...".into(),
            try_hardware_decode: false,
        };
        // At or above 85% of the target the attempt is the best fit; no
        // refinement encode runs.
        assert!(next_underfill_attempt(&attempt, 1_000, 850, 0, None).is_none());
        assert!(next_underfill_attempt(&attempt, 1_000, 900, 0, None).is_none());
        // Below 85% the refinement scales by the measured delivered ratio.
        let (next, retries) = next_underfill_attempt(&attempt, 1_000, 800, 0, None).unwrap();
        assert_eq!(next.video_bitrate_k, 1_187);
        assert_eq!(next.encoder, "libx264");
        assert_eq!(retries, 1);
        // The per-encoder retry limit still applies.
        assert!(
            next_underfill_attempt(&attempt, 1_000, 500, SIZE_RETRY_LIMIT_PER_ENCODER, None)
                .is_none()
        );
    }

    #[test]
    fn preflight_sample_is_taken_from_mid_clip() {
        assert_eq!(preflight_sample_start(0.0, 30.0, 3.75), 13.125);
        assert_eq!(preflight_sample_start(10.0, 30.0, 3.75), 23.125);
        // A sample as long as (or longer than) the clip starts at the head.
        assert_eq!(preflight_sample_start(5.0, 4.0, 4.0), 5.0);
        assert_eq!(preflight_sample_start(5.0, 3.0, 4.0), 5.0);
    }

    #[test]
    fn size_projection_has_no_built_in_margin() {
        // The projection is the raw scale-up; SIZE_TARGET_SAFETY is applied
        // once, when the projection becomes a bitrate decision.
        assert_eq!(projected_size_from_sample(1_000, 2.0, 10.0), 5_000);
        assert_eq!(projected_size_from_sample(1_000, 0.0, 10.0), 1_000);
        assert_eq!(projected_size_from_sample(1_000, 2.0, f64::INFINITY), 1_000);
    }

    #[test]
    fn size_target_jobs_use_the_veryfast_x264_preset() {
        assert_eq!(
            encoder_preset_args("libx264", true),
            vec!["-preset".to_string(), "veryfast".to_string()]
        );
        assert_eq!(
            encoder_preset_args("libx264", false),
            vec!["-preset".to_string(), "fast".to_string()]
        );
        // Only libx264 changes; x265 keeps fast either way.
        assert_eq!(
            encoder_preset_args("libx265", true),
            vec!["-preset".to_string(), "fast".to_string()]
        );
    }

    #[test]
    fn test_adaptive_attempt_caps() {
        let hardware = retry_test_options("h264_nvenc", Some(100.0));
        let cpu = retry_test_options("libx264", Some(100.0));
        let no_target = retry_test_options("h264_nvenc", None);

        assert_eq!(
            max_adaptive_attempts(&hardware, true),
            6 + usize::from(!cfg!(any(target_os = "windows", target_os = "macos")))
        );
        assert_eq!(max_adaptive_attempts(&cpu, true), 3);
        assert_eq!(
            max_adaptive_attempts(&no_target, false),
            2 + usize::from(!cfg!(any(target_os = "windows", target_os = "macos")))
        );
        assert_eq!(max_adaptive_attempts(&cpu, false), 1);
        assert_eq!(initial_attempt(&no_target).video_bitrate_k, 900);
        assert_eq!(
            initial_attempt(&no_target).try_hardware_decode,
            !cfg!(any(target_os = "windows", target_os = "macos"))
        );
    }

    #[test]
    fn test_hardware_target_policy_runs_cpu_adjusted_retry() {
        let opts = retry_test_options("h264_nvenc", Some(100.0));
        let mut attempts = vec![initial_attempt(&opts)];
        let mut oversize_retries = 0;
        let mut cpu_fallback_used = false;

        for output_size in [2_000, 1_500, 1_300, 1_300, 1_300] {
            let (next, next_retries, next_cpu_used) = next_oversize_attempt(
                attempts.last().unwrap(),
                1_000,
                output_size,
                oversize_retries,
                cpu_fallback_used,
            )
            .unwrap();
            attempts.push(next);
            oversize_retries = next_retries;
            cpu_fallback_used = next_cpu_used;
        }

        assert_eq!(
            attempts.len() + usize::from(!cfg!(any(target_os = "windows", target_os = "macos"))),
            max_adaptive_attempts(&opts, true)
        );
        assert_eq!(
            attempts
                .iter()
                .map(|attempt| attempt.encoder.as_str())
                .collect::<Vec<_>>(),
            vec![
                "h264_nvenc",
                "h264_nvenc",
                "h264_nvenc",
                "libx264",
                "libx264",
                "libx264"
            ]
        );
        assert!(attempts[3].video_bitrate_k < attempts[2].video_bitrate_k);
        assert!(next_oversize_attempt(
            attempts.last().unwrap(),
            1_000,
            1_300,
            oversize_retries,
            cpu_fallback_used,
        )
        .is_none());
    }

    #[test]
    fn gif_projection_scales_sample_size_with_a_safety_margin() {
        assert_eq!(projected_gif_size(1_000, 2.0, 10.0), 5_500);
        assert_eq!(projected_gif_size(1_000, 0.0, 10.0), 1_000);
        assert!(gif_projection_needs_extended_sample(800, 1_000));
        assert!(gif_projection_needs_extended_sample(1_250, 1_000));
        assert!(!gif_projection_needs_extended_sample(799, 1_000));
        assert!(!gif_projection_needs_extended_sample(1_251, 1_000));
    }

    #[test]
    fn compression_state_prevents_overlapping_jobs_and_stale_cleanup() {
        let mut state = CompressionState {
            next_job_id: 0,
            active_job_id: None,
            processes: HashSet::new(),
            cancelled: false,
        };

        let first = state.try_begin_job().unwrap();
        assert!(state.try_begin_job().is_none());
        assert!(state.register_process(first, 42));
        assert!(state.register_process(first, 43));
        let mut cancelled = state.cancel_active();
        cancelled.sort_unstable();
        assert_eq!(cancelled, vec![(first, 42), (first, 43)]);
        assert!(state.cancel_active().is_empty());
        assert!(state.is_cancelled(first));
        assert!(state.owns_cancelled_process(first, 42));
        assert!(state.owns_cancelled_process(first, 43));

        state.finish_job(first);
        let second = state.try_begin_job().unwrap();
        assert_ne!(first, second);
        state.finish_job(first);
        assert_eq!(state.active_job_id, Some(second));
    }

    #[test]
    fn resource_contention_errors_trigger_serial_fallback_detection() {
        assert!(is_resource_contention_error(
            "Device busy while opening NVENC"
        ));
        assert!(is_resource_contention_error("No free surfaces available"));
        assert!(is_resource_contention_error("Failed to initialize encoder"));
        assert!(is_resource_contention_error(
            "Failed to create a hardware device"
        ));
        assert!(is_resource_contention_error("Session limit reached"));
        assert!(is_resource_contention_error("Encoder is busy"));
        assert!(!is_resource_contention_error("Invalid input file"));
    }

    #[test]
    fn batch_scheduler_allows_two_workers_then_drains_to_one() {
        assert!(batch_can_launch(false, 0));
        assert!(batch_can_launch(false, 1));
        assert!(!batch_can_launch(false, DEFAULT_BATCH_CONCURRENCY));
        assert!(batch_can_launch(true, 0));
        assert!(!batch_can_launch(true, 1));
    }

    #[test]
    fn batch_progress_tracks_active_and_completed_items() {
        let mut tracker = BatchProgressState::new(2);
        assert_eq!(tracker.update(0, 25, "encoding"), (12, 1, 0, 0.25));
        assert_eq!(tracker.active.len(), 1);
        assert_eq!(tracker.update(0, 100, "completed"), (50, 0, 1, 1.0));
        assert_eq!(tracker.update(1, 100, "failed"), (100, 0, 2, 2.0));
    }

    #[test]
    fn batch_retries_collisions_and_only_cleans_its_own_file() {
        let dir = tempfile::tempdir().unwrap();
        let base = dir.path().join("clip-vidcord.mp4");
        std::fs::write(&base, b"keep").unwrap();
        let first = OutputReservation::batch(base.clone()).unwrap();
        let second = OutputReservation::batch(base.clone()).unwrap();
        assert!(first.path.ends_with("clip-vidcord-1.mp4"));
        assert!(second.path.ends_with("clip-vidcord-2.mp4"));
        let path = second.path.clone();
        drop(second);
        assert!(!path.exists());
        assert!(first.path.exists());
        assert_eq!(std::fs::read(base).unwrap(), b"keep");
    }

    #[test]
    fn output_reservation_never_clobbers_and_cleans_uncommitted_files() {
        let unique = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let dir = std::env::temp_dir().join(format!(
            "vidcord-output-reservation-{}-{unique}",
            std::process::id()
        ));
        std::fs::create_dir_all(&dir).unwrap();

        let existing = dir.join("existing.mp4");
        std::fs::write(&existing, b"original").unwrap();
        assert!(OutputReservation::create(existing.to_string_lossy().into_owned()).is_err());
        assert_eq!(std::fs::read(&existing).unwrap(), b"original");

        let temporary = dir.join("temporary.mp4");
        let reservation =
            OutputReservation::create(temporary.to_string_lossy().into_owned()).unwrap();
        assert!(temporary.exists());
        drop(reservation);
        assert!(!temporary.exists());

        let completed = dir.join("completed.mp4");
        let mut reservation =
            OutputReservation::create(completed.to_string_lossy().into_owned()).unwrap();
        std::fs::write(&completed, b"encoded").unwrap();
        reservation.commit();
        drop(reservation);
        assert_eq!(std::fs::read(&completed).unwrap(), b"encoded");

        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn cancelled_batch_outputs_are_removed_and_reclassified() {
        let unique = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let output = std::env::temp_dir().join(format!(
            "vidcord-cancelled-batch-output-{}-{unique}.mp4",
            std::process::id()
        ));
        std::fs::write(&output, b"encoded").unwrap();

        let mut results = vec![BatchItemResult {
            id: 1,
            success: true,
            cancelled: false,
            message: "Compressed".to_string(),
            output_path: Some(output.to_string_lossy().into_owned()),
        }];

        discard_cancelled_batch_outputs(&mut results);

        assert!(!output.exists());
        assert!(!results[0].success);
        assert!(results[0].cancelled);
        assert!(results[0].output_path.is_none());
        assert_eq!(
            results[0].message,
            "Discarded because batch processing was cancelled."
        );
    }

    #[test]
    fn test_encoder_name_valid() {
        assert!(valid_encoder_name("libx264"));
        assert!(valid_encoder_name("h264_nvenc"));
        assert!(valid_encoder_name("h264_vaapi"));
    }

    #[test]
    fn test_encoder_name_invalid() {
        assert!(!valid_encoder_name(""));
        assert!(!valid_encoder_name("libx264; rm -rf /"));
        assert!(!valid_encoder_name("../../../bin/sh"));
        assert!(!valid_encoder_name("libx264 -vf evil"));
    }

    #[test]
    fn test_contains_ascii_ci_any() {
        assert!(contains_ascii_ci_any(
            "ERROR: something broke",
            &[b"error", b"warning"]
        ));
        assert!(contains_ascii_ci_any(
            "WaRnInG: deprecated",
            &[b"error", b"warning"]
        ));
        assert!(contains_ascii_ci_any("warning only", &[b"warning"]));
        assert!(!contains_ascii_ci_any(
            "nothing matches",
            &[b"error", b"warning"]
        ));
        assert!(!contains_ascii_ci_any("", &[b"error", b"warning"]));
        assert!(!contains_ascii_ci_any("err", &[b"error"]));
        // Empty needle is vacuously contained
        assert!(contains_ascii_ci_any("anything", &[b""]));
        // No needles
        assert!(!contains_ascii_ci_any("anything", &[]));
    }

    #[test]
    fn test_contains_ascii_ci() {
        assert!(contains_ascii_ci("frame=120 time=00:00:04", b"time"));
        assert!(contains_ascii_ci("ERROR: something broke", b"error"));
        assert!(contains_ascii_ci("WaRnInG: deprecated", b"warning"));
        assert!(contains_ascii_ci("error", b"error"));
        assert!(!contains_ascii_ci("nothing matches", b"error"));
        assert!(!contains_ascii_ci("", b"error"));
        assert!(!contains_ascii_ci("err", b"error"));
        // Empty needle is vacuously contained
        assert!(contains_ascii_ci("anything", b""));
    }
}
