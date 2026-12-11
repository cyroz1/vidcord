//! Scoped file delivery for desktop HTML video previews.
use std::collections::{HashMap, VecDeque};
#[cfg(not(unix))]
use std::fs::File;
use std::io::{BufRead, BufReader, Read, Seek, SeekFrom, Write};
use std::net::{TcpListener, TcpStream};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Condvar, Mutex};
use std::time::{Duration, Instant};

use ring::rand::{SecureRandom, SystemRandom};
use tauri::Manager;

const MAX_PREVIEW_SOURCES: usize = 16;
/// Fixed size of the request worker pool, and the cap on requests served
/// concurrently. Connections beyond the cap are closed by the accept loop
/// instead of queueing, exactly as they were with thread-per-request.
const MAX_CONCURRENT_REQUESTS: usize = 8;

/// A registered preview file. The canonical path was scope-checked at
/// prepare time; the stored device/inode pair lets `serve()` verify that the
/// path still names the same file before opening it, so a later symlink swap
/// cannot redirect the server to an out-of-scope target.
#[derive(Clone)]
struct PreviewSource {
    path: PathBuf,
    #[cfg(unix)]
    dev: u64,
    #[cfg(unix)]
    ino: u64,
    inserted: u64,
    _temporary_directory: Option<Arc<tempfile::TempDir>>,
}

#[derive(Default)]
struct SourceTable {
    entries: HashMap<String, PreviewSource>,
    next_inserted: u64,
}

struct Server {
    port: u16,
    host: String,
    sources: Arc<Mutex<SourceTable>>,
    /// Set by the accept thread for its whole lifetime (cleared by a drop
    /// guard, so a panic clears it too). A cached server whose accept thread
    /// is gone must not keep handing out URLs for a dead port.
    alive: Arc<AtomicBool>,
}

/// On exit, wait for an interrupted remux to reap FFmpeg and remove its partial file.
pub(crate) fn shutdown_preview_sources() {
    clear_preview_sources();
    #[cfg(target_os = "macos")]
    let _remux = PREVIEW_REMUX.lock().unwrap_or_else(|e| e.into_inner());
}

impl Server {
    fn is_alive(&self) -> bool {
        self.alive.load(Ordering::Acquire)
    }
}

/// Clears the server's liveness flag when the accept thread exits or panics.
struct AcceptAliveGuard(Arc<AtomicBool>);

impl Drop for AcceptAliveGuard {
    fn drop(&mut self) {
        self.0.store(false, Ordering::Release);
    }
}

/// Owns one request-concurrency slot: dropping it (including while unwinding
/// a panic inside `serve()`) returns the slot, so a panic cannot leak one of
/// the eight slots permanently.
struct ActiveRequestGuard(Arc<AtomicUsize>);

impl Drop for ActiveRequestGuard {
    fn drop(&mut self) {
        self.0.fetch_sub(1, Ordering::AcqRel);
    }
}

/// One accepted connection waiting for a pool worker. The concurrency
/// guard travels with the job, so the slot returns when the worker
/// finishes the request, just as it did when each request owned a thread.
struct RequestJob {
    stream: TcpStream,
    guard: ActiveRequestGuard,
}

/// Hand-off between the accept thread and the fixed request pool. The
/// accept loop only queues a job after claiming one of the concurrency
/// slots, so the queue never holds more jobs than the pool size.
struct JobQueue {
    jobs: Mutex<VecDeque<RequestJob>>,
    available: Condvar,
}

impl JobQueue {
    fn push(&self, job: RequestJob) {
        self.jobs
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .push_back(job);
        self.available.notify_one();
    }

    fn pop(&self) -> RequestJob {
        let mut jobs = self.jobs.lock().unwrap_or_else(|e| e.into_inner());
        loop {
            if let Some(job) = jobs.pop_front() {
                return job;
            }
            jobs = self.available.wait(jobs).unwrap_or_else(|e| e.into_inner());
        }
    }
}

