//! One active decoder and one pending frame. Replacing a seek drops its receiver
//! and kills only that decoder. Keep the last good frame visible while seeking.
use crate::{ffmpeg, media::Clip};
use egui::{ColorImage, Context, TextureHandle, TextureOptions};
use std::{
    collections::VecDeque,
    io::Read,
    process::{Child, Command, Stdio},
    sync::mpsc::{self, Receiver},
    time::{Duration, Instant},
};

fn command(tool: &str) -> Command {
    let mut cmd = Command::new(tool);
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(0x08000000);
    }
    ffmpeg::configure_ffmpeg_command(&mut cmd);
    cmd.args(["-v", "error"])
        .stdin(Stdio::null())
        .stderr(Stdio::null())
        .stdout(Stdio::null());
    cmd
}
struct Process(Child);
impl Drop for Process {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}
struct Session {
    _decoder: Process,
    _audio: Option<Process>,
    frames: Receiver<(f64, ColorImage)>,
    received: bool,
}
#[derive(Default)]
pub struct Preview {
    session: Option<Session>,
    cache: VecDeque<(i64, ColorImage)>,
    pub texture: Option<TextureHandle>,
    pub at: f64,
    pub playing: bool,
    pub error: bool,
    pub rendered: usize,
    pub last_frame: Option<f64>,
    pub sound: bool,
}
impl Preview {
    pub fn stop(&mut self) {
        self.session = None;
        self.playing = false
    }
    pub fn reset(&mut self) {
        *self = Self {
            sound: self.sound,
            ..Self::default()
        }
    }
    fn show(&mut self, ctx: &Context, t: f64, image: ColorImage) {
        self.at = t;
        self.rendered += 1;
        self.last_frame = Some(t);
        if let Some(tex) = &mut self.texture {
            tex.set(image, TextureOptions::LINEAR)
        } else {
            self.texture = Some(ctx.load_texture("preview", image, TextureOptions::LINEAR))
        }
    }
    pub fn poll(&mut self, ctx: &Context, clip: &Clip) {
        let Some(s) = &mut self.session else { return };
        match s.frames.try_recv() {
            Ok((t, image)) => {
                s.received = true;
                if !self.playing {
                    self.cache
                        .push_back(((t * clip.fps()).round() as i64, image.clone()));
                    if self.cache.len() > 16 {
                        self.cache.pop_front();
                    }
                    self.session = None;
                }
                self.show(ctx, t, image)
            }
            Err(mpsc::TryRecvError::Disconnected) => {
                self.error = !s.received;
                self.stop()
            }
            Err(mpsc::TryRecvError::Empty) => {}
        }
    }
    pub fn request(&mut self, ctx: &Context, c: &Clip, time: f64, play: bool, audible: bool) {
        self.stop();
        self.error = false;
        let t = time.clamp(0., (c.duration - 1. / c.fps()).max(0.));
        self.at = t;
        if !play {
            let frame = (t * c.fps()).round() as i64;
            if let Some((_, image)) = self.cache.iter().find(|(key, _)| *key == frame) {
                self.show(ctx, t, image.clone());
                return;
            }
        }
        let (w, h) = c.dimensions();
        let scale = (540. / w).min(304. / h).min(1.);
        let size = [
            (w * scale).round().max(1.) as usize,
            (h * scale).round().max(1.) as usize,
        ];
        let fps = c.fps().clamp(1., 60.);
        let duration = (c.end - t).max(1. / fps).min(c.duration);
        let mut decoder = command("ffmpeg");
        decoder
            .args([
                "-nostdin",
                "-threads",
                if play || t == 0. { "3" } else { "6" },
                "-ss",
                &t.to_string(),
                "-i",
            ])
            .arg(&c.path)
            .args([
                "-map",
                "0:V:0",
                "-an",
                "-sn",
                "-filter_threads",
                "1",
                "-vf",
                &format!("scale={}:{}:flags=fast_bilinear", size[0], size[1]),
            ]);
        if play {
            decoder.args(["-t", &duration.to_string(), "-r", &fps.to_string()]);
        } else {
            decoder.args(["-frames:v", "1"]);
        }
        let Ok(mut child) = decoder
            .args([
                "-threads", "1", "-pix_fmt", "rgba", "-f", "rawvideo", "pipe:1",
            ])
            .stdout(Stdio::piped())
            .spawn()
        else {
            self.error = true;
            return;
        };
        let mut pipe = child.stdout.take().unwrap();
        let audio = if play && audible && self.sound && !c.tracks.is_empty() {
            command("ffplay")
                .args([
                    "-autoexit",
                    "-nodisp",
                    "-vn",
                    "-ss",
                    &t.to_string(),
                    "-t",
                    &duration.to_string(),
                    "-i",
                ])
                .arg(&c.path)
                .spawn()
                .ok()
                .map(Process)
        } else {
            None
        };
        let (tx, rx) = mpsc::sync_channel(1);
        let ctx = ctx.clone();
        std::thread::spawn(move || {
            let mut bytes = vec![0; size[0] * size[1] * 4];
            let mut index = 0;
            let mut clock = None;
            while pipe.read_exact(&mut bytes).is_ok() {
                let start = clock.get_or_insert_with(Instant::now);
                let delta = index as f64 / fps;
                let delay = Duration::from_secs_f64(delta).saturating_sub(start.elapsed());
                if !delay.is_zero() {
                    std::thread::sleep(delay)
                }
                if tx
                    .send((t + delta, ColorImage::from_rgba_unmultiplied(size, &bytes)))
                    .is_err()
                {
                    break;
                }
                ctx.request_repaint();
                index += 1;
            }
            drop(tx);
            ctx.request_repaint();
        });
        self.session = Some(Session {
            _decoder: Process(child),
            _audio: audio,
            frames: rx,
            received: false,
        });
        self.playing = play;
    }
}
pub fn snapshot(c: &Clip, time: f64) -> Result<Vec<u8>, String> {
    let out = command("ffmpeg")
        .args(["-nostdin", "-ss", &time.to_string(), "-i"])
        .arg(&c.path)
        .args([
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
        .stdout(Stdio::piped())
        .output()
        .map_err(|e| e.to_string())?;
    if out.status.success() && !out.stdout.is_empty() {
        Ok(out.stdout)
    } else {
        Err("Cannot capture this frame".into())
    }
}
