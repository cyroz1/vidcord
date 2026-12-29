//! Short, high-resolution recordings can have hundreds of frames between
//! keyframes. Decode once and keep independent, preview-sized JPEGs in RAM.
use super::*;
use std::{
    io::{BufRead, BufReader},
    sync::Mutex,
};

const LIMIT: usize = 96 * 1024 * 1024;
#[derive(Clone)]
struct Frame {
    pts: i64,
    jpeg: Arc<[u8]>,
}
type Frames = Arc<Mutex<Vec<Frame>>>;

// WebM timestamps are often rounded to milliseconds. Search the actual
// presentation timeline instead of assuming an exact multiple of 1/fps.
fn position(frames: &[Frame], t: f64) -> usize {
    let target = (t * 1e6).round() as i64 - 10;
    frames.partition_point(|frame| frame.pts < target)
}

pub(super) struct Proxy {
    decoder: Option<Decoder>,
    frames: Frames,
    retry_software: bool,
}

impl Proxy {
    fn eligible(c: &Clip) -> bool {
        let (w, h) = c.dimensions();
        matches!(
            c.data["codec"].as_str(),
            Some("av1" | "h264" | "hevc" | "vp9")
        ) && c.data["tone_map_preview"] != true
            && c.data["variable_rate"] != true
            && w * h >= 1920. * 1080.
            && (1.0..=60.).contains(&c.fps())
            && (1.0..=2400.).contains(&(c.fps() * c.duration))
    }

    pub fn start(ctx: &Context, c: &Clip) -> Option<Self> {
        Self::eligible(c).then(|| {
            Self::build(
                ctx,
                c,
                std::env::var_os("VIDCORD_SOFTWARE_PREVIEW").is_none(),
            )
        })
    }

    fn build(ctx: &Context, c: &Clip, accelerate: bool) -> Self {
        let fps = c.fps();
        let [w, h] = preview_size(c);
        let mut cmd = raw_command("ffmpeg");
        // Packet lengths and timestamps travel separately from the JPEG bytes.
        // Older FFmpeg builds without mux stats simply use the normal seek path.
        cmd.args(["-nostdin", "-v", "quiet", "-nostats"]);
        if accelerate {
            // Use VideoToolbox explicitly on macOS. Elsewhere
            // let FFmpeg choose a decoder available on the current device.
            cmd.args([
                "-hwaccel",
                if cfg!(target_os = "macos") {
                    "videotoolbox"
                } else {
                    "auto"
                },
            ]);
        }
        cmd.args(["-threads", "3", "-i"])
            .arg(&c.path)
            .args([
                "-map",
                "0:V:0",
                "-filter_threads",
                "1",
                "-vf",
                &format!("scale={w}:{h}:flags=fast_bilinear"),
                "-fps_mode",
                "passthrough",
                "-enc_time_base",
                "1:1000000",
                "-c:v",
                "mjpeg",
                "-threads",
                "2",
                "-q:v",
                "4",
                "-stats_mux_pre",
                "pipe:2",
                "-stats_mux_pre_fmt",
                "{pts} {size}",
                "-f",
                "image2pipe",
                "pipe:1",
            ])
            .stderr(Stdio::piped());
        let frames = Frames::default();
        let output = frames.clone();
        let decoder = launch(ctx, cmd, move |pipe, stderr, _| {
            if let Some(stats) = stderr {
                collect(pipe, BufReader::new(stats), fps, &output);
            }
        });
        Self {
            decoder: Some(decoder),
            frames,
            retry_software: accelerate,
        }
    }

    pub fn reap(&mut self, ctx: &Context, c: &Clip) {
        // Only the producer owns a second reference, dropped before launch wakes us.
        if self.decoder.is_some() && Arc::strong_count(&self.frames) == 1 {
            self.decoder = None;
            if self.retry_software && self.frames.lock().is_ok_and(|frames| frames.is_empty()) {
                *self = Self::build(ctx, c, false);
            }
        }
    }

