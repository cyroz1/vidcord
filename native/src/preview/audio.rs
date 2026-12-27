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
}

impl Clock {
    pub fn new(c: &Clip, t: f64, track: Option<usize>) -> Arc<Self> {
        let clock = Arc::new(Self {
            start: t,
            origin: OnceLock::new(),
            offset_us: 0.into(),
            waiting: track.is_some().into(),
            cancelled: false.into(),
        });
        if let Some(track) = track {
            let clock = clock.clone();
            let path = c.path.clone();
            let duration = c.end - t;
            std::thread::spawn(move || {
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
        std::thread::sleep(Duration::from_millis(12));
    }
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
    let mut packet = ([0.; 1024], 0);
    let mut index = 0;
    let mut played = 0u64;
    let samples_per_sec = config.sample_rate.0 as f64 * config.channels as f64;
    device
        .build_output_stream(
            config,
            move |out: &mut [T], info| {
                out.fill(T::EQUILIBRIUM);
                let Some(origin) = clock.origin.get() else {
                    return;
                };
                if clock.cancelled.load(Acquire) {
                    return;
                }
                let initial = played;
                for dst in out {
                    if index == packet.1 {
                        let Ok(next) = rx.try_recv() else { break };
                        packet = next;
                        index = 0;
                    }
                    *dst = T::from_sample(packet.0[index]);
                    index += 1;
                    played += 1;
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
