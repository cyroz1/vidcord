//! The device callback is the master clock. Decode and device setup never
//! block the UI. Pausing or seeking retires the entire playback generation.
use super::*;
use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use std::sync::{
    atomic::{AtomicBool, AtomicI64, Ordering::*},
    OnceLock,
};

pub(super) struct Clock {
    pub start: f64,
    origin: OnceLock<Instant>,
    offset_us: AtomicI64,
    waiting: AtomicBool,
    cancelled: AtomicBool,
    owner: OnceLock<std::thread::Thread>,
}

impl Clock {
    pub fn new(c: &Clip, t: f64, track: Option<usize>) -> Arc<Self> {
        let clock = Arc::new(Self {
            start: t,
            origin: OnceLock::new(),
            offset_us: 0.into(),
            waiting: track.is_some().into(),
            cancelled: false.into(),
            owner: OnceLock::new(),
        });
        if let Some(track) = track {
            let clock = clock.clone();
            let path = c.path.clone();
            let duration = c.end - t;
            std::thread::spawn(move || {
                let _ = clock.owner.set(std::thread::current());
                if output(&clock, &path, track, duration).is_none() {
                    clock.waiting.store(false, Release);
                    crate::log::vidcord_log("Preview audio unavailable, using video clock");
                }
            });
        }
        clock
    }
    pub fn cancel(&self) {
        self.cancelled.store(true, Release);
        if let Some(owner) = self.owner.get() {
            owner.unpark();
        }
    }
    fn position(&self) -> f64 {
        let elapsed = self.origin.get().map_or(0., |v| v.elapsed().as_secs_f64());
        self.start + elapsed + self.offset_us.load(Acquire) as f64 / 1e6
    }
    pub fn wait(&self, pts: f64) -> bool {
        let start = self.origin.get_or_init(Instant::now);
        loop {
            if self.cancelled.load(Acquire) {
                return false;
            }
            if self.waiting.load(Acquire) && start.elapsed() < Duration::from_millis(450) {
                if pts <= self.start + 0.00001 {
                    return true;
                }
                std::thread::sleep(Duration::from_millis(2));
                continue;
            }
            let delta = pts - self.position();
            if delta <= 0.0005 {
                return true;
            }
            std::thread::sleep(Duration::from_secs_f64(delta.min(0.012)));
        }
    }
}

