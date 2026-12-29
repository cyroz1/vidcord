//! Pay FFmpeg executable startup while the user is choosing a position.
//! No input is opened or decoded until a numeric seek time arrives.
use super::*;
use std::io::Write;

// Budget by coded area as well as display area (anamorphic sources).
fn decoded_pixels(c: &Clip) -> f64 {
    let (w, h) = c.dimensions();
    (w * h).max(c.data["width"].as_f64().unwrap_or(w) * c.data["height"].as_f64().unwrap_or(h))
}

// dav1d normally buffers only sqrt(threads) frames. Allow a deeper
// pipeline for independent single-frame seeks, never playback or stepping
// through a live pipe. Limit concurrent decoded surfaces at high resolutions.
pub(super) fn av1_threads(c: &Clip) -> Option<usize> {
    if c.data["codec"] != "av1" || c.data["tone_map_preview"] == true {
        return None;
    }
    let pixels = decoded_pixels(c);
    static CORES: std::sync::OnceLock<usize> = std::sync::OnceLock::new();
    let cores = *CORES.get_or_init(|| std::thread::available_parallelism().map_or(1, usize::from));
    let limit = if pixels <= 1920. * 1080. && c.data["pix_fmt"] == "yuv420p" {
        24
    } else if pixels <= 2560. * 1440. {
        12
    } else {
        8
    };
    (cores >= 6).then_some((cores * 5 / 2).min(limit))
}

pub(super) fn capacity(c: &Clip) -> usize {
    if c.data["codec"] != "vp9"
        // WebM with Opus can start a few milliseconds before the video
        // because of audio pre-skip. FFmpeg reports seek-relative PTS,
        // so that constant offset cancels between requests.
        || !c.data["start_time"].as_f64().is_some_and(|start| (-0.010..=0.).contains(&start))
        || c.data["variable_rate"] != false
        || c.data["tone_map_preview"] == true
        || !(1.0..=60.).contains(&c.fps())
    {
        return 0;
    }
    let pixels = decoded_pixels(c);
    if pixels <= 1920. * 1080. && c.data["pix_fmt"] == "yuv420p" {
        2
    } else if pixels <= 2560. * 1440. {
        1
    } else {
        0
    }
}

// A single cold seek through a long 1080p60 GOP can take several
// seconds. Keep the bounded pool alive through an intervening jump.
const IDLE: Duration = Duration::from_secs(10);

#[derive(Default)]
pub(super) struct Pool {
    pending: Option<Receiver<Vec<f64>>>,
    keys: Vec<f64>,
    range: std::ops::Range<f64>,
    saved: Vec<(f64, Instant, Standby)>,
}

impl Pool {
    pub fn index(&mut self, c: &Clip, t: f64) {
        // One bounded packet scan at a time, even during a long drag.
        self.collect();
        if !self.range.contains(&t) && self.pending.is_none() {
            let start = (t - 30.).max(0.);
            self.range = start..start + 60.;
            self.keys.clear();
            self.saved.clear();
            let path = c.path.clone();
            let (tx, rx) = mpsc::channel();
            self.pending = Some(rx);
            std::thread::spawn(move || {
                let _ = tx.send(
                    keyframes(&path, &format!("{start}%{}", start + 60.)).unwrap_or_default(),
                );
            });
        }
    }

    fn collect(&mut self) {
        if let Some(Ok(keys)) = self.pending.as_ref().map(Receiver::try_recv) {
            self.keys = keys;
            self.pending = None;
        }
    }

    fn gop(&self, t: f64) -> Option<f64> {
        let i = self.keys.partition_point(|k| *k <= t);
        i.checked_sub(1).map(|j| self.keys[j])
    }

    pub fn resume(&mut self, t: f64, fps: f64) -> Option<Standby> {
        if !self.range.contains(&t) {
            return None;
        }
        let key = self.gop(t)?;
        // Advance only within the same GOP when at least a quarter of the
        // decoding can be avoided. Keyframes guide cost, never frame choice.
        let (i, _) = self
            .saved
            .iter()
            .enumerate()
            .rev()
            .find(|(_, (pos, since, _))| {
                since.elapsed() < IDLE
                    && *pos >= key
                    && t - *pos > 2. / fps
                    && t - *pos < (t - key) * 0.75
            })?;
        Some(self.saved.remove(i).2)
    }

