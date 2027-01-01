//! One persistent reader per clip. Each request owns its frame receiver.
mod audio;
#[cfg(windows)]
mod exact;
#[cfg(windows)]
mod mf;
mod proxy;
mod standby;
mod steps;
use crate::{ffmpeg, media::Clip};
use egui::{ColorImage, Context, TextureHandle, TextureOptions};
use std::{
    collections::VecDeque,
    io::Read,
    process::{Child, Command, Stdio},
    sync::{
        mpsc::{self, Receiver},
        Arc,
    },
    time::{Duration, Instant},
};

// Select the first sample in each 60 Hz interval relative to the first
// source PTS. Allow for millisecond rounding without accumulating drift.
fn playback_filter(filter: String, fps: f64) -> String {
    if fps > 60. {
        format!("settb=AVTB,select='isnan(prev_pts)+gt(floor((pts-start_pts+500)*60/1000000),floor((prev_pts-start_pts+500)*60/1000000))',{filter},showinfo=checksum=0")
    } else {
        format!("{filter},settb=AVTB,showinfo=checksum=0")
    }
}

// FFmpeg and the MF reader both return the first frame at or after
// the target. Rounding down would serve the previous image near boundaries.
fn frame_key(time: f64, fps: f64) -> i64 {
    ((time - 0.00001) * fps).ceil() as i64
}
// Each delivered frame needs one paint. A zero delay in egui schedules
// a second settling paint as well. A positive sub-frame delay wakes the
// event loop immediately after egui subtracts its predicted frame time.
fn frame_ready(ctx: &Context) {
    ctx.request_repaint_after(Duration::from_nanos(1));
}

fn command(tool: &str) -> Command {
    let mut cmd = raw_command(tool);
    ffmpeg::configure_ffmpeg_command(&mut cmd);
    cmd
}
fn raw_command(tool: &str) -> Command {
    let mut cmd = Command::new(tool);
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(0x08000000);
    }
    cmd.args(["-v", "error"])
        .stdin(Stdio::null())
        .stderr(Stdio::null())
        .stdout(Stdio::null());
    cmd
}
const RAW_OUTPUT: [&str; 7] = [
    "-threads", "1", "-pix_fmt", "rgba", "-f", "rawvideo", "pipe:1",
];

fn seek_threads(c: &Clip) -> &'static str {
    if matches!(c.data["codec"].as_str(), Some("h264" | "hevc")) && c.dimensions().0 >= 1920. {
        "0"
    } else {
        "6"
    }
}

fn video_input(cmd: &mut Command, path: &std::path::Path, filter: &str) {
    cmd.arg("-i").arg(path).args([
        "-map",
        "0:V:0",
        "-an",
        "-sn",
        "-filter_threads",
        "1",
        "-vf",
        filter,
    ]);
}

struct Process(Option<Child>);
impl Drop for Process {
    fn drop(&mut self) {
        let Some(mut child) = self.0.take() else {
            return;
        };
        let _ = child.kill();
        // Don't stall the UI during decoder teardown on rapid seeks.
        static REAPER: std::sync::OnceLock<mpsc::Sender<Child>> = std::sync::OnceLock::new();
        let tx = REAPER.get_or_init(|| {
            let (tx, rx) = mpsc::channel::<Child>();
            std::thread::spawn(move || {
                for mut child in rx {
                    let _ = child.wait();
                }
            });
            tx
        });
        if let Err(mut err) = tx.send(child) {
            let _ = err.0.wait();
        }
    }
}
// Only the session and reusable forward pipe keep the child alive. A seek
// can retire either one while the OS is still starting FFmpeg.
type Decoder = Arc<std::sync::OnceLock<Process>>;
fn launch(
    ctx: &Context,
    mut cmd: Command,
    read: impl FnOnce(std::process::ChildStdout, Option<std::process::ChildStderr>, &Context)
        + Send
        + 'static,
) -> Decoder {
    let decoder = Decoder::default();
    let owner = Arc::downgrade(&decoder);
    let ctx = ctx.clone();
    std::thread::spawn(move || {
        if owner.strong_count() == 0 {
            return;
        }
        ffmpeg::configure_ffmpeg_command(&mut cmd);
        let Ok(mut child) = cmd.stdout(Stdio::piped()).spawn() else {
            // Disconnect the frame channel before waking poll to report failure.
            drop(read);
            ctx.request_repaint();
            return;
        };
        let pipe = child.stdout.take().unwrap();
        let stderr = child.stderr.take();
        let process = Process(Some(child));
        let Some(slot) = owner.upgrade() else { return };
        let _ = slot.set(process);
        drop(slot);
        read(pipe, stderr, &ctx);
        ctx.request_repaint();
    });
    decoder
}
// These times are cost hints only. They never determine the displayed frame.
// Limit packet scanning even when the requested trim is shorter than the file.
fn keyframes(path: &std::path::Path, interval: &str) -> Option<Vec<f64>> {
    let mut cmd = command("ffprobe");
    cmd.args([
        "-select_streams",
        "V:0",
        "-show_entries",
        "packet=pts_time,flags",
        "-read_intervals",
        interval,
        "-of",
        "csv=p=0",
    ])
    .arg(path);
    let out = crate::gpu::spawn_captured_command(&mut cmd)
        .ok()?
        .wait_for_output_with_limit(Duration::from_secs(2), 524288)
        .ok()??;
    if !out.status.success() {
        return None;
    }
    let mut keys: Vec<f64> = String::from_utf8_lossy(&out.stdout)
        .lines()
        .filter_map(|l| {
            let (time, flags) = l.split_once(',')?;
            if !flags.starts_with('K') {
                return None;
            }
            time.parse::<f64>().ok().filter(|t| t.is_finite())
        })
        .collect();
    keys.sort_unstable_by(f64::total_cmp);
    Some(keys)
}

fn presentation_times(stderr: std::process::ChildStderr) -> Receiver<i64> {
    use std::io::{BufRead, BufReader};
    let (tx, rx) = mpsc::sync_channel(64);
    std::thread::spawn(move || {
        let mut reader = BufReader::new(stderr);
        let mut line = String::new();
        loop {
            line.clear();
            if !matches!(reader.read_line(&mut line), Ok(1..)) {
                break;
            }
            if line.contains("showinfo") {
                if let Some(pts) = line
                    .split_once(" pts:")
                    .and_then(|(_, rest)| rest.split_whitespace().next()?.parse::<i64>().ok())
                {
                    if tx.send(pts).is_err() {
                        break;
                    }
                }
            }
        }
    });
    rx
}
struct Session {
    _decoder: Option<Decoder>,
    audible: bool,
    _audio: Option<Arc<audio::Clock>>,
    frames: Receiver<(f64, ColorImage)>,
    received: bool,
}
impl Drop for Session {
    fn drop(&mut self) {
        if let Some(clock) = self._audio.take() {
            clock.cancel();
        }
    }
}
// This is owned first by the import worker, then by the matching Imported
// event. Dropping a stale result closes the pipe and retires its decoder.
pub struct OpeningFrame {
    session: Session,
}

fn preview_size(c: &Clip) -> [usize; 2] {
    let (w, h) = c.dimensions();
    let scale = (540. / w).min(304. / h).min(1.);
    [
        (w * scale).round().max(1.) as usize,
        (h * scale).round().max(1.) as usize,
    ]
}

fn read_opening_frame(pipe: impl Read) -> Option<ColorImage> {
    use std::io::{BufRead, BufReader};
    // PAM carries the actual dimensions. Bound both header and payload before
    // allocation, then verify the result against FFprobe before displaying it.
    let mut pipe = BufReader::new(pipe);
    let mut header = String::new();
    let mut input = pipe.by_ref().take(128);
    for _ in 0..7 {
        input.read_line(&mut header).ok()?;
    }
    let (width, height) = header
        .strip_prefix("P7\nWIDTH ")?
        .strip_suffix("\nDEPTH 4\nMAXVAL 255\nTUPLTYPE RGB_ALPHA\nENDHDR\n")?
        .split_once("\nHEIGHT ")?;
    let w = width.parse::<usize>().ok()?;
    let h = height.parse::<usize>().ok()?;
    if !(1..=540).contains(&w) || !(1..=304).contains(&h) {
        return None;
    }
    let mut pixels = vec![egui::Color32::TRANSPARENT; w * h];
    pipe.read_exact(bytemuck::cast_slice_mut(&mut pixels))
        .ok()?;
    Some(ColorImage::new([w, h], pixels))
}