    pub fn last_target(c: &Clip) -> f64 {
        // WebM rounds presentation timestamps to a millisecond.
        let last = c.duration - 1. / c.fps();
        c.data["time_base"]
            .as_f64()
            .filter(|tick| *tick > 0.)
            .map_or(last, |tick| (last / tick).round() * tick)
    }

    pub fn covers(&self, t: f64) -> bool {
        self.frames
            .lock()
            .is_ok_and(|frames| position(&frames, t) < frames.len())
    }

    pub fn request(
        &self,
        ctx: &Context,
        c: &Clip,
        t: f64,
        play: bool,
        audible: bool,
        audio: impl FnOnce() -> Option<Arc<audio::Clock>>,
    ) -> Option<Session> {
        let frames = {
            let frames = self.frames.lock().ok()?;
            let first = position(&frames, t);
            let end = if play {
                // Never start playback from a partially built range.
                if frames.len() < frame_key(c.end, c.fps()) as usize {
                    return None;
                }
                position(&frames, c.end)
            } else {
                first + 1
            };
            if end <= first {
                return None;
            }
            frames.get(first..end)?.to_vec()
        };
        let clock = audio();
        let timing = clock.clone();
        let (tx, rx) = mpsc::sync_channel(1);
        let ctx = ctx.clone();
        std::thread::spawn(move || {
            for frame in frames {
                let Ok(image) =
                    image::load_from_memory_with_format(&frame.jpeg, image::ImageFormat::Jpeg)
                else {
                    break;
                };
                let rgb = image.into_rgb8();
                let pixels =
                    ColorImage::from_rgb([rgb.width() as usize, rgb.height() as usize], &rgb);
                if let Some(clock) = &timing {
                    if !clock.present(frame.pts as f64 / 1e6, pixels) {
                        return;
                    }
                } else if tx.send((t, pixels)).is_err() {
                    return;
                }
                frame_ready(&ctx);
            }
            drop(tx);
            frame_ready(&ctx);
        });
        Some(Session {
            _decoder: None,
            _audio: clock,
            frames: rx,
            received: false,
            audible,
        })
    }
}