fn output(clock: &Arc<Clock>, path: &std::path::Path, track: usize, duration: f64) -> Option<()> {
    if clock.cancelled.load(Acquire) {
        return None;
    }
    let device = cpal::default_host().default_output_device()?;
    let config = device.default_output_config().ok()?;
    let rate = config.sample_rate().0;
    let channels = config.channels();
    if !(1..=8).contains(&channels) || rate == 0 {
        return None;
    }
    if clock.cancelled.load(Acquire) {
        return None;
    }
    let mut child = Process(Some(
        command("ffmpeg")
            .args(["-nostdin", "-ss", &clock.start.to_string(), "-i"])
            .arg(path)
            .args([
                "-map",
                &format!("0:a:{track}"),
                "-vn",
                "-t",
                &duration.to_string(),
                "-filter_threads",
                "1",
                "-af",
                "aresample=async=1:first_pts=0",
                "-ac",
                &channels.to_string(),
                "-ar",
                &rate.to_string(),
                "-f",
                "f32le",
                "pipe:1",
            ])
            .stdout(Stdio::piped())
            .spawn()
            .ok()?,
    ));
    let mut pipe = child.0.as_mut()?.stdout.take()?;
    let (tx, rx) = mpsc::sync_channel(10);
    std::thread::spawn(move || loop {
        let mut data = [0f32; 1024];
        let bytes = bytemuck::cast_slice_mut(&mut data);
        let mut n = 0;
        while n < bytes.len() {
            match pipe.read(&mut bytes[n..]) {
                Ok(0) | Err(_) => break,
                Ok(read) => n += read,
            }
        }
        if n == 0 || tx.send((data, n / 4)).is_err() || n < 4096 {
            break;
        }
    });
    let stream = match config.sample_format() {
        cpal::SampleFormat::F32 => stream::<f32>(&device, &config.config(), rx, clock),
        cpal::SampleFormat::I16 => stream::<i16>(&device, &config.config(), rx, clock),
        cpal::SampleFormat::U16 => stream::<u16>(&device, &config.config(), rx, clock),
        cpal::SampleFormat::I32 => stream::<i32>(&device, &config.config(), rx, clock),
        _ => None,
    }?;
    stream.play().ok()?;
    while !clock.cancelled.load(Acquire) {
        std::thread::park();
    }
    // Stop the decoder before CPAL closes the device, which may block.
    drop(child);
    Some(())
}
type AudioRx = Receiver<([f32; 1024], usize)>;
fn stream<T: cpal::SizedSample + cpal::FromSample<f32>>(
    device: &cpal::Device,
    config: &cpal::StreamConfig,
    rx: AudioRx,
    clock: &Arc<Clock>,
) -> Option<cpal::Stream> {
    let clock = clock.clone();
    // Keep decoding and device timing in benchmark runs, but never play
    // the fixture tone through the user's speakers or headphones.
    let silent =
        cfg!(test) || (cfg!(feature = "e2e") && std::env::var_os("VIDCORD_BENCH_DIR").is_some());
    let mut packet = ([0.; 1024], 0);
    let mut index = 0;
    let mut played = 0u64;
    let samples_per_sec = config.sample_rate.0 as f64 * config.channels as f64;
    device
        .build_output_stream(
            config,
            move |out: &mut [T], info| {
                let Some(origin) = clock
                    .origin
                    .get()
                    .filter(|_| !clock.cancelled.load(Acquire))
                else {
                    out.fill(T::EQUILIBRIUM);
                    return;
                };
                let initial = played;
                let mut remaining = out;
                while !remaining.is_empty() {
                    if index == packet.1 {
                        let Ok(next) = rx.try_recv() else {
                            remaining.fill(T::EQUILIBRIUM);
                            break;
                        };
                        packet = next;
                        index = 0;
                    }
                    let count = remaining.len().min(packet.1 - index);
                    let (chunk, rest) = remaining.split_at_mut(count);
                    for (dst, &src) in chunk.iter_mut().zip(&packet.0[index..index + count]) {
                        *dst = if silent {
                            T::EQUILIBRIUM
                        } else {
                            T::from_sample(src)
                        };
                    }
                    remaining = rest;
                    index += count;
                    played += count as u64;
                }
                if played != initial {
                    let stamp = info.timestamp();
                    let latency = stamp
                        .playback
                        .duration_since(&stamp.callback)
                        .unwrap_or_default();
                    let offset = initial as f64 / samples_per_sec
                        - origin.elapsed().as_secs_f64()
                        - latency.as_secs_f64();
                    clock.offset_us.store((offset * 1e6) as i64, Release);
                    clock.waiting.store(false, Release);
                }
            },
            |_| {},
            None,
        )
        .ok()
}

#[test]
fn cancel_wakes_only_the_owned_audio_thread() {
    let clip = Clip::new("unused".into(), serde_json::json!({"duration":1.0}).into());
    let clock = Clock::new(&clip, 0., None);
    let other = Clock::new(&clip, 0., None);
    let (done, finished) = mpsc::channel();
    let worker = std::thread::spawn(move || {
        std::thread::park();
        let _ = done.send(());
    });
    clock.owner.set(worker.thread().clone()).unwrap();
    clock.cancel();
    // A lost wake must fail the test without leaking the parked worker.
    let woke = finished.recv_timeout(Duration::from_secs(2)).is_ok();
    worker.thread().unpark();
    worker.join().unwrap();
    assert!(woke);
    assert!(!clock.wait(0.));
    assert!(other.wait(0.));
}