/// Serve one request and log unexpected failures. Broken pipes and resets
/// are the media player abandoning an obsolete range request while
/// scrubbing, not server errors.
fn serve_request(stream: TcpStream, host: &str, sources: &Arc<Mutex<SourceTable>>) {
    if let Err(error) = serve(stream, host, sources) {
        if matches!(
            error.kind(),
            std::io::ErrorKind::BrokenPipe
                | std::io::ErrorKind::ConnectionReset
                | std::io::ErrorKind::ConnectionAborted
        ) {
            return;
        }
        crate::log::vidcord_log(&format!("Preview server: request failed: {error}"));
    }
}

// Only a successful start is cached: a failed bind leaves the slot empty so
// the next prepare retries instead of replaying the same error forever.
static SERVER: Mutex<Option<Arc<Server>>> = Mutex::new(None);

fn current_server() -> Option<Arc<Server>> {
    SERVER
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .as_ref()
        .map(Arc::clone)
}

fn preview_server() -> Result<Arc<Server>, String> {
    let mut slot = SERVER.lock().unwrap_or_else(|e| e.into_inner());
    if let Some(server) = slot.as_ref() {
        if server.is_alive() {
            return Ok(Arc::clone(server));
        }
        // The accept thread is gone: drop the dead server and restart below
        // instead of handing out URLs for a port nothing listens on. The old
        // server's registrations die with it; its URLs were unusable anyway.
        crate::log::vidcord_log("Preview server: accept thread stopped; restarting the server");
        *slot = None;
    }
    let server = Arc::new(Server::start()?);
    *slot = Some(Arc::clone(&server));
    Ok(server)
}

/// Drop every registered preview source. Called when the webview starts a
/// fresh page load: the old page's URLs are dead, so its slots must not leak
/// for the rest of the process lifetime.
pub(crate) fn clear_preview_sources() {
    #[cfg(target_os = "macos")]
    PREVIEW_GENERATION.fetch_add(1, Ordering::AcqRel);
    if let Some(server) = current_server() {
        server
            .sources
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .entries
            .clear();
    }
}