fn collect(mut pipe: impl Read, stats: impl BufRead, fps: f64, frames: &Frames) {
    let mut remaining = LIMIT;
    for (index, line) in stats.lines().take(2400).enumerate() {
        let Ok(line) = line else { break };
        let Some((pts, len)) = line.split_once(' ') else {
            break;
        };
        let (Ok(pts), Ok(len)) = (pts.parse::<i64>(), len.parse::<usize>()) else {
            break;
        };
        // Never guess frame positions across gaps or a nonzero stream offset.
        if (index == 0 && pts != 0)
            || (pts as f64 - index as f64 * 1e6 / fps).abs() > 501.
            || len > remaining
            || !(4..=1024 * 1024).contains(&len)
        {
            break;
        }
        let mut bytes = vec![0; len];
        if pipe.read_exact(&mut bytes).is_err()
            || !bytes.starts_with(&[255, 216])
            || !bytes.ends_with(&[255, 217])
        {
            break;
        }
        remaining -= len;
        frames.lock().unwrap().push(Frame {
            pts,
            jpeg: bytes.into(),
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn stops_at_missing_or_truncated_frame() {
        let frames = Frames::default();
        let data = [255, 216, 255, 217].repeat(3);
        collect(&data[..], &b"0 4\n16667 4\n50000 4\n"[..], 60., &frames);
        assert_eq!(frames.lock().unwrap().len(), 2);
        let frames = Frames::default();
        collect(&data[..3], &b"0 4\n"[..], 60., &frames);
        assert!(frames.lock().unwrap().is_empty());
    }
    #[test]
    fn webm_seek_uses_rounded_presentation_times() {
        let frames = Frames::default();
        let data = [255, 216, 255, 217].repeat(4);
        collect(
            &data[..],
            &b"0 4\n33000 4\n67000 4\n100000 4\n"[..],
            30.,
            &frames,
        );
        let frames = frames.lock().unwrap();
        assert_eq!(frames.len(), 4);
        assert_eq!(position(&frames, 0.033), 1);
        assert_eq!(position(&frames, 0.0331), 2);
        assert_eq!(position(&frames, 0.0669), 2);
        assert_eq!(position(&frames, 0.101), 4);
    }

    #[test]
    fn proxy_limits_and_codec_selection() {
        let mut c = Clip::new(
            "unused".into(),
            serde_json::json!({
                "duration":40.,"frame_rate":60.,"display_width":1920,"display_height":1080
            })
            .into(),
        );
        for codec in ["av1", "h264", "hevc", "vp9", "mpeg2video"] {
            Arc::make_mut(&mut c.data)["codec"] = codec.into();
            assert_eq!(Proxy::eligible(&c), codec != "mpeg2video");
        }
        Arc::make_mut(&mut c.data)["codec"] = "hevc".into();
        for field in ["tone_map_preview", "variable_rate"] {
            Arc::make_mut(&mut c.data)[field] = true.into();
            assert!(!Proxy::eligible(&c));
            Arc::make_mut(&mut c.data)[field] = false.into();
        }
        c.duration = 41.;
        assert!(!Proxy::eligible(&c));
    }

    fn av1_fixture_encoder(encoders: &str) -> (&'static str, [&'static str; 2]) {
        let has = |name| {
            encoders
                .lines()
                .any(|line| line.split_whitespace().nth(1) == Some(name))
        };
        if has("libaom-av1") {
            ("libaom-av1", ["-cpu-used", "8"])
        } else if has("libsvtav1") {
            ("libsvtav1", ["-preset", "11"])
        } else {
            panic!("AV1 fixture requires FFmpeg with libaom-av1 or libsvtav1");
        }
    }

    #[test]
    fn av1_fixture_accepts_both_ci_encoder_builds() {
        assert_eq!(
            av1_fixture_encoder(" V....D libaom-av1  AV1").0,
            "libaom-av1"
        );
        assert_eq!(av1_fixture_encoder(" V..... libsvtav1 AV1").0, "libsvtav1");
    }

    #[test]
    #[ignore = "requires FFmpeg with H.264, HEVC, VP9 and AV1 encoders"]
    fn portable_preview_codecs() {
        let _media = crate::ffmpeg::media_test_guard();
        let dir = tempfile::tempdir().unwrap();
        let ctx = Context::default();
        let encoders = Command::new("ffmpeg")
            .args(["-hide_banner", "-encoders"])
            .output()
            .unwrap();
        assert!(encoders.status.success());
        let (av1, options) = av1_fixture_encoder(&String::from_utf8_lossy(&encoders.stdout));
        for (name, encoder, options) in [
            ("h264.mp4", "libx264", ["-preset", "ultrafast"]),
            ("hevc.mp4", "libx265", ["-preset", "ultrafast"]),
            ("vp9.webm", "libvpx-vp9", ["-deadline", "realtime"]),
            ("av1.mp4", av1, options),
        ] {
            let path = dir.path().join(name);
            assert!(
                Command::new("ffmpeg")
                    .args([
                        "-v",
                        "error",
                        "-f",
                        "lavfi",
                        "-i",
                        "testsrc2=size=1920x1080:rate=30:duration=0.4",
                        "-c:v",
                        encoder,
                        "-threads",
                        "2"
                    ])
                    .args(options)
                    .arg(&path)
                    .status()
                    .unwrap()
                    .success(),
                "{name}"
            );
            let data =
                ffmpeg::probe_video(path.to_str().unwrap(), ffmpeg::start_probe_generation())
                    .unwrap();
            let c = Clip::new(path, data);
            assert_eq!(
                c.data["codec"],
                name.split_once('.').unwrap().0,
                "{encoder}"
            );
            assert!(Proxy::eligible(&c), "{name}: {:?}", c.data);
            // Simulate hardware startup failure without relying on the host GPU.
            let mut retry = Proxy {
                decoder: Some(Decoder::default()),
                frames: Frames::default(),
                retry_software: true,
            };
            retry.reap(&ctx, &c);
            assert!(!retry.retry_software);
            for mut proxy in [Proxy::build(&ctx, &c, true), retry] {
                let start = Instant::now();
                while proxy.decoder.is_some() {
                    proxy.reap(&ctx, &c);
                    assert!(start.elapsed().as_secs() < 20, "{name}");
                    std::thread::sleep(Duration::from_millis(5));
                }
                assert_eq!(proxy.frames.lock().unwrap().len(), 12, "{name}");
                let mut previous = None;
                for t in [0.3, 0.033, 0.2] {
                    let session = proxy.request(&ctx, &c, t, false, false, || None).unwrap();
                    let (stamp, image) =
                        session.frames.recv_timeout(Duration::from_secs(2)).unwrap();
                    assert_eq!(stamp, t);
                    assert_eq!(image.size, preview_size(&c));
                    assert_ne!(previous.as_ref(), Some(&image));
                    previous = Some(image);
                }
                eprintln!(
                    "{name} cached, hardware requested without retry: {}",
                    proxy.retry_software
                );
            }
        }
    }

    #[test]
    #[ignore = "set VIDCORD_AV1_SAMPLE to a short supported CFR recording"]
    fn benchmark_av1_scrubbing() {
        let _media = crate::ffmpeg::media_test_guard();
        let path = std::env::var("VIDCORD_AV1_SAMPLE").unwrap();
        let data = ffmpeg::probe_video(&path, ffmpeg::start_probe_generation()).unwrap();
        let c = Clip::new(path.into(), data);
        let ctx = Context::default();
        let mut p = Preview::default();
        let measure = |p: &mut Preview, t| {
            let start = Instant::now();
            p.release(&ctx, &c, t);
            while p.last_frame != Some(t) {
                p.poll(&ctx, &c);
                assert!(start.elapsed().as_secs() < 10 && !p.error);
                std::thread::sleep(Duration::from_micros(100));
            }
            start.elapsed()
        };
        let targets = [0.717, 0.31, 0.85, 0.12, 0.58].map(|fraction| c.duration * fraction);
        eprintln!("uncached {:?}", targets.map(|t| measure(&mut p, t)));
        if std::env::var_os("VIDCORD_BENCH_COLD").is_some() {
            return;
        }
        p.reset();
        let started = Instant::now();
        #[cfg(windows)]
        {
            p.fallback = true;
        }
        p.open(&ctx, &c, None);
        let proxy = p.proxy.as_mut().unwrap();
        let last = Proxy::last_target(&c);
        while !proxy.covers(last) {
            proxy.reap(&ctx, &c);
            assert!(
                started.elapsed().as_secs() < 25,
                "only {} frames",
                proxy.frames.lock().unwrap().len()
            );
            std::thread::sleep(Duration::from_millis(10));
        }
        eprintln!(
            "built in {:?}, {} bytes",
            started.elapsed(),
            proxy
                .frames
                .lock()
                .unwrap()
                .iter()
                .map(|f| f.jpeg.len())
                .sum::<usize>()
        );
        eprintln!("cached {:?}", targets.map(|t| measure(&mut p, t)));
        let mut times = vec![];
        for i in 0..100 {
            let t = last * ((i * 37) % 100) as f64 / 100.;
            let start = Instant::now();
            if i % 2 == 0 {
                p.drag(&ctx, &c, t)
            } else {
                p.release(&ctx, &c, t)
            }
            while p.last_frame != Some(t) {
                p.poll(&ctx, &c);
                assert!(start.elapsed().as_secs() < 2 && !p.error);
                std::thread::yield_now();
            }
            times.push(start.elapsed());
        }
        times.sort();
        eprintln!("median {:?}, p95 {:?}", times[50], times[95]);
        let start = Instant::now();
        p.request(&ctx, &c, targets[0], true, false);
        let rendered = p.rendered;
        while p.rendered < rendered + 5 {
            p.poll(&ctx, &c);
            assert!(start.elapsed().as_secs() < 2 && !p.error);
            std::thread::sleep(Duration::from_millis(1));
        }
        assert!(p.hardware);
        assert_eq!(p.backend_label(), "Preview · Cached frames");
        p.reset();
        assert_eq!(p.backend_label(), "Preview · Automatic");
        assert!(p.proxy.is_none());
    }
}
