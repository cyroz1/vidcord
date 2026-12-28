//! Pay FFmpeg executable startup while the user is choosing a position.
//! No input is opened or decoded until a numeric seek time arrives.
use super::*;
use std::io::Write;

struct Job {
    time: f64,
    start: f64,
    owner: std::sync::Weak<std::sync::OnceLock<Process>>,
    send: FrameSender,
}

pub(super) struct Standby {
    path: std::path::PathBuf,
    tx: mpsc::SyncSender<Job>,
}

impl Standby {
    pub fn start(ctx: &Context, c: &Clip) -> Self {
        let (tx, rx) = mpsc::sync_channel::<Job>(0);
        let ctx = ctx.clone();
        let [w, h] = preview_size(c);
        let mut cmd = raw_command("ffmpeg");
        // FFmpeg's -/ option reads the argument from a file. EOF terminates
        // the timestamp. The media path is a separate ordinary -i argument.
        cmd.stdin(Stdio::piped()).stdout(Stdio::piped()).args([
            "-nostdin",
            "-threads",
            seek_threads(c),
            "-/ss",
            "pipe:0",
        ]);
        video_input(&mut cmd, c, &format!("scale={w}:{h}:flags=fast_bilinear"));
        cmd.args(["-frames:v", "1"]).args(RAW_OUTPUT);
        std::thread::spawn(move || {
            ffmpeg::configure_ffmpeg_command(&mut cmd);
            let Ok(child) = cmd.spawn() else {
                drop(rx);
                ctx.request_repaint();
                return;
            };
            let mut process = Process(Some(child));
            let Ok(job) = rx.recv_timeout(Duration::from_secs(15)) else {
                return;
            };
            let mut read = || -> std::io::Result<()> {
                let child = process.0.as_mut().unwrap();
                let mut pipe = child.stdout.take().unwrap();
                let mut input = child.stdin.take().unwrap();
                let Some(owner) = job.owner.upgrade() else {
                    return Ok(());
                };
                let _ = owner.set(Process(process.0.take()));
                drop(owner);
                write!(input, "{}", job.start)?;
                drop(input);
                let mut pixels = vec![egui::Color32::TRANSPARENT; w * h];
                pipe.read_exact(bytemuck::cast_slice_mut(&mut pixels))?;
                let _ = job.send.send((job.time, ColorImage::new([w, h], pixels)));
                Ok(())
            };
            let _ = read();
            drop(job);
            frame_ready(&ctx);
        });
        Self {
            path: c.path.clone(),
            tx,
        }
    }

    pub fn request(self, c: &Clip, time: f64, audible: bool) -> Option<Session> {
        if self.path != c.path {
            return None;
        }
        let decoder = Decoder::default();
        let (send, frames) = mpsc::sync_channel(1);
        self.tx
            .try_send(Job {
                time,
                start: c.video_seek(time),
                owner: Arc::downgrade(&decoder),
                send,
            })
            .ok()?;
        Some(Session {
            _decoder: Some(decoder),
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
}
