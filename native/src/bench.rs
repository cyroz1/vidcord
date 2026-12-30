//! Opt-in release harness. Only compiled with --features e2e. The runner owns
//! a fresh fixture directory and checks the exported files independently.
use crate::app::Editor;
use std::{
    fs::File,
    io::Write,
    path::PathBuf,
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};
pub struct Bench {
    dir: PathBuf,
    file: File,
    stage: u8,
    n: usize,
    started: Instant,
    frames: usize,
    clock: Instant,
}
impl Bench {
    pub fn new() -> Option<Self> {
        let dir = PathBuf::from(std::env::var_os("VIDCORD_BENCH_DIR")?);
        let file = File::create_new(dir.join("events.csv")).expect("use an empty run directory");
        Some(Self {
            dir,
            file,
            stage: 0,
            n: 0,
            started: Instant::now(),
            frames: 0,
            clock: Instant::now(),
        })
    }
    fn log(&mut self, name: &str, value: usize) {
        writeln!(
            self.file,
            "{},{},{:.3},{}",
            SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap()
                .as_millis(),
            name,
            self.clock.elapsed().as_secs_f64() * 1000.,
            value
        )
        .unwrap();
    }
    fn delay(&self, editor: &Editor, ms: u64) {
        let ctx = editor.app.1.clone();
        std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(ms));
            ctx.request_repaint()
        });
    }
    fn cold_drag(&mut self, e: &mut Editor) {
        let fraction = 0.03 + ((self.n * 37 + 38) % 97) as f64 / 105.;
        let c = &e.clips[0];
        self.frames = e.preview.rendered;
        self.clock = Instant::now();
        if std::env::var_os("VIDCORD_BENCH_FINE_TRIM").is_some() {
            // Walk the out point backward one frame at a time, as when
            // refining a cut on a zoomed timeline. Wait for exact pixels.
            let end = (c.duration * 0.72 - self.n as f64 / c.fps()).max(0.);
            let c = &mut e.clips[0];
            c.trim(0., end, false);
            e.preview.release(&e.app.1, c, c.end);
        } else {
            e.preview.drag(&e.app.1, c, fraction * c.duration);
        }
        self.stage = 11;
    }
    fn seek(&mut self, e: &mut Editor) {
        let fraction = if self.n < 20 {
            if self.n.is_multiple_of(2) {
                0.28
            } else {
                0.72
            }
        } else if (40..60).contains(&self.n) {
            0.51 + (self.n - 40) as f64 / 240.
        } else {
            0.03 + ((self.n * 37) % 97) as f64 / 105.
        };
        self.frames = e.preview.rendered;
        self.clock = Instant::now();
        let t = fraction * e.clips[0].duration;
        if self.n >= 60 {
            e.preview.drag(&e.app.1, &e.clips[0], t)
        } else {
            e.seek(t, false);
        }
        self.stage = 5;
        e.app.1.request_repaint()
    }
    #[cfg(not(feature = "glow"))]
    pub fn presented(&mut self, e: &mut Editor) {
        if self.stage == 20 {
            self.log("window", 0);
            self.stage = 21;
        }
        if self.stage == 21 && e.preview.texture.is_some() && e.ready() {
            let encoder = &e.prefs.current.encoder;
            let hardware = if encoder.is_empty() {
                e.auto != "libx264"
            } else {
                encoder != "libx264"
            };
            self.log("first_frame", usize::from(hardware));
            if let Ok(range) = std::env::var("VIDCORD_BENCH_TRIM") {
                let (start, end) = range.split_once(',').expect("start,end in seconds");
                e.clips[e.index].trim(start.parse().unwrap(), end.parse().unwrap(), false);
            }
            self.stage = 22;
            e.export();
            e.app.1.request_repaint();
        }
    }

    pub fn tick(&mut self, e: &mut Editor) {
        #[cfg(not(feature = "glow"))]
        if self.stage == 0 && std::env::var_os("VIDCORD_BENCH_FLOW").is_some() {
            e.prefs.current = crate::media::Profile {
                destination: 3,
                action: 2,
                folder: self.dir.clone(),
                normalize: std::env::var_os("VIDCORD_BENCH_NORMALIZE").is_some(),
                encoder: std::env::var("VIDCORD_BENCH_ENCODER").unwrap_or_default(),
                ..Default::default()
            };
            e.mode = 0;
            self.stage = 20;
        }
        if self.stage == 22 && !e.busy {
            assert!(
                e.notices
                    .last()
                    .is_some_and(|(s, _)| s.starts_with("Saved ")),
                "export failed: {:?}",
                e.notices
            );
            self.log("finished", 0);
            self.stage = 23;
            e.app.1.send_viewport_cmd(egui::ViewportCommand::Close);
        }
        match self.stage {
            0 => {
                self.log("ready", 0);
                e.prefs.current.destination = 3;
                e.prefs.current.action = 2;
                e.prefs.current.folder = self.dir.clone();
                self.started = Instant::now();
                self.stage = 1;
                self.delay(e, 4050);
            }
            1 if self.started.elapsed().as_secs_f32() >= 4. => {
                self.clock = Instant::now();
                if std::env::var_os("VIDCORD_BENCH_EXPORT_ONLY").is_some() {
                    if std::env::var_os("VIDCORD_BENCH_ORIGINAL").is_some() {
                        e.prefs.current.target = 3;
                    }
                    self.n = 1;
                    self.stage = 7;
                    e.app.1.request_repaint();
                    return;
                }
                self.log("import", 0);
                e.load(vec![self.dir.join("clip-0.mp4")], false);
                self.stage = 2;
            }
            2 if e.preview.texture.is_some() => {
                self.log("preview", usize::from(e.preview.hardware));
                self.started = Instant::now();
                if std::env::var_os("VIDCORD_BENCH_COLD").is_some() {
                    if std::env::var_os("VIDCORD_BENCH_IDLE").is_some() {
                        self.stage = 14;
                        self.delay(e, 3200);
                    } else {
                        self.cold_drag(e);
                    }
                    return;
                }
                self.stage = 3;
                self.delay(e, 1050);
            }
            3 if self.started.elapsed().as_secs_f32() >= 1. => {
                self.clock = Instant::now();
                self.log("play", 0);
                self.frames = e.preview.rendered;
                e.toggle();
                self.stage = 4;
            }
            4 if e.preview.rendered > self.frames => {
                if self.n == 0 {
                    self.log("first_frame", 0);
                    self.n = 1
                }
                if self.clock.elapsed().as_secs_f32() >= 8. || !e.preview.playing {
                    self.n = 0;
                    self.log("hardware_play", usize::from(e.preview.hardware));
                    self.log("pause", e.preview.rendered - self.frames);
                    e.preview.stop();
                    self.seek(e);
                }
            }
            5 if e.preview.rendered > self.frames
                || (self.n >= 60 && e.preview.hint_time.is_some()) =>
            {
                self.log(
                    match self.n {
                        0..20 => "repeat_seek",
                        20..40 => "fresh_seek",
                        40..60 => "forward_seek",
                        _ => "drag_feedback",
                    },
                    self.n,
                );
                self.n += 1;
                self.started = Instant::now();
                self.stage = 6;
                self.delay(e, 120);
            }
            6 if self.started.elapsed().as_millis() >= 100 => {
                if self.n < 80 {
                    self.seek(e)
                } else if std::env::var_os("VIDCORD_BENCH_PREVIEW_ONLY").is_some() {
                    self.log("finished", 0);
                    self.stage = 10;
                    e.app.1.send_viewport_cmd(egui::ViewportCommand::Close)
                } else {
                    self.n = 1;
                    self.stage = 7;
                    e.app.1.request_repaint()
                }
            }
            7 => {
                self.clock = Instant::now();
                self.log("load", self.n);
                e.load(vec![self.dir.join(format!("clip-{}.mp4", self.n))], false);
                self.stage = 8;
            }
            8 if e.ready() => {
                self.log("export", self.n);
                e.export();
                self.stage = 9;
            }
            9 if !e.busy => {
                let output = self.dir.join(format!("clip-{}-vidcord.mp4", self.n));
                if !output.is_file() {
                    self.log("failed", self.n);
                    panic!("export failed: {:?}", e.notices)
                }
                self.log("finished", self.n);
                if self.n == 3 {
                    self.stage = 10;
                    e.app.1.send_viewport_cmd(egui::ViewportCommand::Close)
                } else {
                    self.n += 1;
                    self.stage = 7;
                    self.delay(e, 150)
                }
            }
            14 if self.started.elapsed() >= Duration::from_millis(3200) => self.cold_drag(e),
            11..=13 => {
                let exact = e.preview.rendered > self.frames;
                if self.stage == 11 && (exact || e.preview.hint_time.is_some()) {
                    self.log("feedback", self.n);
                    self.stage = 12;
                }
                if self.stage == 12
                    && (exact
                        || e.preview
                            .hint_time
                            .is_some_and(|stamp| (stamp - e.preview.at).abs() <= 0.75))
                {
                    self.log("nearby", self.n);
                    self.stage = 13;
                }
                if exact {
                    self.log("exact", self.n);
                    self.n += 1;
                    if self.n == 20 {
                        self.log("finished", self.n);
                        self.stage = 10;
                        e.app.1.send_viewport_cmd(egui::ViewportCommand::Close);
                    } else {
                        self.cold_drag(e);
                    }
                }
            }
            _ => {}
        }
    }
}
