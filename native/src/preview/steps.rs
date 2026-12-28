use super::*;

#[derive(Default)]
pub(super) struct Steps {
    times: Vec<f64>,
    pending: Option<Receiver<Vec<f64>>>,
    delta: i32,
}

impl Steps {
    pub fn cancel(&mut self) {
        self.pending = None;
        self.delta = 0;
    }
    pub fn loading(&self) -> bool {
        self.pending.is_some()
    }
    pub fn add(&mut self, ctx: &Context, c: &Clip, at: f64, delta: i32) -> Option<f64> {
        self.delta = self.delta.saturating_add(delta);
        if self.loading() {
            return None;
        }
        // A cached window may be left over from a distant seek. Only a
        // fresh probe can establish that the playhead lies beyond the video.
        if self.times.first().is_some_and(|t| at >= *t - 0.00001)
            && self.times.last().is_some_and(|t| at <= *t + 0.00001)
        {
            if let Some(t) = adjacent(&self.times, at, self.delta) {
                self.delta = 0;
                return Some(t);
            }
        }
        let (tx, rx) = mpsc::channel();
        self.pending = Some(rx);
        let path = c.path.clone();
        let ctx = ctx.clone();
        let start = c.data["start_time"].as_f64().unwrap_or_default();
        std::thread::spawn(move || {
            let result = probe(&path, at, start).unwrap_or_default();
            let _ = tx.send(result);
            ctx.request_repaint();
        });
        None
    }
    pub fn poll(&mut self, c: &Clip, at: f64) -> Option<f64> {
        let rx = self.pending.as_ref()?;
        self.times = match rx.try_recv() {
            Ok(times) => times,
            Err(mpsc::TryRecvError::Empty) => return None,
            Err(_) => vec![],
        };
        self.pending = None;
        let delta = std::mem::take(&mut self.delta);
        adjacent(&self.times, at, delta).or_else(|| {
            if self.times.is_empty() {
                Some(at + delta as f64 / c.fps())
            } else if delta < 0 {
                self.times.first().copied()
            } else {
                self.times.last().copied()
            }
        })
    }
}

fn adjacent(times: &[f64], at: f64, delta: i32) -> Option<f64> {
    if delta == 0 {
        return Some(at);
    }
    let i = if delta > 0 {
        times
            .partition_point(|t| *t <= at + 0.00001)
            .checked_add(delta as usize - 1)?
    } else {
        times
            .partition_point(|t| *t < at - 0.00001)
            .checked_sub(delta.unsigned_abs() as usize)?
    };
    times.get(i).copied()
}

pub(super) fn probe(path: &std::path::Path, at: f64, start: f64) -> Option<Vec<f64>> {
    // Absolute end, since the demuxer can seek to a much earlier keyframe.
    let interval = format!("{:.6}%{:.6}", (at - 3.).max(0.) + start, at + 5. + start);
    let mut cmd = command("ffprobe");
    cmd.args([
        "-select_streams",
        "V:0",
        "-read_intervals",
        &interval,
        "-show_entries",
        "packet=pts_time",
        "-of",
        "csv=p=0",
    ])
    .arg(path);
    let out = crate::gpu::spawn_captured_command(&mut cmd)
        .ok()?
        .wait_for_output_with_limit(Duration::from_secs(3), 1_048_576)
        .ok()??;
    if !out.status.success() {
        return None;
    }
    let mut times = String::from_utf8_lossy(&out.stdout)
        .lines()
        .filter_map(|line| {
            let t = line.split(',').next()?.trim().parse::<f64>().ok()? - start;
            (t.is_finite() && t >= 0.).then_some(t)
        })
        .collect::<Vec<_>>();
    times.sort_unstable_by(f64::total_cmp);
    times.dedup();
    Some(times)
}

#[test]
fn vfr_adjacent_respects_short_frames_and_repeated_keys() {
    let times = [0., 0.04, 0.12, 0.128, 0.29];
    assert_eq!(adjacent(&times, 0.12, 1), Some(0.128));
    assert_eq!(adjacent(&times, 0.128, -2), Some(0.04));
    assert_eq!(adjacent(&times, 0.09, -1), Some(0.04));
    assert_eq!(adjacent(&times, 0.09, 1), Some(0.12));
    assert_eq!(adjacent(&times, 0., -1), None);
    assert_eq!(adjacent(&times, 0.32, -1), Some(0.29));
    assert_eq!(adjacent(&times, 0.32, -2), Some(0.128));
    assert_eq!(adjacent(&times[1..], 0., 1), Some(0.04));
}