impl Server {
    fn start() -> Result<Self, String> {
        let listener =
            TcpListener::bind((std::net::Ipv4Addr::LOCALHOST, 0)).map_err(|e| e.to_string())?;
        let port = listener.local_addr().map_err(|e| e.to_string())?.port();
        let sources: Arc<Mutex<SourceTable>> = Arc::default();
        let server = Self {
            port,
            host: format!("127.0.0.1:{port}"),
            sources,
            alive: Arc::new(AtomicBool::new(true)),
        };
        let owned_sources = Arc::clone(&server.sources);
        let host_header = server.host.clone();
        let active = Arc::new(AtomicUsize::new(0));
        let alive_guard = AcceptAliveGuard(Arc::clone(&server.alive));
        // A fixed pool serves requests instead of a thread per connection:
        // WebKitGTK opens many small range requests while scrubbing, and
        // each one used to pay a thread spawn on top of the connection.
        let job_queue = Arc::new(JobQueue {
            jobs: Mutex::new(VecDeque::new()),
            available: Condvar::new(),
        });
        let mut workers_spawned = 0usize;
        for index in 0..MAX_CONCURRENT_REQUESTS {
            let queue = Arc::clone(&job_queue);
            let sources = Arc::clone(&owned_sources);
            let host = host_header.clone();
            match std::thread::Builder::new()
                .name(format!("vidcord-preview-worker-{index}"))
                .spawn(move || loop {
                    let job = queue.pop();
                    let _request_guard = job.guard;
                    // A panicking request must not shrink the pool: catch
                    // the unwind so this worker loops back for the next
                    // job (the guard still returns its slot on drop).
                    let served = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                        serve_request(job.stream, &host, &sources);
                    }));
                    if served.is_err() {
                        crate::log::vidcord_log(
                            "Preview server: a request panicked; the worker is continuing",
                        );
                    }
                }) {
                Ok(_) => workers_spawned += 1,
                Err(error) => {
                    crate::log::vidcord_log(&format!(
                        "Preview server: could not spawn a request worker: {error}"
                    ));
                }
            }
        }
        if workers_spawned == 0 {
            server.alive.store(false, Ordering::Release);
            return Err("The preview server could not start any request workers".to_string());
        }
        std::thread::Builder::new()
            .name("vidcord-preview-server".to_string())
            .spawn(move || {
                // Dropping this guard on exit or panic marks the server dead
                // so `preview_server()` restarts it instead of reusing it.
                let _alive_guard = alive_guard;
                let mut consecutive_accept_errors: u32 = 0;
                for incoming in listener.incoming() {
                    let stream = match incoming {
                        Ok(stream) => {
                            consecutive_accept_errors = 0;
                            stream
                        }
                        Err(error) => {
                            consecutive_accept_errors = consecutive_accept_errors.saturating_add(1);
                            // A persistent accept error (for example EMFILE)
                            // must not spin at full speed flooding the log:
                            // back off exponentially up to a second, and only
                            // log the first failure and every doubling.
                            if consecutive_accept_errors == 1
                                || consecutive_accept_errors.is_power_of_two()
                            {
                                crate::log::vidcord_log(&format!(
                                    "Preview server: accept failed: {error}"
                                ));
                            }
                            let shift = (consecutive_accept_errors - 1).min(5);
                            std::thread::sleep(Duration::from_millis((50u64 << shift).min(1000)));
                            continue;
                        }
                    };
                    if active.fetch_add(1, Ordering::AcqRel) >= MAX_CONCURRENT_REQUESTS {
                        active.fetch_sub(1, Ordering::AcqRel);
                        continue;
                    }
                    // The guard returns the slot when the pool worker
                    // that picks this job up drops it, including when
                    // `serve()` panics inside the worker.
                    let request_guard = ActiveRequestGuard(Arc::clone(&active));
                    job_queue.push(RequestJob {
                        stream,
                        guard: request_guard,
                    });
                }
            })
            .map_err(|e| {
                server.alive.store(false, Ordering::Release);
                e.to_string()
            })?;
        Ok(server)
    }

    fn insert(
        &self,
        path: PathBuf,
        temporary_directory: Option<tempfile::TempDir>,
    ) -> Result<String, String> {
        // Store the canonical path so serve-time validation (dev/ino on
        // Unix, canonical comparison elsewhere) checks the same resolved
        // form the scope check saw.
        let path = std::fs::canonicalize(&path).map_err(|e| e.to_string())?;
        #[cfg(unix)]
        let metadata = std::fs::metadata(&path).map_err(|e| e.to_string())?;
        #[cfg(unix)]
        let (dev, ino) = {
            use std::os::unix::fs::MetadataExt;
            (metadata.dev(), metadata.ino())
        };
        let mut random = [0u8; 32];
        SystemRandom::new()
            .fill(&mut random)
            .map_err(|_| "Could not create a private preview URL".to_string())?;
        let token: String = random.iter().map(|b| format!("{b:02x}")).collect();
        let mut sources = self.sources.lock().unwrap_or_else(|e| e.into_inner());
        // At capacity, evict the oldest registration instead of failing:
        // a slot leaked by a reload or a missed release must not break every
        // later preview for the life of the process.
        if sources.entries.len() >= MAX_PREVIEW_SOURCES {
            if let Some(oldest) = sources
                .entries
                .iter()
                .min_by_key(|(_, source)| source.inserted)
                .map(|(key, _)| key.clone())
            {
                sources.entries.remove(&oldest);
            }
        }
        let inserted = sources.next_inserted;
        sources.next_inserted += 1;
        sources.entries.insert(
            format!("/{token}"),
            PreviewSource {
                path,
                #[cfg(unix)]
                dev,
                #[cfg(unix)]
                ino,
                inserted,
                _temporary_directory: temporary_directory.map(Arc::new),
            },
        );
        Ok(format!("http://127.0.0.1:{}/{token}", self.port))
    }

    fn remove(&self, token_path: &str) {
        self.sources
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .entries
            .remove(token_path);
    }
}

#[cfg(target_os = "macos")]
static PREVIEW_GENERATION: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);

#[cfg(target_os = "macos")]
static PREVIEW_REMUX: Mutex<()> = Mutex::new(());

