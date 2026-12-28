//! Short, high-resolution AV1 recordings can have hundreds of frames between
//! keyframes. Decode once and keep independent, preview-sized JPEGs in RAM.
use super::*;
use std::{
    io::{BufRead, BufReader},
    sync::Mutex,
};

const LIMIT: usize = 96 * 1024 * 1024;
type Frames = Arc<Mutex<Vec<Arc<[u8]>>>>;

pub(super) struct Proxy {
    decoder: Option<Decoder>,
    frames: Frames,
}

impl Proxy {
    pub fn start(ctx: &Context, c: &Clip) -> Option<Self> {
        let fps = c.fps();
        let (w, h) = c.dimensions();
        if c.data["codec"] != "av1"
            || c.data["tone_map_preview"] == true
            || c.data["variable_rate"] == true
            || w * h < 1920. * 1080.
            || !(1.0..=60.).contains(&fps)
            || !(1.0..=2400.).contains(&(fps * c.duration))
            || std::env::var_os("VIDCORD_SOFTWARE_PREVIEW").is_some()
        {
            return None;
        }
        let [w, h] = preview_size(c);
        let mut cmd = raw_command("ffmpeg");
        // Packet lengths and timestamps travel separately from the JPEG bytes.
        // Older FFmpeg builds without mux stats simply use the normal seek path.
        cmd.args([
            "-nostdin",
            "-v",
            "quiet",
            "-nostats",
            "-hwaccel",
            "videotoolbox",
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
        Some(Self {
            decoder: Some(decoder),
            frames,
        })
    }

    pub fn reap(&mut self) {
        // Only the producer owns a second reference, dropped before launch wakes us.
        if self.decoder.is_some() && Arc::strong_count(&self.frames) == 1 {
            self.decoder = None;
        }
    }

    pub fn covers(&self, t: f64, fps: f64) -> bool {
        self.frames
            .lock()
            .is_ok_and(|frames| (frame_key(t, fps) as usize) < frames.len())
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
        let fps = c.fps();
        let first = frame_key(t, fps) as usize;
        let end = if play {
            frame_key(c.end, fps) as usize
        } else {
            first + 1
        };
        if end <= first {
            return None;
        }
        let frames = self.frames.lock().ok()?.get(first..end)?.to_vec();
        let clock = audio();
        let timing = clock.clone();
        let (tx, rx) = mpsc::sync_channel(1);
        let ctx = ctx.clone();
        std::thread::spawn(move || {
            for (i, bytes) in frames.iter().enumerate() {
                let Ok(image) =
                    image::load_from_memory_with_format(bytes, image::ImageFormat::Jpeg)
                else {
                    break;
                };
                let rgb = image.into_rgb8();
                let pixels =
                    ColorImage::from_rgb([rgb.width() as usize, rgb.height() as usize], &rgb);
                let stamp = if play { (first + i) as f64 / fps } else { t };
                if timing.as_ref().is_some_and(|clock| !clock.wait(stamp))
                    || tx.send((stamp, pixels)).is_err()
                {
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
        if (pts as f64 - index as f64 * 1e6 / fps).abs() > 10.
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
        frames.lock().unwrap().push(bytes.into());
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
    #[ignore = "set VIDCORD_AV1_SAMPLE to a short 60 fps AV1 recording"]
    fn benchmark_av1_scrubbing() {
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
        p.reset();
        let started = Instant::now();
        p.open(&ctx, &c, None);
        let proxy = p.proxy.as_ref().unwrap();
        let last = c.duration - 1. / c.fps();
        while !proxy.covers(last, c.fps()) {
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
                .map(|f| f.len())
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
        p.reset();
        assert!(p.proxy.is_none());
    }
}