    pub fn park(&mut self, ctx: &Context, c: &Clip, t: f64, worker: Standby) {
        self.collect();
        if !self.range.contains(&t) || self.gop(t).is_none_or(|k| t - k < 0.45) {
            return;
        }
        self.saved.push((t, Instant::now(), worker));
        // Keep the most expensive positions to reconstruct. On long
        // recordings timestamps alone are not a proxy for distance to key.
        let keys = &self.keys;
        let cost = |t: f64| t - keys[keys.partition_point(|k| *k <= t) - 1];
        self.saved.sort_by(|a, b| cost(a.0).total_cmp(&cost(b.0)));
        if self.saved.len() > capacity(c) {
            self.saved.remove(0);
        }
        ctx.request_repaint_after(IDLE);
    }

    pub fn expire(&mut self, ctx: &Context) {
        self.saved.retain(|(_, since, _)| {
            let remaining = IDLE.saturating_sub(since.elapsed());
            if remaining.is_zero() {
                return false;
            }
            ctx.request_repaint_after(remaining);
            true
        });
    }
}

struct Job {
    time: f64,
    start: f64,
    send: FrameSender,
}

pub(super) struct Standby {
    path: std::path::PathBuf,
    tx: mpsc::SyncSender<Job>,
    decoder: Decoder,
}

// Builds using a different AV1 decoder reject dav1d's private option before
// opening the input. Check once on a worker so standby seeks still work.
fn supports_frame_delay() -> bool {
    static SUPPORTED: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *SUPPORTED.get_or_init(|| {
        let mut cmd = raw_command("ffmpeg");
        cmd.args(["-hide_banner", "-h", "decoder=libdav1d"]);
        ffmpeg::configure_ffmpeg_command(&mut cmd);
        crate::gpu::spawn_captured_command(&mut cmd)
            .and_then(|child| child.wait_for_output(Duration::from_secs(2)))
            .ok()
            .flatten()
            .is_some_and(|output| {
                output.status.success()
                    && String::from_utf8_lossy(&output.stdout).contains("-max_frame_delay")
            })
    })
}

impl Standby {
    pub fn start(ctx: &Context, c: &Clip) -> Self {
        let (tx, rx) = mpsc::sync_channel::<Job>(1);
        let ctx = ctx.clone();
        let [w, h] = preview_size(c);
        let mut cmd = raw_command("ffmpeg");
        let decoder = Decoder::default();
        let owner = Arc::downgrade(&decoder);
        let reusable = capacity(c) > 0;
        cmd.stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .arg("-nostdin");
        let threads = av1_threads(c);
        let path = c.path.clone();
        let default_threads = seek_threads(c);
        std::thread::spawn(move || {
            if let Some(n) = threads.filter(|_| supports_frame_delay()) {
                let n = n.to_string();
                cmd.args(["-threads", &n, "-max_frame_delay", &n]);
            } else {
                cmd.args(["-threads", default_threads]);
            }
            // Only the numeric timestamp travels over stdin. FFmpeg waits for
            // EOF before opening the ordinary -i input.
            cmd.args(["-/ss", "pipe:0"]);
            let mut filter = format!("scale={w}:{h}:flags=fast_bilinear");
            if reusable {
                cmd.args(["-v", "info", "-nostats"]).stderr(Stdio::piped());
                filter.push_str(",settb=AVTB,showinfo=checksum=0");
            }
            video_input(&mut cmd, &path, &filter);
            if reusable {
                cmd.args(["-fps_mode", "passthrough"]);
            } else {
                cmd.args(["-frames:v", "1"]);
            }
            cmd.args(RAW_OUTPUT);
            let mut run = || -> std::io::Result<()> {
                ffmpeg::configure_ffmpeg_command(&mut cmd);
                let mut child = cmd.spawn()?;
                let mut pipe = child.stdout.take().unwrap();
                let mut input = child.stdin.take().unwrap();
                let stderr = child.stderr.take();
                let process = Process(Some(child));
                let Ok(mut job) = rx.recv_timeout(Duration::from_secs(15)) else {
                    return Ok(());
                };
                let Some(slot) = owner.upgrade() else {
                    return Ok(());
                };
                let _ = slot.set(process);
                drop(slot);
                let origin = job.start;
                write!(input, "{origin}")?;
                drop(input);
                let stamps = stderr.map(presentation_times);
                loop {
                    let mut pixels = vec![egui::Color32::TRANSPARENT; w * h];
                    loop {
                        pipe.read_exact(bytemuck::cast_slice_mut(&mut pixels))?;
                        let Some(stamps) = &stamps else { break };
                        let Ok(pts) = stamps.recv_timeout(Duration::from_secs(2)) else {
                            return Ok(());
                        };
                        // Each raw image is paired with its own seek-relative
                        // PTS. Compare in microseconds, including rounded WebM
                        // timestamps. Never infer the skip count from fps.
                        if pts >= ((job.start - origin) * 1e6).round() as i64 {
                            break;
                        }
                    }
                    if job
                        .send
                        .send((job.time, ColorImage::new([w, h], pixels)))
                        .is_err()
                        || !reusable
                    {
                        break;
                    }
                    drop(job);
                    frame_ready(&ctx);
                    let Ok(next) = rx.recv_timeout(IDLE) else {
                        break;
                    };
                    job = next;
                }
                Ok(())
            };
            let _ = run();
            drop(rx);
            frame_ready(&ctx);
        });
        Self {
            path: c.path.clone(),
            tx,
            decoder,
        }
    }