#[cfg(target_os = "macos")]
fn prepare_matroska_preview(
    path: &std::path::Path,
    codec: &str,
    generation: u64,
) -> Result<String, String> {
    use std::os::unix::fs::PermissionsExt;
    use std::process::{Command, Stdio};

    // Limit disk and process use when the user rapidly changes files.
    let _remux = PREVIEW_REMUX.lock().unwrap_or_else(|e| e.into_inner());
    let is_current = || PREVIEW_GENERATION.load(Ordering::Acquire) == generation;
    if !is_current() {
        return Err("Preview preparation was superseded".into());
    }

    let directory = tempfile::Builder::new()
        .prefix("vidcord-preview-")
        .permissions(std::fs::Permissions::from_mode(0o700))
        .tempdir()
        .map_err(|e| e.to_string())?;
    let output = directory.path().join("preview.mp4");
    let deadline = Instant::now() + Duration::from_secs(120);
    for audio_codec in ["copy", "aac"] {
        if !is_current() || Instant::now() >= deadline {
            return Err("Preview preparation was cancelled or timed out".into());
        }
        let mut command = Command::new("ffmpeg");
        crate::ffmpeg::configure_ffmpeg_command(&mut command);
        command
            .args(["-nostdin", "-v", "error", "-y", "-f", "matroska", "-i"])
            .arg(path)
            .args([
                "-map",
                "0:V:0",
                "-map",
                "0:a?",
                "-c:v",
                "copy",
                "-c:a",
                audio_codec,
            ]);
        if codec == "hevc" {
            command.args(["-tag:v", "hvc1"]);
        }
        let mut child = command
            .arg(&output)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .map_err(|e| e.to_string())?;
        loop {
            match child.try_wait() {
                Ok(Some(status)) if status.success() && is_current() => {
                    let server = preview_server()?;
                    let url = server.insert(output, Some(directory))?;
                    if !is_current() {
                        release_preview_source(url);
                        return Err("Preview preparation was superseded".into());
                    }
                    return Ok(url);
                }
                // Retry with AAC when an audio stream prevents MP4 muxing.
                Ok(Some(_)) => break,
                Ok(None) if is_current() && Instant::now() < deadline => {
                    std::thread::sleep(Duration::from_millis(50));
                }
                result => {
                    let _ = child.kill();
                    let _ = child.wait();
                    return Err(result.err().map_or_else(
                        || "Preview preparation was cancelled or timed out".into(),
                        |error| error.to_string(),
                    ));
                }
            }
        }
    }
    Err("Could not prepare an MP4 preview".into())
}

#[tauri::command]
pub async fn prepare_preview_source(
    app: tauri::AppHandle,
    path: String,
    codec: Option<String>,
) -> Result<Option<String>, String> {
    #[cfg(target_os = "macos")]
    let generation = PREVIEW_GENERATION.fetch_add(1, Ordering::AcqRel) + 1;
    let remux_codec = codec.filter(|codec| {
        cfg!(target_os = "macos")
            && matches!(codec.as_str(), "hevc" | "h264")
            && std::path::Path::new(&path)
                .extension()
                .and_then(|extension| extension.to_str())
                .is_some_and(|extension| extension.eq_ignore_ascii_case("mkv"))
    });
    if !cfg!(target_os = "linux") && remux_codec.is_none() {
        return Ok(None);
    }
    tauri::async_runtime::spawn_blocking(move || {
        let path = std::fs::canonicalize(path).map_err(|e| e.to_string())?;
        if !path.is_file() || !app.asset_protocol_scope().is_allowed(&path) {
            return Err("The preview file is outside the allowed asset scope".into());
        }
        #[cfg(target_os = "macos")]
        if let Some(codec) = remux_codec {
            return match prepare_matroska_preview(&path, &codec, generation) {
                Ok(url) => Ok(Some(url)),
                Err(error) => {
                    crate::log::vidcord_log(&format!(
                        "Could not prepare Matroska preview: {error}"
                    ));
                    Ok(None)
                }
            };
        }
        preview_server()?.insert(path, None).map(Some)
    })
    .await
    .map_err(|e| e.to_string())?
}