impl OpeningFrame {
    pub fn start(ctx: &Context, path: &std::path::Path) -> Self {
        let mut cmd = raw_command("ffmpeg");
        // Decode in parallel with FFprobe. Use the same bounds, rounding,
        // stream selection and interpolation as the exact seek at zero.
        let scale = "min(1,min(540/iw,304/ih))";
        let filter = format!("scale='max(1,floor(iw*{scale}+0.5))':'max(1,floor(ih*{scale}+0.5))':flags=fast_bilinear");
        cmd.args(["-nostdin", "-threads", "3", "-ss", "0", "-i"])
            .arg(path)
            .args([
                "-map",
                "0:V:0",
                "-an",
                "-sn",
                "-filter_threads",
                "1",
                "-vf",
                &filter,
                "-frames:v",
                "1",
                "-threads",
                "1",
                "-pix_fmt",
                "rgba",
                "-c:v",
                "pam",
                "-f",
                "image2pipe",
                "pipe:1",
            ]);
        let (tx, frames) = mpsc::sync_channel(1);
        let decoder = launch(ctx, cmd, move |pipe, _, _| {
            if let Some(image) = read_opening_frame(pipe) {
                let _ = tx.send((0., image));
            }
        });
        Self {
            session: Session {
                _decoder: Some(decoder),
                _audio: None,
                audible: false,
                frames,
                received: false,
            },
        }
    }
}
type FrameSender = mpsc::SyncSender<(f64, ColorImage)>;
struct Advance {
    skip: usize,
    time: f64,
    send: FrameSender,
}
struct Forward {
    decoder: Decoder,
    requests: mpsc::SyncSender<Advance>,
    frame: i64,
    expires: Instant,
}
// Reuse the tail of the GOP that FFmpeg otherwise discards during a seek.
const BACK_FRAMES: usize = 20;
type BackFrames = Vec<(i64, Arc<ColorImage>)>;

// Keep cache keys stable when switching between MF and FFmpeg.
fn needs_timestamp_key(c: &Clip) -> bool {
    c.data["variable_rate"] == true
        || c.data["time_base"].as_f64().is_some_and(|tick| {
            let ticks = 1. / c.fps() / tick;
            tick > 0.00001 && (ticks - ticks.round()).abs() > 1e-6
        })
}

fn backward_window(c: &Clip, t: f64) -> bool {
    let fps = c.fps();
    let tick = c.data["time_base"].as_f64().unwrap_or_default();

    (1.0..=60.0).contains(&fps)
        && t > 0.
        && c.data["variable_rate"] == false
        && c.data["start_time"] == 0.
        && c.data["tone_map_preview"] != true
        && matches!(
            c.data["codec"].as_str(),
            Some("h264" | "hevc" | "vp9" | "av1")
        )
        && tick > 0.
        && !needs_timestamp_key(c)
}