    pub fn request(&self, c: &Clip, time: f64, audible: bool) -> Option<Session> {
        if self.path != c.path {
            return None;
        }
        let (send, frames) = mpsc::sync_channel(1);
        self.tx
            .try_send(Job {
                time,
                start: c.video_seek(time),
                send,
            })
            .ok()?;
        Some(Session {
            _decoder: Some(self.decoder.clone()),
            audible,
            _audio: None,
            frames,
            received: false,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn vp9_decoder_budget_is_bounded_by_source_and_timing() {
        let mut c = Clip::new(
            "unused".into(),
            serde_json::json!({
                "duration":15.,"codec":"vp9","frame_rate":60.,"width":1920,"height":1080,
                "pix_fmt":"yuv420p","variable_rate":false,"start_time":0.
            })
            .into(),
        );
        assert_eq!(capacity(&c), 2);
        Arc::make_mut(&mut c.data)["start_time"] = (-0.007).into();
        assert_eq!(capacity(&c), 2);
        for offset in [0.1, -0.1] {
            Arc::make_mut(&mut c.data)["start_time"] = offset.into();
            assert_eq!(capacity(&c), 0);
        }
        Arc::make_mut(&mut c.data)["start_time"] = 0.0.into();
        Arc::make_mut(&mut c.data)["variable_rate"] = true.into();
        assert_eq!(capacity(&c), 0);
        Arc::make_mut(&mut c.data)["variable_rate"] = false.into();
        Arc::make_mut(&mut c.data)["width"] = 2560.into();
        assert_eq!(capacity(&c), 1);
        Arc::make_mut(&mut c.data)["width"] = 3840.into();
        assert_eq!(capacity(&c), 0);
    }

    #[test]
    fn unsupported_standby_retries_latest_position_and_reset_reenables_it() {
        let ctx = Context::default();
        let c = Clip::new(
            "unused".into(),
            serde_json::json!({"duration":6.,"frame_rate":60.}).into(),
        );
        let (send, frames) = mpsc::sync_channel(1);
        drop(send);
        let mut p = Preview {
            at: 1.,
            queued_drag: Some(4.),
            using_idle_seek: true,
            session: Some(Session {
                _decoder: Some(Decoder::default()),
                _audio: None,
                audible: false,
                frames,
                received: false,
            }),
            ..Preview::default()
        };
        p.cache_frame(
            p.key(&c, 4.),
            Arc::new(ColorImage::filled([2, 2], egui::Color32::BLUE)),
        );
        p.poll(&ctx, &c);
        assert_eq!(p.last_frame, Some(4.));
        assert!(p.disable_idle_seek && !p.using_idle_seek && !p.pending());
        p.reset();
        assert!(!p.disable_idle_seek && p.idle_seek.is_none());
    }

    #[test]
    #[ignore = "requires VIDCORD_SEEK_DIR with four 6s clips and FFmpeg supporting -/ss"]
    fn uncached_pixels_match_direct_seeks() {
        let _media = crate::ffmpeg::media_test_guard();
        let dir = std::path::PathBuf::from(std::env::var_os("VIDCORD_SEEK_DIR").unwrap());
        let ctx = Context::default();
        for name in ["h264.mp4", "hevc.mp4", "vp9.webm", "av1.mp4"] {
            let path = dir.join(name);
            let data =
                ffmpeg::probe_video(path.to_str().unwrap(), ffmpeg::start_probe_generation())
                    .unwrap();
            let mut c = Clip::new(path, data);
            Arc::make_mut(&mut c.data)["pix_fmt"] = "portable".into();
            let mut preview = Preview::default();
            preview.prepare_seek(&ctx, &c);
            for t in [4.302, 1.86, 5.1, 0.72, 3.48, 1., 1.0001, 5.95] {
                // Force independent random requests even on adjacent targets.
                preview.at = t;
                preview.cache.clear();
                let mut reference = Preview {
                    at: t,
                    disable_idle_seek: true,
                    ..Preview::default()
                };
                reference.release(&ctx, &c, t);
                let deadline = Instant::now() + Duration::from_secs(10);
                let poll = |p: &mut Preview| {
                    while p.pending() {
                        p.poll(&ctx, &c);
                        assert!(!p.error && Instant::now() < deadline);
                        std::thread::sleep(Duration::from_millis(1));
                    }
                    assert_eq!(p.last_frame, Some(t));
                    p.displayed.upgrade().unwrap()
                };
                let expected = poll(&mut reference);
                preview.release(&ctx, &c, t);
                assert!(preview.using_idle_seek);
                let actual = poll(&mut preview);
                assert!(!preview.disable_idle_seek);
                assert!(actual == expected, "{name} differs at {t}");
            }
        }
    }
    #[test]
    #[ignore = "requires VIDCORD_LONG_GOP_DIR with 15s 1080p60 VP9 WebM and AV1 MP4"]
    fn long_gop_jumps_match_independent_frames() {
        let _media = crate::ffmpeg::media_test_guard();
        let root = std::path::PathBuf::from(std::env::var_os("VIDCORD_LONG_GOP_DIR").unwrap());
        let ctx = Context::default();
        for name in ["vp9.webm", "av1.mp4"] {
            let path = root.join(name);
            let data =
                ffmpeg::probe_video(path.to_str().unwrap(), ffmpeg::start_probe_generation())
                    .unwrap();
            let c = Clip::new(path, data);
            let mut p = Preview::default();
            #[cfg(windows)]
            {
                p.fallback = true;
            }
            let mut resumed = 0;
            for t in [
                10.755, 4.65, 12.75, 1.8, 8.701, 2.006, 9.999, 11.0001, 14.933,
            ] {
                let parked: Vec<_> = p
                    .vp9
                    .saved
                    .iter()
                    .map(|(_, _, s)| Arc::downgrade(&s.decoder))
                    .collect();
                p.release(&ctx, &c, t);
                if p.active_seek.as_ref().is_some_and(|worker| {
                    parked
                        .iter()
                        .any(|weak| weak.ptr_eq(&Arc::downgrade(&worker.decoder)))
                }) {
                    resumed += 1;
                }
                let deadline = Instant::now() + Duration::from_secs(10);
                while p.pending() {
                    p.poll(&ctx, &c);
                    assert!(Instant::now() < deadline && !p.error);
                    std::thread::sleep(Duration::from_millis(1));
                }
                assert_eq!(p.last_frame, Some(t));
                assert!(!p.disable_idle_seek);
                let mut cmd = raw_command("ffmpeg");
                cmd.args(["-threads", "6", "-ss", &c.video_seek(t).to_string()]);
                video_input(&mut cmd, &c.path, "scale=540:304:flags=fast_bilinear");
                let expected = cmd
                    .args(["-frames:v", "1"])
                    .args(RAW_OUTPUT)
                    .stdout(Stdio::piped())
                    .output()
                    .unwrap();
                let actual = p.displayed.upgrade().unwrap();
                assert!(
                    expected.status.success()
                        && expected.stdout == bytemuck::cast_slice::<_, u8>(&actual.pixels),
                    "{name} at {t}"
                );
            }
            if name == "vp9.webm" {
                assert!(resumed >= 2, "only {resumed} VP9 continuations");
            }
            p.reset();
            assert!(p.vp9.saved.is_empty() && p.active_seek.is_none());
        }
    }
}