#[tauri::command]
pub fn release_preview_source(url: String) {
    if let Some(server) = current_server() {
        if let Some(token) = url.strip_prefix(&format!("http://127.0.0.1:{}/", server.port)) {
            server.remove(&format!("/{token}"));
        }
    }
}

fn byte_range(header: &str, length: u64) -> Option<(u64, u64)> {
    let (start, end) = header.strip_prefix("bytes=")?.split_once('-')?;
    if length == 0 || end.contains(',') {
        return None;
    }
    if start.is_empty() {
        let count = end.parse::<u64>().ok()?.min(length);
        return (count > 0).then_some((length - count, length - 1));
    }
    let start = start.parse::<u64>().ok()?;
    let end = if end.is_empty() {
        length - 1
    } else {
        end.parse::<u64>().ok()?.min(length - 1)
    };
    (start < length && start <= end).then_some((start, end))
}

/// Open a prepared source for serving. O_NONBLOCK matters here: opening
/// a FIFO blocks until a writer appears, so a path swapped for a FIFO
/// after preparation would pin a request slot indefinitely before the
/// identity check in `serve` can run. The flag has no effect on regular
/// files once opened.
#[cfg(unix)]
fn open_preview_file(path: &std::path::Path) -> std::io::Result<std::fs::File> {
    use std::os::unix::fs::OpenOptionsExt;
    std::fs::OpenOptions::new()
        .read(true)
        .custom_flags(libc::O_NONBLOCK | libc::O_CLOEXEC)
        .open(path)
}

fn reply(stream: &mut TcpStream, status: &str) -> std::io::Result<()> {
    stream.write_all(
        format!("HTTP/1.1 {status}\r\nContent-Length: 0\r\nConnection: close\r\n\r\n").as_bytes(),
    )
}