const KEEP_ALIVE: Duration = Duration::from_millis(750);
#[derive(PartialEq)]
enum Seek {
    Exact,
    Drag,
    Release,
}
// Prebuffer PCM without starting its playback clock. Release the device
// even when a seek, pause or clip change discards the pending loop.
struct LoopAudio {
    end: f64,
    track: usize,
    clock: Option<Arc<audio::Clock>>,
}
impl Drop for LoopAudio {
    fn drop(&mut self) {
        if let Some(c) = self.clock.take() {
            c.cancel()
        }
    }
}
#[derive(Default)]
pub struct Preview {
    proxy: Option<proxy::Proxy>,
    opening: bool,
    paused: Option<(Instant, f64)>,
    session: Option<Session>,
    // The cadence integration test needs a deterministic consumer even
    // when the CI scheduler suspends the UI thread between paints.
    #[cfg(test)]
    pub frame_ack: Option<Receiver<()>>,
    retarget: Option<f64>,
    queued_drag: Option<f64>,
    steps: steps::Steps,
    exact: bool,
    hint: Option<Receiver<(f64, ColorImage)>>,
    pub hint_time: Option<f64>,
    thumbnails: VecDeque<(f64, Arc<ColorImage>)>,
    settle: Option<Instant>,
    forward: Option<Forward>,
    backward: Option<Receiver<BackFrames>>,
    idle_seek: Option<standby::Standby>,
    active_seek: Option<standby::Standby>,
    vp9: standby::Pool,
    using_idle_seek: bool,
    disable_idle_seek: bool,
    #[cfg(windows)]
    standby: Option<mf::Standby>,
    #[cfg(windows)]
    worker: Option<mf::Worker>,
    #[cfg(windows)]
    warm: Option<(std::path::PathBuf, mf::Worker, Option<mf::Poster>)>,
    #[cfg(windows)]
    poster: Option<Decoder>,
    pub hardware: bool,
    #[cfg(windows)]
    fallback: bool,
    cache: VecDeque<(i64, Arc<ColorImage>)>,
    displayed: std::sync::Weak<ColorImage>,
    pub texture: Option<TextureHandle>,
    pub at: f64,
    pub playing: bool,
    pub error: bool,
    pub rendered: usize,
    pub last_frame: Option<f64>,
    pub sound: bool,
    pub track: Option<usize>,
    loop_audio: Option<LoopAudio>,
    loop_frame: Option<(f64, Arc<ColorImage>)>,
}
impl Preview {
    pub fn backend_label(&self) -> &'static str {
        // Both the portable frame cache and Media Foundation deliver frames
        // without a per-request FFmpeg decoder.
        if self.hardware && self.proxy.is_some() {
            "Preview · Cached frames"
        } else if cfg!(windows) && self.hardware {
            "Preview · Direct3D 11"
        } else {
            "Preview · Automatic"
        }
    }

    fn use_media_foundation(&self, clip: &Clip) -> bool {
        #[cfg(windows)]
        {
            !self.fallback
                && std::env::var_os("VIDCORD_SOFTWARE_PREVIEW").is_none()
                && clip.data["tone_map_preview"] != true
                && clip.data["pix_fmt"].as_str() == Some("yuv420p")
        }
        #[cfg(not(windows))]
        {
            let _ = clip;
            false
        }
    }

    fn prepare_seek(&mut self, ctx: &Context, c: &Clip) {
        if self.idle_seek.is_none()
            && !self.disable_idle_seek
            && !self.use_media_foundation(c)
            && c.data["tone_map_preview"] != true
            && matches!(
                c.data["codec"].as_str(),
                Some("h264" | "hevc" | "vp9" | "av1")
            )
        {
            self.idle_seek = Some(standby::Standby::start(ctx, c));
        }
    }
    pub fn open(&mut self, ctx: &Context, clip: &Clip, frame: Option<OpeningFrame>) {
        self.proxy = if self.use_media_foundation(clip) {
            None
        } else {
            proxy::Proxy::start(ctx, clip)
        };
        if let Some(frame) =
            frame.filter(|_| clip.start == 0. && clip.data["tone_map_preview"] != true)
        {
            self.opening = true;
            self.session = Some(frame.session);
            self.prepare_seek(ctx, clip);
            return;
        }
        self.request(ctx, clip, clip.start, false, self.track.is_some());
    }
    pub fn capture_time(&self, c: &Clip) -> f64 {
        if self.at >= c.end {
            self.last_frame
                .filter(|&t| t >= c.start && t < c.end)
                .unwrap_or(self.at)
        } else {
            self.at
        }
    }
    #[cfg(windows)]
    pub fn standby(&mut self, ctx: &Context) {
        if self.worker.is_none()
            && self.warm.is_none()
            && self.standby.is_none()
            && crate::gpu::decode_headroom()
            && std::env::var_os("VIDCORD_SOFTWARE_PREVIEW").is_none()
        {
            self.standby = Some(mf::Standby::new(ctx.clone()));
        }
    }
    // Overlap creating the D3D device and opening a single local clip with
    // FFprobe. The worker cannot publish frames until the import is accepted.
    #[cfg(windows)]
    pub fn prepare(&mut self, ctx: &Context, paths: &[std::path::PathBuf], startup: bool) {
        let standby = self.standby.take();
        self.warm = None;
        if let [path] = paths {
            if self.worker.is_none()
                && std::env::var_os("VIDCORD_SOFTWARE_PREVIEW").is_none()
                && path.extension().is_some_and(|e| {
                    ["mp4", "mov", "m4v"]
                        .iter()
                        .any(|ext| e.eq_ignore_ascii_case(ext))
                })
                && path.is_absolute()
                && path.symlink_metadata().is_ok_and(|m| m.is_file())
            {
                let (worker, poster) = if startup && crate::gpu::decode_headroom() {
                    let (worker, poster) = mf::Worker::cold(ctx, path);
                    (worker, Some(poster))
                } else {
                    (
                        standby
                            .and_then(|s| s.take(path))
                            .unwrap_or_else(|| mf::Worker::new(ctx.clone(), path.clone())),
                        None,
                    )
                };
                self.warm = Some((path.clone(), worker, poster));
            }
        }
    }
    pub fn pending(&self) -> bool {
        self.steps.loading() || self.session.is_some() && !self.playing && self.paused.is_none()
    }
    pub fn step(&mut self, ctx: &Context, c: &Clip, delta: i32) {
        if !self.steps.loading() {
            self.stop();
        }
        if !self.exact {
            self.cache.clear();
            self.exact = true;
        }
        if let Some(t) = self.steps.add(ctx, c, self.at, delta) {
            self.request(ctx, c, t, false, false);
        }
    }
    fn key(&self, c: &Clip, t: f64) -> i64 {
        if self.exact || needs_timestamp_key(c) {
            (t * 1e6).round() as i64
        } else {
            frame_key(t, c.fps())
        }
    }
    pub fn prepare_loop(&mut self, c: &Clip, enabled: bool) {
        if !enabled || !self.playing || c.end - self.at > 0.35 || !self.sound {
            self.loop_audio = None;
            return;
        }
        if let Some(track) = self.track {
            if self.loop_audio.is_none() {
                self.loop_audio = Some(LoopAudio {
                    end: c.end,
                    track,
                    clock: Some(audio::Clock::new(c, c.start, Some(track))),
                });
            }
        }
    }
    const PAUSE_LIMIT: Duration = Duration::from_secs(30);

    pub fn pause(&mut self, ctx: &Context, end: f64) {
        let Some(clock) = self.session.as_ref().and_then(|s| s._audio.as_ref()) else {
            self.stop();
            return;
        };
        clock.pause();
        self.paused = Some((Instant::now(), end));
        self.playing = false;
        self.loop_audio = None;
        ctx.request_repaint_after(Self::PAUSE_LIMIT);
    }

    pub fn resume(&mut self, ctx: &Context, end: f64, track: Option<usize>) -> bool {
        let Some((since, old_end)) = self.paused else {
            return false;
        };
        if track != self.track || old_end != end || since.elapsed() >= Self::PAUSE_LIMIT {
            return false;
        }
        let Some(clock) = self.session.as_ref().and_then(|s| s._audio.as_ref()) else {
            return false;
        };
        self.paused = None;
        self.playing = true;
        clock.resume(since);
        ctx.request_repaint();
        true
    }

    pub fn stop(&mut self) {
        self.paused = None;
        self.opening = false;
        #[cfg(windows)]
        {
            self.poster = None;
        }
        self.loop_audio = None;
        self.settle = None;
        self.steps.cancel();
        self.hint = None;
        self.hint_time = None;
        self.session = None;
        self.retarget = None;
        self.backward = None;
        self.using_idle_seek = false;
        self.idle_seek = None;
        self.active_seek = None;
        self.vp9 = Default::default();
        self.queued_drag = None;
        self.forward = None;
        #[cfg(windows)]
        if let Some(w) = &self.worker {
            w.cancel()
        }
        self.playing = false
    }
    pub fn reset(&mut self) {
        *self = Self {
            #[cfg(windows)]
            warm: self.warm.take(),
            sound: self.sound,
            ..Self::default()
        }
    }
    fn show(&mut self, ctx: &Context, t: f64, image: impl Into<Arc<ColorImage>>) {
        self.hint = None;
        self.hint_time = None;
        self.at = t;
        self.rendered += 1;
        self.last_frame = Some(t);
        self.present(ctx, image);
    }
    fn present(&mut self, ctx: &Context, image: impl Into<Arc<ColorImage>>) {
        let image = image.into();
        // Repeated drag hints and cache hits can share the same pixels.
        if self.texture.is_some() && self.displayed.as_ptr() == Arc::as_ptr(&image) {
            return;
        }
        self.displayed = Arc::downgrade(&image);
        // The software renderer keys cached drawing by mesh and texture ID,
        // not by pixel contents. Replace just the video handle so the next
        // frame invalidates its mesh and egui releases the previous texture.
        self.texture = Some(ctx.load_texture("preview", image, TextureOptions::LINEAR));
    }
    fn cache_frame(&mut self, key: i64, image: Arc<ColorImage>) {
        self.cache.retain(|(k, _)| *k != key);
        self.cache.push_back((key, image));
        if self.cache.len() > 24 {
            self.cache.pop_front();
        }
    }
    // Only sample frames already decoded. At most 128 * 180 * 102 RGBA
    // pixels, independent of source resolution and clip duration.
    fn remember(&mut self, t: f64, image: &ColorImage) {
        if self
            .thumbnails
            .back()
            .is_some_and(|(prev, _)| (t - prev).abs() < 0.099)
        {
            return;
        }
        let thumb = Self::thumbnail(image);
        self.insert_thumbnail(t, thumb);
    }
    fn thumbnail(image: &ColorImage) -> ColorImage {
        let [w, h] = image.size;
        let mut pixels = Vec::with_capacity(w.div_ceil(3) * h.div_ceil(3));
        for row in image.pixels.chunks_exact(w).step_by(3) {
            pixels.extend(row.iter().step_by(3).copied());
        }
        ColorImage::new([w.div_ceil(3), h.div_ceil(3)], pixels)
    }
    fn insert_thumbnail(&mut self, t: f64, thumb: ColorImage) {
        self.thumbnails
            .retain(|(stamp, _)| (t - stamp).abs() > 0.04);
        if self.thumbnails.len() >= 128 {
            self.thumbnails.pop_front();
        }
        self.thumbnails.push_back((t, Arc::new(thumb)));
    }
    pub fn poll(&mut self, ctx: &Context, clip: &Clip) {
        self.vp9.expire(ctx);
        if let Some(proxy) = &mut self.proxy {
            proxy.reap(ctx, clip);
            if self.idle_seek.is_some() && proxy.covers(proxy::Proxy::last_target(clip)) {
                self.idle_seek = None;
                self.vp9 = Default::default();
            }
        }
        // Leave queued frames untouched. The bounded channels backpressure
        // both decoders while the paused playhead stays on the shown frame.
        if let Some((since, end)) = self.paused {
            let remaining = Self::PAUSE_LIMIT.saturating_sub(since.elapsed());
            if remaining.is_zero() || clip.end != end {
                self.stop();
            } else {
                ctx.request_repaint_after(remaining);
            }
            return;
        }
        if let Some(deadline) = self.settle {
            let remaining = deadline.saturating_duration_since(Instant::now());
            if remaining.is_zero() {
                self.request(ctx, clip, self.at, false, false);
            } else {
                ctx.request_repaint_after(remaining);
            }
        }
        if let Some(t) = self.steps.poll(clip, self.at) {
            self.request(ctx, clip, t, false, false);
        }
        if self
            .forward
            .as_ref()
            .is_some_and(|f| Instant::now() >= f.expires)
        {
            self.forward = None;
        }
        let Some(s) = &mut self.session else { return };
        // Observe disconnect before taking the final playback frame. The
        // sender stays alive for the entire lifetime of the video producer.
        let result = s.frames.try_recv();
        let result = if let Some(frame) = s._audio.as_ref().and_then(|clock| clock.take_frame()) {
            if result.is_err_and(|e| e == mpsc::TryRecvError::Disconnected) {
                frame_ready(ctx);
            }
            Ok(frame)
        } else {
            result
        };
        match result {
            Ok((t, image)) => {
                // A drag can move within the requested frame while decoding.
                // Keep the latest playhead time without changing playback PTS.
                let t = self.retarget.take().unwrap_or(t);
                if self.opening && image.size != preview_size(clip) {
                    self.request(ctx, clip, clip.start, false, self.track.is_some());
                    return;
                }
                self.opening = false;
                #[cfg(windows)]
                {
                    self.poster = None;
                }
                // Share immutable pixels across the renderer, loop restart and seek history.
                let image = Arc::new(image);
                s.received = true;
                self.hardware = s._decoder.is_none();
                if (t - clip.start).abs() < 0.5 / clip.fps() {
                    self.loop_frame = Some((clip.start, image.clone()));
                }
                // Indexed frames already have fast random access. Keep the RAM
                // history for uncovered playback and explicit user seeks.
                let indexed = self.indexed(t);
                if !indexed {
                    self.remember(t, &image);
                }
                if !self.playing || (!indexed && self.rendered.is_multiple_of(12)) {
                    let key = self.key(clip, t);
                    if let Some(Ok(frames)) = self.backward.take().map(|rx| rx.try_recv()) {
                        for (k, pixels) in frames {
                            self.cache_frame(k, pixels);
                        }
                    }
                    self.cache_frame(key, image.clone());
                }
                if !self.playing {
                    self.using_idle_seek = false;
                    if let Some(worker) = self.active_seek.take() {
                        self.vp9.park(ctx, clip, t, worker);
                    }
                    self.session = None;
                }
                if self.playing && t + 2. / clip.fps() >= clip.end {
                    ctx.request_repaint();
                }
                self.show(ctx, t, image)
            }
            Err(mpsc::TryRecvError::Disconnected) => {
                if self.opening {
                    // Unsupported PAM, different display geometry, or a failed
                    // early launch: retry once with the normal exact decoder.
                    self.request(ctx, clip, clip.start, false, self.track.is_some());
                    return;
                }
                if self.using_idle_seek {
                    // Older FFmpeg builds may reject -/ss. Retry once with
                    // ordinary -ss and disable the optimization for this clip.
                    self.disable_idle_seek = true;
                    self.vp9 = Default::default();
                    self.idle_seek = None;
                    let target = self.queued_drag.take().unwrap_or(self.at);
                    self.request(ctx, clip, target, false, false);
                    return;
                }
                if let Some(target) = self.queued_drag.take() {
                    self.session = None;
                    self.request(ctx, clip, target, false, false);
                    return;
                }
                if self.backward.is_some() {
                    // An unverified timestamp or unsupported filter must retry
                    // the normal single-frame seek. The playhead is now at t.
                    self.request(ctx, clip, self.at, false, false);
                    return;
                }
                if s._decoder.is_none() && !s.received {
                    let audible = s.audible;
                    // A failed cached JPEG must fall through to direct FFmpeg,
                    // not start a second cache for the same broken frame.
                    self.proxy = None;
                    #[cfg(windows)]
                    if self.worker.take().is_some() {
                        self.fallback = true;
                        self.proxy = proxy::Proxy::start(ctx, clip);
                    }
                    self.request(ctx, clip, self.at, self.playing, audible);
                    return;
                }
                self.error = !s.received;
                let next = self.loop_audio.take();
                self.stop();
                if !self.error {
                    self.loop_audio = next;
                }
            }
            Err(mpsc::TryRecvError::Empty) => {
                if let Some((stamp, image)) = self.hint.as_ref().and_then(|rx| rx.try_recv().ok()) {
                    let opening = self.texture.is_none() && stamp == 0. && self.at == 0.;
                    if !opening {
                        self.remember(stamp, &image);
                    }
                    // A second drag can arrive before the decoder reaches the
                    // first keyframe. Once it has made progress, a distant
                    // target need not wait for the obsolete seek to finish.
                    if let Some(target) = self
                        .queued_drag
                        .filter(|t| !opening && (t - self.at).abs() >= 0.75)
                    {
                        let shown = self.hint_time.or(self.last_frame);
                        self.decode(ctx, clip, target, false, false, Seek::Drag);
                        // Continued motion can supersede every seek. Still
                        // display progress if it improves on the current image.
                        if self.pending()
                            && self.hint_time.is_none()
                            && shown.is_none_or(|old| (target - stamp).abs() < (target - old).abs())
                        {
                            self.present(ctx, image);
                            self.hint_time = Some(stamp);
                        }
                        return;
                    }
                    let distance = (self.at - stamp).abs();
                    // Never replace a better image with a more distant keyframe.
                    if (self.texture.is_some() || opening)
                        && self
                            .hint_time
                            .or(self.last_frame)
                            .is_none_or(|shown| distance < (self.at - shown).abs())
                    {
                        self.present(ctx, image);
                        self.hint_time = Some(stamp);
                    }
                }
            }
        }
        // A completed cold seek already supplies the intermediate image.
        // Start the newest target immediately, bypassing thumbnail settling.
        if self.session.is_none() {
            if let Some(target) = self.queued_drag.take() {
                self.request(ctx, clip, target, false, false);
            }
        }
    }
    pub fn request(&mut self, ctx: &Context, c: &Clip, time: f64, play: bool, audible: bool) {
        self.decode(ctx, c, time, play, audible, Seek::Exact)
    }
    pub fn release(&mut self, ctx: &Context, c: &Clip, time: f64) {
        self.queued_drag = None;
        if self.retarget_pending(c, time) {
            return;
        }
        self.decode(ctx, c, time, false, false, Seek::Release)
    }
    fn retarget_pending(&mut self, c: &Clip, time: f64) -> bool {
        // Use the same identity as the exact frame cache. A thumbnail, a
        // pending timestamp probe or a paused stream cannot satisfy release.
        if !self.opening
            && self.session.is_some()
            && !self.playing
            && self.paused.is_none()
            && (0.0..c.duration).contains(&time)
            && self.key(c, time) == self.key(c, self.at)
        {
            self.at = time;
            self.retarget = Some(time);
            return true;
        }
        false
    }
    fn indexed(&self, t: f64) -> bool {
        if let Some(proxy) = &self.proxy {
            return proxy.covers(t);
        }
        #[cfg(windows)]
        if let Some(w) = &self.worker {
            return w.coverage.offset(t).is_some();
        }
        false
    }
    pub fn drag(&mut self, ctx: &Context, c: &Clip, time: f64) {
        self.queued_drag = None;
        if self.retarget_pending(c, time) {
            return;
        }
        // Coalesce until the decoder has advanced beyond the keyframe, but
        // never let a pending seek block a locally available drag image.
        if self.pending()
            && !self.opening
            && !self.steps.loading()
            && !self.indexed(time)
            && self
                .hint_time
                .is_none_or(|stamp| (self.at - time).abs() < 0.75 && (self.at - stamp).abs() > 0.75)
            && !self
                .thumbnails
                .iter()
                .any(|(t, _)| (t - time).abs() <= 0.14)
            && {
                let target = self.key(c, time);
                !self.cache.iter().any(|(key, _)| *key == target)
            }
        {
            self.queued_drag = Some(time);
            return;
        }
        self.decode(ctx, c, time, false, false, Seek::Drag)
    }
    fn decode(
        &mut self,
        ctx: &Context,
        c: &Clip,
        time: f64,
        play: bool,
        audible: bool,
        seek: Seek,
    ) {
        let mut prepared = self.loop_audio.take().filter(|next| {
            play && audible
                && self.sound
                && Some(next.track) == self.track
                && next.end == c.end
                && time == c.start
                && next
                    .clock
                    .as_ref()
                    .is_some_and(|clock| clock.start == c.start)
        });
        let idle_seek = self.idle_seek.take();
        let vp9 = std::mem::take(&mut self.vp9);
        let forward = self.forward.take();
        let previous = self.at;
        let shown = self.hint_time.or(self.last_frame);
        let defer = !self.hardware || self.pending() || self.settle.is_some();
        self.stop();
        self.idle_seek = idle_seek;
        if !play {
            self.vp9 = vp9;
        }
        #[cfg(windows)]
        while let Some((stamp, image)) = self
            .worker
            .as_ref()
            .and_then(|w| w.thumbnails.try_recv().ok())
        {
            self.insert_thumbnail(stamp, image);
        }
        self.error = false;
        let t = if self.exact && time < c.duration {
            time.max(0.)
        } else {
            time.clamp(0., (c.duration - 1. / c.fps()).max(0.))
        };
        self.at = t;
        if !play {
            let frame = self.key(c, t);
            if let Some(i) = self.cache.iter().position(|(key, _)| *key == frame) {
                let entry = self.cache.remove(i).unwrap();
                self.show(ctx, t, entry.1.clone());
                self.cache.push_back(entry);
                self.forward = forward;
                frame_ready(ctx);
                return;
            }
        }
        // A drag hint is never an exact cache hit. Keep the decoder idle
        // during rapid movement, and always resolve the final frame on release.
        if seek != Seek::Exact && !self.indexed(t) {
            if let Some((stamp, image)) = self
                .thumbnails
                .iter()
                .filter(|(stamp, _)| {
                    let distance = (stamp - t).abs();
                    distance <= 0.14
                        || (distance <= 0.75 && shown.is_some_and(|old| (old - t).abs() > distance))
                })
                .min_by(|a, b| (a.0 - t).abs().total_cmp(&(b.0 - t).abs()))
                .cloned()
            {
                self.present(ctx, image);
                self.hint_time = Some(stamp);
                frame_ready(ctx);
                if seek == Seek::Drag && defer && (stamp - t).abs() <= 0.14 {
                    self.settle = Some(Instant::now() + Duration::from_millis(55));
                    return;
                }
            }
        }
        let size = preview_size(c);
        let fps = c.fps().clamp(1., 60.);
        let duration = (c.end - t).max(1. / fps).min(c.duration);
        if play && time == c.start {
            if let Some((_, image)) = self
                .loop_frame
                .as_ref()
                .filter(|(stamp, _)| *stamp == c.start)
            {
                self.present(ctx, image.clone());
            }
        }
        let track = self.track.filter(|_| audible && self.sound);
        let mut audio = || {
            play.then(|| {
                prepared
                    .take()
                    .and_then(|mut next| next.clock.take())
                    .unwrap_or_else(|| audio::Clock::new(c, t, track))
            })
        };
        if let Some(session) = self
            .proxy
            .as_ref()
            .and_then(|p| p.request(ctx, c, t, play, audible, &mut audio))
        {
            self.session = Some(session);
            self.playing = play;
            return;
        }
        #[cfg(windows)]
        let warm = self.warm.take();
        #[cfg(windows)]
        if self.use_media_foundation(c) {
            if let Some((_, worker, poster)) = warm.filter(|(path, _, _)| path == &c.path) {
                self.worker = Some(worker);
                if !play && t == 0. && self.texture.is_none() {
                    if let Some((decoder, hint)) = poster.and_then(|p| p.accept(c)) {
                        self.poster = Some(decoder);
                        self.hint = Some(hint);
                    }
                }
            }
            let worker = self
                .worker
                .get_or_insert_with(|| mf::Worker::new(ctx.clone(), c.path.clone()));
            // A nearby thumbnail is already more precise than coarse preroll.
            let need_hint =
                seek != Seek::Exact && self.hint_time.is_none_or(|stamp| (stamp - t).abs() > 0.14);
            let hint = need_hint.then(|| {
                let (tx, rx) = mpsc::sync_channel(1);
                self.hint = Some(rx);
                tx
            });
            let clock = audio();
            let frames = worker.request(
                t,
                c.end,
                clock.clone(),
                size,
                hint,
                c.data["color_range"] == "pc",
            );
            self.session = Some(Session {
                _decoder: None,
                _audio: clock,
                frames,
                received: false,
                audible,
            });
            self.playing = play;
            frame_ready(ctx);
            return;
        }
        // On non-MF clips retain the rawvideo pipe during a forward drag.
        // Backpressure stops decoding between requests. A short idle timeout
        // releases FFmpeg even if the pointer never sends another event.
        let advancing = !self.exact
            && c.data["variable_rate"] != true
            && !play
            && t > previous
            && t - previous <= 0.45
            && (1.0..=60.).contains(&c.fps());
        let key = frame_key(t, fps);
        if let Some(mut f) = forward.filter(|f| {
            advancing && f.frame < key && key - f.frame <= 28 && f.expires > Instant::now()
        }) {
            let (send, frames) = mpsc::sync_channel(1);
            let step = Advance {
                skip: (key - f.frame) as usize,
                time: t,
                send,
            };
            if f.requests.try_send(step).is_ok() {
                f.frame = key;
                f.expires = Instant::now() + KEEP_ALIVE;
                self.session = Some(Session {
                    _decoder: Some(f.decoder.clone()),
                    _audio: None,
                    frames,
                    audible,
                    received: false,
                });
                self.forward = Some(f);
                return;
            }
        }
        let fine_reverse = previous > t && previous - t <= 2. / fps + 0.00001;
        let backward = !play
            && !advancing
            && !self.exact
            && (fine_reverse || (seek == Seek::Release && time == c.end && previous != t))
            && backward_window(c, t);
        if !play && !advancing && !backward && t > 0. && !self.disable_idle_seek {
            let reusable = standby::capacity(c) > 0;
            if reusable {
                self.vp9.index(c, t);
            }
            if reusable || standby::av1_threads(c).is_some() {
                self.prepare_seek(ctx, c);
            }
            let worker = self
                .vp9
                .resume(t, c.fps())
                .or_else(|| self.idle_seek.take());
            if let Some(worker) = worker {
                if let Some(session) = worker.request(c, t, audible) {
                    self.prepare_seek(ctx, c);
                    self.using_idle_seek = true;
                    if reusable {
                        self.active_seek = Some(worker);
                    }
                    self.session = Some(session);
                    return;
                }
            }
        }
        let video_start = c.video_seek(t);
        let mut decoder = raw_command("ffmpeg");
        let mut filter = if c.data["tone_map_preview"] == true {
            crate::compression::hdr_filter(Some(size), "yuv444p")
        } else {
            format!("scale={}:{}:flags=fast_bilinear", size[0], size[1])
        };
        if play {
            // Apply the display interval before scaling, HDR conversion and
            // pipe transfer. Keep source PTS for the audio clock and VFR.
            filter = playback_filter(filter, c.fps());
        } else if backward {
            // Retain negative, seek-relative PTS so only the last few preroll
            // frames are scaled. Never use the keyframe itself as the answer.
            decoder.arg("-noaccurate_seek");
            filter = format!(
                "select='gte(t,-{})',{filter},settb=AVTB,showinfo=checksum=0",
                BACK_FRAMES as f64 / fps
            );
        }
        if play || backward {
            decoder
                .args(["-v", "info", "-nostats"])
                .stderr(Stdio::piped());
        }
        #[cfg(not(windows))]
        if (play || advancing) && std::env::var_os("VIDCORD_SOFTWARE_PREVIEW").is_none() {
            decoder.args(["-hwaccel", "auto"]);
        }
        decoder.args([
            "-nostdin",
            "-threads",
            if play || t == 0. {
                "3"
            } else {
                seek_threads(c)
            },
            "-ss",
            &video_start.to_string(),
        ]);
        video_input(&mut decoder, &c.path, &filter);
        if play {
            decoder.args(["-t", &duration.to_string(), "-fps_mode", "passthrough"]);
        } else if backward {
            decoder.args([
                "-fps_mode",
                "passthrough",
                "-frames:v",
                &(BACK_FRAMES + 2).to_string(),
            ]);
        } else if advancing {
            decoder.args(["-r", &fps.to_string()]);
        } else {
            decoder.args(["-frames:v", "1"]);
        }
        decoder.args(RAW_OUTPUT);
        if advancing {
            let (requests, steps) = mpsc::sync_channel::<Advance>(1);
            let (send, frames) = mpsc::sync_channel(1);
            let _ = requests.send(Advance {
                skip: 1,
                time: t,
                send,
            });
            let decoder = launch(ctx, decoder, move |mut pipe, _, wake| {
                'next: while let Ok(step) = steps.recv_timeout(KEEP_ALIVE) {
                    let mut pixels = vec![egui::Color32::TRANSPARENT; size[0] * size[1]];
                    for _ in 0..step.skip {
                        if pipe
                            .read_exact(bytemuck::cast_slice_mut(&mut pixels))
                            .is_err()
                        {
                            break 'next;
                        }
                    }
                    let _ = step.send.send((step.time, ColorImage::new(size, pixels)));
                    frame_ready(wake);
                }
            });
            self.forward = Some(Forward {
                requests,
                frame: key,
                decoder: decoder.clone(),
                expires: Instant::now() + KEEP_ALIVE,
            });
            self.session = Some(Session {
                _decoder: Some(decoder),
                _audio: None,
                frames,
                audible,
                received: false,
            });
            return;
        }

        let (tx, rx) = mpsc::sync_channel(1);
        let clock = audio();
        let history = backward.then(|| {
            let (send, recv) = mpsc::sync_channel(1);
            self.backward = Some(recv);
            send
        });
        let timing = clock.clone();
        #[cfg(test)]
        let frame_ack = self.frame_ack.take();
        let decoder = launch(ctx, decoder, move |mut pipe, stderr, ctx| {
            // Rawvideo has no timestamps. Read the matching post-seek presentation
            // times from the filter graph instead of manufacturing a constant rate.
            let stamps = stderr.map(presentation_times);
            // FFmpeg outputs the same premultiplied RGBA layout as Color32.
            // Read into the final allocation and reuse it when skipping a frame.
            let mut pixels = vec![egui::Color32::TRANSPARENT; size[0] * size[1]];
            let mut prior = BackFrames::new();
            loop {
                pixels.resize(size[0] * size[1], egui::Color32::TRANSPARENT);
                if pipe
                    .read_exact(bytemuck::cast_slice_mut(&mut pixels))
                    .is_err()
                {
                    break;
                }
                let delta = if let Some(stamps) = &stamps {
                    let Ok(pts) = stamps.recv_timeout(Duration::from_secs(2)) else {
                        break;
                    };
                    if let Some(send) = &history {
                        // Only trust actual source PTS on the exact CFR grid.
                        // Gaps, offsets and unexpected cadence fall back to -ss.
                        let stamp = video_start + pts as f64 / 1e6;
                        let index = (stamp * fps).round() as i64;
                        if (index as f64 / fps - stamp).abs() > 0.00001
                            || prior.last().is_some_and(|(k, _)| *k + 1 != index)
                        {
                            break;
                        }
                        if pts < 0 {
                            if index < 0 || index >= key || prior.len() >= BACK_FRAMES {
                                break;
                            }
                            prior.push((
                                index,
                                Arc::new(ColorImage::new(size, std::mem::take(&mut pixels))),
                            ));
                            continue;
                        }
                        if index != key || send.send(std::mem::take(&mut prior)).is_err() {
                            break;
                        }
                    }
                    let delta = pts as f64 / 1e6 + (video_start - t);
                    if play && delta >= duration {
                        break;
                    }
                    delta
                } else {
                    0.
                };
                let image = ColorImage::new(size, std::mem::take(&mut pixels));
                if let Some(clock) = &timing {
                    if !clock.present(t + delta, image) {
                        break;
                    }
                } else {
                    let _ = tx.send((t, image));
                    frame_ready(ctx);
                    break;
                }
                frame_ready(ctx);
                #[cfg(test)]
                if let Some(ack) = &frame_ack {
                    if ack.recv_timeout(Duration::from_secs(2)).is_err() {
                        break;
                    }
                }
            }
        });
        self.session = Some(Session {
            _decoder: Some(decoder),
            audible,
            _audio: clock,
            frames: rx,
            received: false,
        });
        self.playing = play;
        if !play && !backward {
            self.prepare_seek(ctx, c);
        }
    }
}
pub fn snapshot(
    c: &Clip,
    time: f64,
    crop: Option<&str>,
    clipboard: bool,
) -> Result<Vec<u8>, String> {
    let time = if time >= c.duration {
        steps::probe(
            &c.path,
            c.duration,
            c.data["start_time"].as_f64().unwrap_or_default(),
        )
        .and_then(|times| times.into_iter().rev().find(|t| *t < c.duration))
        .unwrap_or_else(|| (c.duration - 1. / c.fps()).max(0.))
    } else {
        time
    };
    let mut cmd = command("ffmpeg");
    cmd.args(["-nostdin", "-ss", &c.video_seek(time).to_string(), "-i"])
        .arg(&c.path);
    let mut filters = Vec::new();
    if c.data["tone_map_preview"] == true {
        filters.push(crate::compression::hdr_filter(None, "yuv444p"));
    }
    filters.extend(crop.and_then(crate::compression::crop_filter_expression));
    if !filters.is_empty() {
        cmd.args(["-vf", &filters.join(",")]);
    }
    // Clipboard PNGs are immediately decoded to RGBA. Spend less time
    // compressing the pipe, but keep the normal setting for saved files
    // and very large frames that may approach the 128 MiB pipe limit.
    let (width, height) = c.dimensions();
    if clipboard && width * height <= 4096. * 2160. {
        cmd.args(["-compression_level", "1"]);
    }
    cmd.args([
        "-map",
        "0:V:0",
        "-frames:v",
        "1",
        "-c:v",
        "png",
        "-f",
        "image2pipe",
        "pipe:1",
    ])
    .stdout(Stdio::piped());
    let out = crate::gpu::spawn_captured_command(&mut cmd)
        .map_err(|e| e.to_string())?
        .wait_for_output_with_limit(Duration::from_secs(30), 128 * 1024 * 1024)
        .map_err(|e| e.to_string())?
        .ok_or("Frame capture timed out")?;
    if out.status.success() && !out.stdout.is_empty() {
        Ok(out.stdout)
    } else {
        Err("Cannot capture this frame".into())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn backward_cache_requires_unambiguous_timestamps() {
        let mut c = Clip::new(
            "unused".into(),
            serde_json::json!({
                "duration":6., "codec":"h264", "frame_rate":60., "time_base":1./15360.,
                "start_time":0., "variable_rate":false
            })
            .into(),
        );
        assert!(backward_window(&c, 2.));
        for (field, value) in [
            ("time_base", serde_json::json!(0.001)),
            ("variable_rate", true.into()),
            ("tone_map_preview", true.into()),
            ("start_time", 0.5.into()),
            ("frame_rate", 120.into()),
        ] {
            let old = std::mem::replace(&mut Arc::make_mut(&mut c.data)[field], value);
            assert!(!backward_window(&c, 2.), "{field}");
            Arc::make_mut(&mut c.data)[field] = old;
        }
    }

    #[test]
    #[ignore = "requires FFmpeg and FFprobe with libx264"]
    fn backward_trim_pixels_match_independent_accurate_seeks() {
        let _media = crate::ffmpeg::media_test_guard();
        let dir = tempfile::tempdir().unwrap();
        let ctx = Context::default();
        for (rate, size) in [("60", "1920x1080"), ("30000/1001", "640x360")] {
            let path = dir.path().join("trim.mp4");
            assert!(Command::new("ffmpeg")
                .args([
                    "-y",
                    "-v",
                    "error",
                    "-f",
                    "lavfi",
                    "-i",
                    &format!("testsrc2=size={size}:rate={rate}:duration=4"),
                    "-c:v",
                    "libx264",
                    "-g",
                    "60",
                    "-bf",
                    "3"
                ])
                .arg(&path)
                .status()
                .unwrap()
                .success());
            let data =
                ffmpeg::probe_video(path.to_str().unwrap(), ffmpeg::start_probe_generation())
                    .unwrap();
            let mut c = Clip::new(path, data);
            // Use the portable path even on Windows.
            Arc::make_mut(&mut c.data)["pix_fmt"] = "portable".into();
            for start in [93., 64.25] {
                let mut preview = Preview::default();
                for n in 0..=BACK_FRAMES {
                    let t = (start - n as f64) / c.fps();
                    c.end = t;
                    preview.release(&ctx, &c, t);
                    if n == 0 {
                        assert!(preview.backward.is_some());
                    } else if start == 93. {
                        assert!(!preview.pending(), "miss at {rate} step {n}");
                    }
                    let deadline = Instant::now() + Duration::from_secs(5);
                    while preview.pending() {
                        preview.poll(&ctx, &c);
                        assert!(Instant::now() < deadline && !preview.error);
                        std::thread::sleep(Duration::from_millis(1));
                    }
                    assert_eq!(preview.last_frame, Some(t));
                    let [w, h] = preview_size(&c);
                    let reference = Command::new("ffmpeg")
                        .args([
                            "-v",
                            "error",
                            "-threads",
                            "6",
                            "-ss",
                            &c.video_seek(t).to_string(),
                            "-i",
                        ])
                        .arg(&c.path)
                        .args([
                            "-map",
                            "0:V:0",
                            "-filter_threads",
                            "1",
                            "-vf",
                            &format!("scale={w}:{h}:flags=fast_bilinear"),
                            "-frames:v",
                            "1",
                            "-threads",
                            "1",
                            "-pix_fmt",
                            "rgba",
                            "-f",
                            "rawvideo",
                            "pipe:1",
                        ])
                        .output()
                        .unwrap();
                    assert!(reference.status.success());
                    let actual = preview.displayed.upgrade().unwrap();
                    assert!(
                        reference.stdout == bytemuck::cast_slice::<_, u8>(&actual.pixels),
                        "wrong image at {rate} {t}"
                    );
                }
            }
        }
    }

    #[test]
    fn opening_frame_requires_complete_bounded_rgba() {
        let valid =
            b"P7\nWIDTH 1\nHEIGHT 1\nDEPTH 4\nMAXVAL 255\nTUPLTYPE RGB_ALPHA\nENDHDR\n\xff\0\0\xff";
        let image = read_opening_frame(&valid[..]).unwrap();
        assert_eq!(image.size, [1, 1]);
        assert_eq!(image.pixels, [egui::Color32::RED]);
        assert!(read_opening_frame(&valid[..valid.len() - 1]).is_none());
        for (w, h) in [(0, 1), (541, 1), (1, 305)] {
            let header = format!(
                "P7\nWIDTH {w}\nHEIGHT {h}\nDEPTH 4\nMAXVAL 255\nTUPLTYPE RGB_ALPHA\nENDHDR\n"
            );
            let mut data = header.into_bytes();
            data.resize(data.len() + w * h * 4, 0);
            assert!(read_opening_frame(&data[..]).is_none());
        }
        assert!(read_opening_frame(&[b'X'; 1024][..]).is_none());
    }

    #[test]
    fn failed_decoder_launch_disconnects_the_frame_channel() {
        let ctx = Context::default();
        let (tx, rx) = mpsc::sync_channel(1);
        let dir = tempfile::tempdir().unwrap();
        let _decoder = launch(
            &ctx,
            Command::new(dir.path().join("missing")),
            move |_, _, _| {
                tx.send(()).unwrap();
            },
        );
        assert_eq!(
            rx.recv_timeout(Duration::from_secs(5)),
            Err(mpsc::RecvTimeoutError::Disconnected)
        );
    }
    #[test]
    fn repeated_cached_pixels_reuse_texture_but_update_time() {
        let ctx = Context::default();
        let mut preview = Preview::default();
        let frame = Arc::new(ColorImage::filled([2, 2], egui::Color32::RED));
        preview.show(&ctx, 0., frame.clone());
        let id = preview.texture.as_ref().unwrap().id();
        preview.show(&ctx, 0.01, frame);
        assert_eq!(preview.texture.as_ref().unwrap().id(), id);
        assert_eq!(preview.last_frame, Some(0.01));
    }
    #[test]
    fn software_renderer_repaints_video_at_fixed_bounds() {
        use egui::{pos2, vec2, Color32, Image, RawInput, Rect};
        use egui_software_backend::{BufferMutRef, ColorFieldOrder, EguiSoftwareRender};
        let ctx = Context::default();
        let mut preview = Preview::default();
        let mut renderer = EguiSoftwareRender::new(ColorFieldOrder::Rgba).with_caching(true);
        let mut pixels = vec![[0; 4]; 64 * 64];
        let rect = Rect::from_min_size(pos2(0., 0.), vec2(64., 64.));
        for (i, color) in [Color32::RED, Color32::GREEN, Color32::BLUE, Color32::RED]
            .into_iter()
            .enumerate()
        {
            preview.show(&ctx, i as f64 / 60., ColorImage::filled([32, 32], color));
            let output = ctx.run_ui(
                RawInput {
                    screen_rect: Some(rect),
                    ..Default::default()
                },
                |ui| {
                    Image::new(preview.texture.as_ref().unwrap())
                        .corner_radius(15)
                        .paint_at(ui, rect);
                },
            );
            let jobs = ctx.tessellate(output.shapes, output.pixels_per_point);
            renderer.render(
                &mut BufferMutRef::new(&mut pixels, 64, 64),
                &jobs,
                &output.textures_delta,
                output.pixels_per_point,
            );
            assert_eq!(
                pixels[32 * 64 + 32],
                color.to_array(),
                "stale preview at frame {i}"
            );
            if i > 0 {
                assert_eq!(output.textures_delta.free.len(), 1);
            }
        }
    }

    #[test]
    fn drag_preroll_only_presents_closer_images_and_never_claims_an_exact_hit() {
        let ctx = Context::default();
        let clip = Clip::new(
            "unused".into(),
            serde_json::json!({"duration":20.,"frame_rate":60.}).into(),
        );
        let mut p = Preview::default();
        let image = || ColorImage::filled([6, 6], egui::Color32::RED);
        p.show(&ctx, 0., image());
        p.at = 10.;
        let (tx, frames) = mpsc::sync_channel(1);
        let (hint, rx) = mpsc::sync_channel(1);
        p.session = Some(Session {
            _decoder: None,
            _audio: None,
            audible: false,
            frames,
            received: false,
        });
        p.hint = Some(rx);
        for (stamp, shown) in [(7., 7.), (9.5, 9.5), (8., 9.5)] {
            hint.send((stamp, image())).unwrap();
            p.poll(&ctx, &clip);
            if stamp == 7. {
                p.drag(&ctx, &clip, 10.05);
                assert_eq!(p.at, 10.);
                assert!(p.pending());
            }
            assert_eq!(p.hint_time, Some(shown));
            assert_eq!(p.last_frame, Some(0.));
            assert!(p.cache.is_empty());
        }
        assert_eq!(p.thumbnails.len(), 3);
        assert_eq!(p.queued_drag, Some(10.05));
        p.release(&ctx, &clip, 10.);
        tx.send((10., image())).unwrap();
        p.poll(&ctx, &clip);
        assert_eq!(p.last_frame, Some(10.));
        assert!(p.hint_time.is_none());
        assert_eq!(p.cache.len(), 1);
    }
    #[test]
    fn opening_hint_never_enters_exact_history_and_is_retired_on_reset() {
        let ctx = Context::default();
        let clip = Clip::new(
            "unused".into(),
            serde_json::json!({"duration":20.,"frame_rate":60.}).into(),
        );
        let (tx, frames) = mpsc::sync_channel(1);
        let (hint, rx) = mpsc::sync_channel(1);
        let mut p = Preview {
            hint: Some(rx),
            session: Some(Session {
                _decoder: None,
                _audio: None,
                audible: false,
                frames,
                received: false,
            }),
            ..Preview::default()
        };
        let image = ColorImage::filled([4, 4], egui::Color32::GREEN);
        hint.send((0., image.clone())).unwrap();
        p.poll(&ctx, &clip);
        assert!(p.texture.is_some() && p.pending());
        assert_eq!(p.hint_time, Some(0.));
        assert!(p.last_frame.is_none() && p.cache.is_empty() && p.thumbnails.is_empty());
        p.reset();
        assert!(p.texture.is_none() && p.hint_time.is_none());
        assert!(tx.send((0., image)).is_err());
    }
    #[test]
    fn distant_drag_retargets_at_first_hint_before_old_seek_completes() {
        let ctx = Context::default();
        let clip = Clip::new(
            "unused".into(),
            serde_json::json!({"duration":20.,"frame_rate":60.}).into(),
        );
        let (old, frames) = mpsc::sync_channel(1);
        let (hint, rx) = mpsc::sync_channel(1);
        let mut p = Preview {
            at: 1.,
            hint: Some(rx),
            session: Some(Session {
                _decoder: None,
                _audio: None,
                audible: false,
                frames,
                received: false,
            }),
            ..Preview::default()
        };
        for t in [6., 9.] {
            p.drag(&ctx, &clip, t);
        }
        assert_eq!(p.queued_drag, Some(9.));
        let image = ColorImage::filled([4, 4], egui::Color32::GREEN);
        p.cache_frame(p.key(&clip, 9.), Arc::new(image.clone()));
        hint.send((0.2, image.clone())).unwrap();
        p.poll(&ctx, &clip);
        assert_eq!(p.last_frame, Some(9.));
        assert!(p.queued_drag.is_none() && p.hint_time.is_none());
        assert!(old.send((1., image)).is_err());
    }

    #[test]
    fn cold_drag_dispatches_only_latest_target_without_another_pointer_event() {
        let ctx = Context::default();
        let clip = Clip::new(
            "unused".into(),
            serde_json::json!({"duration":20.,"frame_rate":60.}).into(),
        );
        let (tx, frames) = mpsc::sync_channel(1);
        let mut p = Preview {
            at: 1.,
            session: Some(Session {
                _decoder: None,
                _audio: None,
                audible: false,
                frames,
                received: false,
            }),
            ..Preview::default()
        };
        for t in [9., 4., 6.] {
            p.drag(&ctx, &clip, t);
            assert_eq!(p.at, 1.);
            assert_eq!(p.queued_drag, Some(t));
        }
        // Simulate the target becoming available during the cold decode.
        let image = ColorImage::filled([6, 6], egui::Color32::RED);
        p.cache
            .push_back((p.key(&clip, 6.), Arc::new(image.clone())));
        tx.send((1., image)).unwrap();
        p.poll(&ctx, &clip);
        assert_eq!(p.last_frame, Some(6.));
        assert!(p.queued_drag.is_none() && !p.pending());
    }

    #[test]
    fn slow_paint_takes_latest_due_frame_even_on_disconnect() {
        let ctx = Context::default();
        let clip = Clip::new(
            "unused".into(),
            serde_json::json!({"duration":2.,"frame_rate":60.}).into(),
        );
        let clock = audio::Clock::new(&clip, 1., None);
        let (tx, frames) = mpsc::sync_channel(1);
        let mut p = Preview {
            playing: true,
            session: Some(Session {
                _decoder: None,
                _audio: Some(clock.clone()),
                audible: false,
                frames,
                received: false,
            }),
            ..Preview::default()
        };
        for t in [0.95, 0.967, 0.983, 1.] {
            assert!(clock.present(t, ColorImage::filled([2, 2], egui::Color32::RED)));
        }
        drop(tx);
        p.poll(&ctx, &clip);
        assert_eq!(p.last_frame, Some(1.));
        p.poll(&ctx, &clip);
        assert_eq!(p.rendered, 1);
        assert!(!p.playing && !p.error);
    }

    #[test]
    #[ignore = "requires FFmpeg with lavfi"]
    fn playback_cadence_with_millisecond_timestamps() {
        let _media = crate::ffmpeg::media_test_guard();
        for fps in [30, 60, 90, 120, 144] {
            let filter = playback_filter("null".into(), fps as f64);
            let output = Command::new("ffmpeg")
                .args([
                    "-v",
                    "error",
                    "-f",
                    "lavfi",
                    "-i",
                    &format!("testsrc2=size=64x64:rate={fps}:duration=2"),
                    "-vf",
                    &format!("settb=1/1000,{filter}"),
                    "-fps_mode",
                    "passthrough",
                    "-f",
                    "framecrc",
                    "-",
                ])
                .output()
                .unwrap();
            assert!(
                output.status.success(),
                "{}",
                String::from_utf8_lossy(&output.stderr)
            );
            let count = String::from_utf8_lossy(&output.stdout)
                .lines()
                .filter(|l| l.starts_with("0,"))
                .count();
            assert_eq!(count, 2 * fps.min(60), "{fps} fps");
        }
    }

    #[test]
    fn pause_keeps_queued_frames_until_resume_and_retires_idle_sessions() {
        let ctx = Context::default();
        let clip = Clip::new(
            "unused".into(),
            serde_json::json!({"duration":10.,"frame_rate":30.}).into(),
        );
        let (tx, frames) = mpsc::sync_channel(1);
        let clock = audio::Clock::new(&clip, 0., None);
        let mut p = Preview {
            playing: true,
            session: Some(Session {
                _decoder: None,
                _audio: Some(clock.clone()),
                audible: false,
                frames,
                received: true,
            }),
            ..Preview::default()
        };
        for n in 1..=10 {
            p.pause(&ctx, clip.end);
            let at = p.at;
            let next = n as f64 / 30.;
            tx.send((next, ColorImage::filled([2, 2], egui::Color32::RED)))
                .unwrap();
            p.poll(&ctx, &clip);
            assert_eq!(p.at, at);
            assert!(!p.pending());
            assert!(!p.resume(&ctx, clip.end, Some(1)));
            assert!(!p.resume(&ctx, clip.end - 1., None));
            assert!(p.resume(&ctx, clip.end, None));
            p.poll(&ctx, &clip);
            assert_eq!(p.at, next);
        }
        p.pause(&ctx, clip.end);
        p.paused.as_mut().unwrap().0 -= Preview::PAUSE_LIMIT;
        p.poll(&ctx, &clip);
        assert!(p.session.is_none());
        assert!(!clock.wait(0.));
    }

    #[test]
    fn drag_release_reuses_pending_frame_and_keeps_final_time() {
        let ctx = Context::default();
        let clip = Clip::new(
            "unused".into(),
            serde_json::json!({"duration":20.,"frame_rate":60.}).into(),
        );
        let (tx, frames) = mpsc::sync_channel(1);
        let mut p = Preview {
            at: 1.001,
            session: Some(Session {
                _decoder: None,
                _audio: None,
                audible: false,
                frames,
                received: false,
            }),
            ..Preview::default()
        };
        p.drag(&ctx, &clip, 7.);
        assert_eq!(p.queued_drag, Some(7.));
        p.drag(&ctx, &clip, 1.005);
        assert!(p.queued_drag.is_none());
        p.drag(&ctx, &clip, 3.);
        p.release(&ctx, &clip, 1.010);
        assert!(!p.retarget_pending(&clip, 1.020));
        tx.send((1.001, ColorImage::filled([6, 6], egui::Color32::RED)))
            .unwrap();
        p.poll(&ctx, &clip);
        assert_eq!(p.last_frame, Some(1.010));
        assert!(!p.pending());
        assert_eq!(p.cache.len(), 1);
    }

    #[test]
    fn cached_drag_preempts_pending_exact_decode() {
        let ctx = Context::default();
        let clip = Clip::new(
            "unused".into(),
            serde_json::json!({"duration":20.,"frame_rate":60.}).into(),
        );
        let (_tx, frames) = mpsc::sync_channel(1);
        let mut p = Preview {
            hardware: true,
            session: Some(Session {
                _decoder: None,
                _audio: None,
                audible: false,
                frames,
                received: false,
            }),
            ..Preview::default()
        };
        p.remember(8., &ColorImage::filled([6, 6], egui::Color32::RED));
        p.drag(&ctx, &clip, 8.05);
        assert_eq!(p.hint_time, Some(8.));
        assert!(p.settle.is_some());
        assert!(!p.pending());
    }
    #[test]
    fn drag_thumbnails_are_bounded_and_never_satisfy_an_exact_seek() {
        let ctx = Context::default();
        let clip = Clip::new(
            "unused".into(),
            serde_json::json!({"duration":30.,"frame_rate":60.}).into(),
        );
        let mut p = Preview::default();
        let image = ColorImage::filled([12, 6], egui::Color32::RED);
        for n in 0..150 {
            p.remember(n as f64 / 10., &image);
        }
        assert_eq!(p.thumbnails.len(), 128);
        for release in [true, false] {
            p.drag(&ctx, &clip, 14.92);
            assert_eq!(p.hint_time, Some(14.9));
            assert_eq!(p.texture.as_ref().unwrap().size(), [4, 2]);
            assert!(!p.pending());
            p.cache
                .push_back((p.key(&clip, 14.92), Arc::new(image.clone())));
            if release {
                p.request(&ctx, &clip, 14.92, false, false);
            } else {
                p.settle = Some(Instant::now());
                p.poll(&ctx, &clip);
            }
            assert_eq!(p.last_frame, Some(14.92));
            assert!(p.hint_time.is_none() && p.settle.is_none());
            assert_eq!(p.texture.as_ref().unwrap().size(), image.size);
            p.cache.clear();
        }
        p.reset();
        assert!(p.thumbnails.is_empty());
    }
    #[test]
    fn cache_respects_frame_boundaries_and_clip_changes() {
        let ctx = Context::default();
        let clip = Clip::new(
            "unused".into(),
            serde_json::json!({"duration":10.,"frame_rate":30.}).into(),
        );
        let mut p = Preview::default();
        for n in 0..40 {
            let (tx, frames) = mpsc::sync_channel(1);
            tx.send((
                n as f64 / 30.,
                ColorImage::filled([1, 1], egui::Color32::RED),
            ))
            .unwrap();
            p.session = Some(Session {
                _decoder: None,
                audible: false,
                _audio: None,
                frames,
                received: false,
            });
            p.poll(&ctx, &clip);
            if n == 0 {
                assert!(Arc::ptr_eq(
                    &p.cache.back().unwrap().1,
                    &p.loop_frame.as_ref().unwrap().1
                ));
            }
        }
        assert_eq!(p.cache.len(), 24);
        assert_eq!(p.cache.front().unwrap().0, 16);
        p.request(&ctx, &clip, 0.667, false, false);
        assert_eq!(p.cache.back().unwrap().0, 21);
        assert_eq!(p.rendered, 41);
        assert!(!p.pending());
        p.reset();
        assert!(p.texture.is_none() && p.cache.is_empty());
    }
}