fn serve(
    mut stream: TcpStream,
    expected_host: &str,
    sources: &Arc<Mutex<SourceTable>>,
) -> std::io::Result<()> {
    // The per-syscall timeouts alone let a slow-loris client dribble bytes
    // just under each deadline and pin a request slot indefinitely, so the
    // header phase and the whole request also have total deadlines.
    let started = Instant::now();
    let header_deadline = Duration::from_secs(10);
    stream.set_read_timeout(Some(Duration::from_secs(2)))?;
    stream.set_write_timeout(Some(Duration::from_secs(5)))?;
    let mut reader = BufReader::new((&stream).take(8193));
    let mut request = String::new();
    // The request line gets the same total-deadline treatment as the
    // header lines below; read_line alone would only see per-read timeouts.
    match header_deadline.checked_sub(started.elapsed()) {
        Some(remaining) if !remaining.is_zero() => {
            stream.set_read_timeout(Some(remaining.min(Duration::from_secs(2))))?;
        }
        _ => return Ok(()),
    }
    reader.read_line(&mut request)?;
    let mut parts = request.split_whitespace();
    let method = parts.next().unwrap_or("");
    let target = parts.next().unwrap_or("");
    let mut host = String::new();
    let mut range: Option<String> = None;
    let mut consumed = request.len();
    loop {
        match header_deadline.checked_sub(started.elapsed()) {
            Some(remaining) if !remaining.is_zero() => {
                stream.set_read_timeout(Some(remaining.min(Duration::from_secs(2))))?;
            }
            _ => return Ok(()),
        }
        let mut line = String::new();
        let count = reader.read_line(&mut line)?;
        consumed += count;
        if consumed > 8192 || count == 0 {
            return reply(&mut stream, "400 Bad Request");
        }
        if line == "\r\n" || line == "\n" {
            break;
        }
        if let Some((name, value)) = line.split_once(':') {
            if name.eq_ignore_ascii_case("host") {
                host = value.trim().to_owned();
            }
            if name.eq_ignore_ascii_case("range") {
                range = Some(value.trim().to_owned());
            }
        }
    }
    drop(reader);
    // Exact Host validation also blocks DNS rebinding. Only unguessable,
    // explicitly opened file capabilities are served; paths never come from HTTP.
    if host != expected_host {
        return reply(&mut stream, "403 Forbidden");
    }
    if method != "GET" && method != "HEAD" {
        return reply(&mut stream, "405 Method Not Allowed");
    }
    let source = sources
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .entries
        .get(target)
        .cloned();
    let Some(source) = source else {
        return reply(&mut stream, "404 Not Found");
    };
    // Re-validate the stored file at serve time, so a symlink swapped in
    // after preparation cannot redirect the request elsewhere. On Unix that
    // needs no per-request canonicalize (a full per-component path walk on
    // every range request): open the stored path first and let the fstat
    // dev/ino check on the opened handle below reject the request if the
    // path now names a different file, which any symlink swap does. Other
    // platforms keep the canonicalize comparison as the fallback.
    #[cfg(unix)]
    let Ok(mut file) = open_preview_file(&source.path) else {
        return reply(&mut stream, "404 Not Found");
    };
    #[cfg(not(unix))]
    let Some(mut file) = (|| {
        let canonical = std::fs::canonicalize(&source.path).ok()?;
        if canonical != source.path {
            return None;
        }
        File::open(&canonical).ok()
    })() else {
        return reply(&mut stream, "404 Not Found");
    };
    let length = match file.metadata() {
        Ok(metadata) => {
            #[cfg(unix)]
            {
                use std::os::unix::fs::MetadataExt;
                if !metadata.is_file()
                    || metadata.dev() != source.dev
                    || metadata.ino() != source.ino
                {
                    return reply(&mut stream, "404 Not Found");
                }
            }
            metadata.len()
        }
        Err(error) => {
            crate::log::vidcord_log(&format!(
                "Preview server: could not stat a preview file: {error}"
            ));
            return reply(&mut stream, "500 Internal Server Error");
        }
    };
    let (start, end) = match &range {
        Some(header) => match byte_range(header, length) {
            Some(bounds) => bounds,
            None => {
                return stream.write_all(format!("HTTP/1.1 416 Range Not Satisfiable\r\nContent-Range: bytes */{length}\r\nContent-Length: 0\r\nConnection: close\r\n\r\n").as_bytes());
            }
        },
        None => (0, length.saturating_sub(1)),
    };
    let count = if length == 0 { 0 } else { end - start + 1 };
    let extension = source
        .path
        .extension()
        .and_then(|x| x.to_str())
        .unwrap_or("");
    let mime = if extension.eq_ignore_ascii_case("mp4") || extension.eq_ignore_ascii_case("m4v") {
        "video/mp4"
    } else if extension.eq_ignore_ascii_case("mov") {
        "video/quicktime"
    } else if extension.eq_ignore_ascii_case("webm") {
        "video/webm"
    } else if extension.eq_ignore_ascii_case("mkv") {
        "video/x-matroska"
    } else if extension.eq_ignore_ascii_case("avi") {
        "video/x-msvideo"
    } else if extension.eq_ignore_ascii_case("wmv") {
        "video/x-ms-wmv"
    } else {
        "application/octet-stream"
    };
    // The open descriptor keeps the bytes readable after URL revocation on macOS.
    drop(source);
    let status = if range.is_some() {
        "206 Partial Content"
    } else {
        "200 OK"
    };
    let mut header = format!("HTTP/1.1 {status}\r\nContent-Type: {mime}\r\nContent-Length: {count}\r\nAccept-Ranges: bytes\r\nAccess-Control-Allow-Origin: *\r\nCache-Control: no-store\r\nConnection: close\r\n");
    if range.is_some() {
        header.push_str(&format!("Content-Range: bytes {start}-{end}/{length}\r\n"));
    }
    header.push_str("\r\n");
    stream.write_all(header.as_bytes())?;
    if method == "GET" && count > 0 {
        file.seek(SeekFrom::Start(start))?;
        // Chunked copy under a total transfer deadline (loopback moves a
        // full file in seconds; the cap only stops a client that reads
        // just fast enough to dodge the per-write timeout forever).
        let transfer_deadline = Duration::from_secs(120);
        let mut limited = file.take(count);
        let mut buffer = [0u8; 64 * 1024];
        loop {
            if started.elapsed() > transfer_deadline {
                return Ok(());
            }
            let read = limited.read(&mut buffer)?;
            if read == 0 {
                break;
            }
            stream.write_all(&buffer[..read])?;
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn request_guard_returns_the_slot_on_drop() {
        let active = Arc::new(AtomicUsize::new(0));
        active.fetch_add(1, Ordering::AcqRel);
        let guard = ActiveRequestGuard(Arc::clone(&active));
        assert_eq!(active.load(Ordering::Acquire), 1);
        drop(guard);
        assert_eq!(active.load(Ordering::Acquire), 0);
    }

    #[test]
    fn server_liveness_follows_the_accept_guard() {
        let server = Server::start().unwrap();
        assert!(server.is_alive());
        // Simulate the accept thread dying: clearing the flag (which its
        // drop guard does) makes the cached server ineligible for reuse.
        server.alive.store(false, Ordering::Release);
        assert!(!server.is_alive());
    }

    #[test]
    fn ranges_cover_seeking_suffixes_and_invalid_requests() {
        assert_eq!(byte_range("bytes=2-5", 10), Some((2, 5)));
        assert_eq!(byte_range("bytes=7-", 10), Some((7, 9)));
        assert_eq!(byte_range("bytes=-4", 10), Some((6, 9)));
        assert_eq!(byte_range("bytes=0-100", 10), Some((0, 9)));
        for value in [
            "bytes=10-",
            "bytes=5-2",
            "bytes=-0",
            "bytes=0-1,4-5",
            "garbage",
        ] {
            assert_eq!(byte_range(value, 10), None);
        }
        assert_eq!(byte_range("bytes=0-", 0), None);
    }

    fn request(port: u16, host: &str, target: &str, extra: &str) -> String {
        let mut stream = TcpStream::connect((std::net::Ipv4Addr::LOCALHOST, port)).unwrap();
        stream
            .set_read_timeout(Some(Duration::from_secs(3)))
            .unwrap();
        write!(
            stream,
            "GET {target} HTTP/1.1\r\nHost: {host}\r\n{extra}\r\n"
        )
        .unwrap();
        let mut response = String::new();
        stream.read_to_string(&mut response).unwrap();
        response
    }

    #[test]
    fn releasing_a_temporary_source_removes_its_preview_file() {
        let server = Server::start().unwrap();
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("preview.mp4");
        std::fs::write(&path, b"preview").unwrap();
        let url = server.insert(path.clone(), Some(directory)).unwrap();
        let target = url::Url::parse(&url).unwrap().path().to_string();
        assert!(path.is_file());
        server.remove(&target);
        assert!(!path.exists());
    }

    #[test]
    fn server_streams_only_authorized_files_and_honors_revocation() {
        let server = Server::start().unwrap();
        let path =
            std::env::temp_dir().join(format!("vidcord-preview-test-{}.mp4", std::process::id()));
        std::fs::write(&path, b"0123456789").unwrap();
        let url = server.insert(path.clone(), None).unwrap();
        let target = url::Url::parse(&url).unwrap().path().to_string();
        let host = format!("127.0.0.1:{}", server.port);
        let response = request(server.port, &host, &target, "Range: bytes=2-5\r\n");
        assert!(response.starts_with("HTTP/1.1 206"));
        assert!(response.contains("Content-Range: bytes 2-5/10"));
        assert!(response.ends_with("\r\n\r\n2345"));
        let complete = request(server.port, &host, &target, "");
        assert!(complete.starts_with("HTTP/1.1 200"));
        assert!(complete.contains("Content-Type: video/mp4"));
        assert!(complete.ends_with("\r\n\r\n0123456789"));
        assert!(request(server.port, &host, &target, "Range: bytes=10-\r\n")
            .starts_with("HTTP/1.1 416"));
        assert!(request(server.port, "attacker.example", &target, "").starts_with("HTTP/1.1 403"));
        assert!(request(server.port, &host, "/../../etc/passwd", "").starts_with("HTTP/1.1 404"));
        // LF-only header termination is accepted.
        let mut stream = TcpStream::connect((std::net::Ipv4Addr::LOCALHOST, server.port)).unwrap();
        stream
            .set_read_timeout(Some(Duration::from_secs(3)))
            .unwrap();
        write!(stream, "GET {target} HTTP/1.1\nHost: {host}\n\n").unwrap();
        let mut response = String::new();
        stream.read_to_string(&mut response).unwrap();
        assert!(response.starts_with("HTTP/1.1 200"));
        server.remove(&target);
        assert!(request(server.port, &host, &target, "").starts_with("HTTP/1.1 404"));
        std::fs::remove_file(path).unwrap();
    }

    #[test]
    fn insert_evicts_the_oldest_source_at_capacity() {
        let server = Server::start().unwrap();
        let dir =
            std::env::temp_dir().join(format!("vidcord-preview-evict-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let mut urls = Vec::new();
        for index in 0..=MAX_PREVIEW_SOURCES {
            let path = dir.join(format!("clip-{index}.mp4"));
            std::fs::write(&path, b"0123456789").unwrap();
            urls.push(server.insert(path, None).unwrap());
        }
        let host = format!("127.0.0.1:{}", server.port);
        let first_target = url::Url::parse(&urls[0]).unwrap().path().to_string();
        let last_target = url::Url::parse(urls.last().unwrap())
            .unwrap()
            .path()
            .to_string();
        assert_eq!(
            server.sources.lock().unwrap().entries.len(),
            MAX_PREVIEW_SOURCES
        );
        assert!(request(server.port, &host, &first_target, "").starts_with("HTTP/1.1 404"));
        assert!(request(server.port, &host, &last_target, "").starts_with("HTTP/1.1 200"));
        std::fs::remove_dir_all(&dir).ok();
    }

    #[cfg(unix)]
    #[test]
    fn serve_refuses_a_symlink_swapped_after_prepare() {
        let server = Server::start().unwrap();
        let dir = std::env::temp_dir().join(format!("vidcord-preview-swap-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let allowed = dir.join("allowed.mp4");
        let outside = dir.join("outside.mp4");
        std::fs::write(&allowed, b"allowed-data").unwrap();
        std::fs::write(&outside, b"outside-data").unwrap();
        let url = server.insert(allowed.clone(), None).unwrap();
        let target = url::Url::parse(&url).unwrap().path().to_string();
        // Swap the prepared path for a symlink to a different file.
        std::fs::remove_file(&allowed).unwrap();
        std::os::unix::fs::symlink(&outside, &allowed).unwrap();
        let host = format!("127.0.0.1:{}", server.port);
        let response = request(server.port, &host, &target, "");
        assert!(response.starts_with("HTTP/1.1 404"));
        assert!(!response.contains("outside-data"));
        std::fs::remove_dir_all(&dir).ok();
    }

    #[cfg(unix)]
    #[test]
    fn serve_refuses_a_fifo_swapped_after_prepare_without_blocking() {
        let server = Server::start().unwrap();
        let dir = std::env::temp_dir().join(format!("vidcord-preview-fifo-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let allowed = dir.join("allowed.mp4");
        std::fs::write(&allowed, b"allowed-data").unwrap();
        let url = server.insert(allowed.clone(), None).unwrap();
        let target = url::Url::parse(&url).unwrap().path().to_string();
        // Swap the prepared file for a writer-less FIFO: a blocking open
        // would pin the request slot forever (the read timeout in the
        // request helper turns that regression into a failure here).
        std::fs::remove_file(&allowed).unwrap();
        let fifo_path = std::ffi::CString::new(allowed.to_string_lossy().into_owned()).unwrap();
        let created = unsafe { libc::mkfifo(fifo_path.as_ptr(), 0o644) };
        assert_eq!(created, 0);
        let host = format!("127.0.0.1:{}", server.port);
        let started = Instant::now();
        let response = request(server.port, &host, &target, "");
        assert!(response.starts_with("HTTP/1.1 404"));
        assert!(started.elapsed() < Duration::from_secs(3));
        std::fs::remove_dir_all(&dir).ok();
    }
}
