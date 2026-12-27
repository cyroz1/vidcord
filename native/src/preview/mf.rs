//! All COM objects live on the decoder thread. The UI only exchanges owned frames.
use super::*;
use std::sync::atomic::{AtomicU64, Ordering};
use windows::{
    core::{Interface, Result, GUID, HSTRING},
    Win32::{
        Graphics::{Direct3D::D3D_DRIVER_TYPE_HARDWARE, Direct3D11::*},
        Media::MediaFoundation::*,
        System::Com::{CoInitializeEx, CoUninitialize, COINIT_MULTITHREADED},
    },
};
const VIDEO: u32 = MF_SOURCE_READER_FIRST_VIDEO_STREAM.0 as u32;
const SECOND: f64 = 10_000_000.;
struct Runtime;
impl Drop for Runtime {
    fn drop(&mut self) {
        // SAFETY: balanced on the thread that initialized both runtimes.
        unsafe {
            let _ = MFShutdown();
            CoUninitialize();
        }
    }
}
struct Reader {
    exact: Option<exact::Frames>,
    coverage: exact::Coverage,
    scan_left: Duration,
    source: IMFSourceReader,
    pixels: Vec<u8>,
    columns: Vec<usize>,
    rows: usize,
    width: usize,
    stride: usize,
    offset: Option<i64>,
    cursor: Option<f64>,
    height: usize,
    size: [usize; 2],
    hd: bool,
    _runtime: Runtime,
}
impl Reader {
    fn open(path: &std::path::Path, size: [usize; 2]) -> Result<Self> {
        // SAFETY: all out arguments point to initialized locals, COM references
        // are retained by the reader. No interface escapes this worker thread.
        unsafe {
            CoInitializeEx(None, COINIT_MULTITHREADED).ok()?;
            if let Err(e) = MFStartup(MF_VERSION, MFSTARTUP_FULL) {
                CoUninitialize();
                return Err(e);
            }
            let runtime = Runtime;
            let mut dev = None;
            D3D11CreateDevice(
                None,
                D3D_DRIVER_TYPE_HARDWARE,
                Default::default(),
                D3D11_CREATE_DEVICE_VIDEO_SUPPORT,
                None,
                D3D11_SDK_VERSION,
                Some(&mut dev),
                None,
                None,
            )?;
            let dev = dev.unwrap();
            let _ = dev
                .cast::<ID3D11Multithread>()?
                .SetMultithreadProtected(true);
            let mut token = 0;
            let mut manager = None;
            MFCreateDXGIDeviceManager(&mut token, &mut manager)?;
            let manager = manager.unwrap();
            manager.ResetDevice(&dev, token)?;
            let mut attrs = None;
            MFCreateAttributes(&mut attrs, 3)?;
            let attrs = attrs.unwrap();
            attrs.SetUnknown(&MF_SOURCE_READER_D3D_MANAGER, &manager)?;
            attrs.SetUINT32(&MF_READWRITE_ENABLE_HARDWARE_TRANSFORMS, 1)?;
            // Reduce decoder buffering after a flush. Older transforms may ignore this.
            let _ = attrs.SetUINT32(&MF_LOW_LATENCY, 1);

            let source = MFCreateSourceReaderFromURL(&HSTRING::from(path), &attrs)?;
            source.SetStreamSelection(MF_SOURCE_READER_ALL_STREAMS.0 as u32, false)?;
            source.SetStreamSelection(VIDEO, true)?;
            let media = MFCreateMediaType()?;
            media.SetGUID(&MF_MT_MAJOR_TYPE, &MFMediaType_Video)?;
            media.SetGUID(&MF_MT_SUBTYPE, &MFVideoFormat_NV12)?;
            source.SetCurrentMediaType(VIDEO, None, &media)?;
            let fmt = source.GetCurrentMediaType(VIDEO)?;
            let wh = fmt.GetUINT64(&MF_MT_FRAME_SIZE)?;
            let (width, height) = ((wh >> 32) as usize, wh as u32 as usize);
            if width == 0
                || height == 0
                || width > 8192
                || height > 8192
                || (width | height) & 1 != 0
                || fmt.GetUINT32(&MF_MT_VIDEO_ROTATION).unwrap_or(0) != 0
            {
                return Err(windows::Win32::Foundation::E_FAIL.into());
            }
            // For an unspecified matrix match the FFmpeg snapshot path (BT.601).
            let hd = fmt.GetUINT32(&MF_MT_YUV_MATRIX).is_ok_and(|v| v == 1);
            Ok(Self {
                exact: None,
                coverage: exact::Coverage::default(),
                scan_left: Duration::from_secs(4),
                source,
                pixels: vec![],
                columns: vec![],
                rows: height,
                width,
                stride: width,
                offset: None,
                cursor: None,
                height,
                size,
                hd,
                _runtime: runtime,
            })
        }
    }
    fn resize(&mut self, size: [usize; 2]) {
        self.size = size;
        let [w, _] = size;
        if self.columns.len() != w {
            self.columns = (0..w).map(|x| (2 * x + 1) * self.width / (2 * w)).collect();
        }
    }
    fn stream(&mut self, job: &Job, current: &AtomicU64, ctx: &Context) -> Result<()> {
        self.resize(job.size);
        let mut scan = None;
        if job.clock.is_none() {
            if let Some(image) = self.lookup(job.t, job.size) {
                let _ = job.frames.try_send((job.t, image));
                ctx.request_repaint();
                // A hit leaves the native reader at its previous cursor. Resume
                // an interrupted scan there only when the user has stopped moving.
                if let (Some(tx), Some(_)) = (&job.index, self.cursor) {
                    std::thread::park_timeout(Duration::from_millis(100));
                    scan = Some((Instant::now() + self.scan_left, tx));
                } else {
                    return Ok(());
                }
            }
        }
        // SAFETY: ReadSample writes only to the supplied out variables. The
        // contiguous copy API checks slice length, including padded DXGI surfaces.
        unsafe {
            // Adjacent drag samples and forward frame steps can reuse the
            // decoded GOP. Backward or distant requests must flush it.
            if scan.is_none()
                && !self
                    .cursor
                    .is_some_and(|pos| job.t > pos + 0.00001 && job.t - pos <= 0.45)
            {
                self.cursor = None;
                self.source
                    .SetCurrentPosition(&GUID::zeroed(), &((job.t * SECOND) as i64).into())?;
            }
            let mut last = -1.;
            let mut queue: VecDeque<(i64, i64, IMFSample)> = VecDeque::new();
            let mut prior = self.cursor.map(|t| (t * SECOND).round() as i64);
            let mut last_hint = f64::NEG_INFINITY;
            while current.load(Ordering::Acquire) == job.id {
                let (mut flags, mut stamp, mut sample) = (0, 0, None);
                self.source.ReadSample(
                    VIDEO,
                    0,
                    None,
                    Some(&mut flags),
                    Some(&mut stamp),
                    Some(&mut sample),
                )?;
                if flags & MF_SOURCE_READERF_ERROR.0 as u32 != 0 {
                    return Err(windows::Win32::Foundation::E_FAIL.into());
                }
                if flags & MF_SOURCE_READERF_ENDOFSTREAM.0 as u32 != 0 {
                    self.cursor = None;
                    break;
                }
                let Some(sample) = sample else { continue };
                if flags & MF_SOURCE_READERF_CURRENTMEDIATYPECHANGED.0 as u32 != 0 {
                    let fmt = self.source.GetCurrentMediaType(VIDEO)?;
                    let wh = fmt.GetUINT64(&MF_MT_FRAME_SIZE)?;
                    let (stride, rows) = ((wh >> 32) as usize, wh as u32 as usize);
                    if fmt.GetGUID(&MF_MT_SUBTYPE)? != MFVideoFormat_NV12
                        || !(self.width..=self.width + 128).contains(&stride)
                        || !(self.height..=self.height + 128).contains(&rows)
                        || (stride | rows) & 1 != 0
                    {
                        return Err(windows::Win32::Foundation::E_FAIL.into());
                    }
                    self.stride = stride;
                    self.rows = rows;
                    queue.clear();
                    prior = None;
                }
                let offset = *self.offset.get_or_insert(
                    if job.t == 0. && (0..=2_000_000).contains(&stamp) {
                        stamp
                    } else {
                        0
                    },
                );
                let pts = stamp.saturating_sub(offset);
                let t = pts as f64 / SECOND;
                let previous = prior.replace(pts);
                self.cursor = Some(t);
                if let Some((deadline, _)) = scan {
                    if t >= job.end || Instant::now() >= deadline {
                        break;
                    }
                }
                // Map older samples while the GPU decodes later frames. Mapping the
                // newest sample on every iteration serializes decode and readback.
                if let Some(prev) = previous.filter(|_| {
                    job.clock.is_none() && self.exact.as_ref().is_some_and(|c| c.needs(pts))
                }) {
                    queue.push_back((prev, pts, sample.clone()));
                    if queue.len() > 3 {
                        let (before, stamp, frame) = queue.pop_front().unwrap();
                        self.store_sample(before, stamp, frame)?;
                        if let Some((_, tx)) = scan {
                            let time = stamp as f64 / SECOND;
                            if time - last >= 0.25 - 0.00001 {
                                if let Some(img) = self.lookup(time, job.size) {
                                    if tx.try_send((time, Preview::thumbnail(&img))).is_err() {
                                        break;
                                    }
                                    last = time;
                                }
                            }
                        }
                    }
                }
                if let Some((_, tx)) = scan {
                    if self.exact.is_none() && t - last >= 0.25 - 0.00001 {
                        let buffer = sample.GetBufferByIndex(0)?;
                        buffer.cast::<IMFDXGIBuffer>()?;
                        if tx
                            .try_send((t, Preview::thumbnail(&self.image(&buffer)?)))
                            .is_err()
                        {
                            break;
                        }
                        last = t;
                    }
                    continue;
                }
                // Surface the first usable random-access sample and refine it as
                // the decoder advances. Limit GPU readbacks to a few per GOP.
                let early = t + 0.00001 < job.t;
                if early && (job.hint.is_none() || !hint_due(job.t, t, last_hint))
                    || t - last < 1. / 60. - 0.00001
                {
                    continue;
                }
                if job.clock.is_some() && t >= job.end {
                    break;
                }
                let buffer = sample.GetBufferByIndex(0)?;
                buffer.cast::<IMFDXGIBuffer>()?;
                let img = self.image(&buffer)?;
                if early {
                    last_hint = t;
                    if job
                        .hint
                        .as_ref()
                        .is_some_and(|tx| tx.try_send((t, img)).is_ok())
                    {
                        ctx.request_repaint();
                    }
                    continue;
                }
                if job.clock.as_ref().is_some_and(|clock| !clock.wait(t)) {
                    break;
                }
                if current.load(Ordering::Acquire) != job.id
                    || job
                        .frames
                        .send((if job.clock.is_some() { t } else { job.t }, img))
                        .is_err()
                {
                    break;
                }
                ctx.request_repaint();
                if let Some(tx) = &job.index {
                    // First frame is already delivered. Only scan on idle, using
                    // the same reader. Any foreground request wakes and cancels us.
                    std::thread::park_timeout(Duration::from_millis(100));
                    if self.exact.is_none() {
                        self.exact = exact::Frames::new(job.size, self.coverage.clone());
                    }
                    scan = Some((Instant::now() + self.scan_left, tx));
                } else if job.clock.is_none() {
                    break;
                }
                last = t;
            }
            if let Some((deadline, _)) = scan {
                self.scan_left = deadline.saturating_duration_since(Instant::now());
            }
            if current.load(Ordering::Acquire) == job.id {
                for (prev, stamp, frame) in queue {
                    self.store_sample(prev, stamp, frame)?;
                }
            }
        }
        Ok(())
    }
    fn lookup(&mut self, t: f64, size: [usize; 2]) -> Option<ColorImage> {
        let yuv = self.exact.as_mut()?.get(t, size)?;
        let color = Self::color(self.hd);
        Some(ColorImage::new(
            size,
            yuv.as_chunks::<3>().0.iter().map(|&px| color(px)).collect(),
        ))
    }
    fn store_sample(&mut self, previous: i64, pts: i64, sample: IMFSample) -> Result<()> {
        // SAFETY: A decoded sample on the owning Media Foundation thread.
        let buffer = unsafe { sample.GetBufferByIndex(0)? };
        buffer.cast::<IMFDXGIBuffer>()?;
        let data = self.map(&buffer, |reader, pixels| reader.sample(pixels, |px| px))?;
        if let Some(cache) = &mut self.exact {
            cache.put(previous, pts, data.as_flattened());
        }
        Ok(())
    }
    fn image(&mut self, buffer: &IMFMediaBuffer) -> Result<ColorImage> {
        self.map(buffer, |reader, pixels| {
            ColorImage::new(reader.size, reader.sample(pixels, Self::color(reader.hd)))
        })
    }
    fn map<T>(
        &mut self,
        buffer: &IMFMediaBuffer,
        convert: impl FnOnce(&Self, &[u8]) -> T,
    ) -> Result<T> {
        let len = self.stride * self.rows * 3 / 2;
        // Some DXGI surfaces can be read in place. Only sample visible NV12
        // bytes. Never read row padding or keep a mapping past Unlock2D.
        if let Ok(plane) = buffer.cast::<IMF2DBuffer2>() {
            let (mut top, mut base, mut pitch, mut bytes) =
                (std::ptr::null_mut(), std::ptr::null_mut(), 0, 0);
            // SAFETY: initialized output slots, and a guard for every successful lock.
            if unsafe {
                plane.Lock2DSize(
                    MF2DBuffer_LockFlags_Read,
                    &mut top,
                    &mut pitch,
                    &mut base,
                    &mut bytes,
                )
            }
            .is_ok()
            {
                struct Mapping(IMF2DBuffer2);
                impl Drop for Mapping {
                    fn drop(&mut self) {
                        // SAFETY: this guard exclusively owns the successful lock.
                        unsafe {
                            let _ = self.0.Unlock2D();
                        }
                    }
                }
                let _mapped = Mapping(plane);
                if !top.is_null()
                    && top == base
                    && pitch as usize == self.stride
                    && bytes as usize == len
                {
                    // SAFETY: a contiguous read-only NV12 mapping of exactly len
                    // bytes. convert returns owned pixels before the guard drops.
                    return Ok(convert(self, unsafe {
                        std::slice::from_raw_parts(top, len)
                    }));
                }
            }
        }
        let plane = buffer.cast::<IMF2DBuffer>()?;
        // SAFETY: the destination is sized for this exact contiguous surface.
        unsafe {
            if plane.GetContiguousLength()? as usize != len {
                return Err(windows::Win32::Foundation::E_FAIL.into());
            }
            self.pixels.resize(len, 0);
            plane.ContiguousCopyTo(&mut self.pixels)?;
        }
        Ok(convert(self, &self.pixels))
    }
    fn color(hd: bool) -> impl Fn([u8; 3]) -> egui::Color32 {
        let (rv, gu, gv, bu) = if hd {
            (459, 55, 136, 541)
        } else {
            (409, 100, 208, 516)
        };
        move |[y, u, v]| {
            let byte = |v: i32| (v >> 8).clamp(0, 255) as u8;
            let l = 298 * (y as i32 - 16) + 128;
            let u = u as i32 - 128;
            let v = v as i32 - 128;
            egui::Color32::from_rgb(
                byte(l + rv * v),
                byte(l - gu * u - gv * v),
                byte(l + bu * u),
            )
        }
    }
    fn sample<T>(&self, pixels: &[u8], convert: impl Fn([u8; 3]) -> T) -> Vec<T> {
        let [w, h] = self.size;
        let (y, uv) = pixels.split_at(self.rows * self.stride);
        let mut out = Vec::with_capacity(w * h);
        for row in 0..h {
            let j = (2 * row + 1) * self.height / (2 * h);
            let y = &y[j * self.stride..][..self.width];
            let uv = &uv[(j / 2) * self.stride..][..self.width];
            for &i in &self.columns {
                let k = i & !1;
                out.push(convert([y[i], uv[k], uv[k + 1]]));
            }
        }
        out
    }
}
fn hint_due(target: f64, t: f64, last: f64) -> bool {
    // Always include a sample within 750 ms, even if the last coarse
    // update landed just outside the window.
    let gap = target - t;
    (0.12..=4.25).contains(&gap) && (t - last >= 0.55 || (gap <= 0.75 && last < target - 0.75))
}
#[test]
fn drag_preroll_limits_readbacks_and_includes_a_nearby_sample() {
    let mut last = f64::NEG_INFINITY;
    let mut count = 0;
    for frame in 0..600 {
        let t = frame as f64 / 60.;
        if hint_due(10., t, last) {
            assert!((0.12..=4.25).contains(&(10. - t)));
            last = t;
            count += 1;
        }
    }
    assert!((2..=9).contains(&count));
    assert!(10. - last <= 0.75);
}
struct Job {
    index: Option<FrameSender>,
    size: [usize; 2],
    id: u64,
    t: f64,
    end: f64,
    clock: Option<Arc<audio::Clock>>,
    hint: Option<FrameSender>,
    frames: mpsc::SyncSender<(f64, ColorImage)>,
}
pub(super) struct Worker {
    tx: mpsc::Sender<Job>,
    pub(super) coverage: exact::Coverage,
    pub(super) thumbnails: Receiver<(f64, ColorImage)>,
    current: Arc<AtomicU64>,
    thread: std::thread::Thread,
}
impl Worker {
    pub fn new(ctx: Context, path: std::path::PathBuf) -> Self {
        let (tx, rx) = mpsc::channel::<Job>();
        let (index, thumbnails) = mpsc::sync_channel(128);
        let coverage = exact::Coverage::default();
        let shared = coverage.clone();
        let current = Arc::new(AtomicU64::new(0));
        let id = current.clone();
        let thread = std::thread::spawn(move || {
            if let Ok(mut reader) = Reader::open(&path, [1, 1]) {
                reader.coverage = shared;
                let mut first = true;
                while let Ok(mut job) = rx.recv() {
                    if job.id != id.load(Ordering::Acquire) {
                        continue;
                    }
                    if job.clock.is_none()
                        && job.end <= 30.
                        && !reader.scan_left.is_zero()
                        && ((first && job.t == 0. && job.hint.is_none()) || reader.exact.is_some())
                    {
                        job.index = Some(index.clone());
                    }
                    first = false;
                    let result = reader.stream(&job, &id, &ctx);
                    drop(job);
                    ctx.request_repaint();
                    if result.is_err() {
                        break;
                    }
                }
            }
            drop(rx);
            ctx.request_repaint();
        })
        .thread()
        .clone();
        Self {
            tx,
            coverage,
            thumbnails,
            current,
            thread,
        }
    }
    pub fn cancel(&self) {
        self.current.fetch_add(1, Ordering::AcqRel);
        self.thread.unpark();
    }
    pub fn request(
        &self,
        t: f64,
        end: f64,
        clock: Option<Arc<audio::Clock>>,
        size: [usize; 2],
        hint: Option<FrameSender>,
    ) -> Receiver<(f64, ColorImage)> {
        let (frames, rx) = mpsc::sync_channel(1);
        let id = self.current.fetch_add(1, Ordering::AcqRel) + 1;
        let _ = self.tx.send(Job {
            index: None,
            size,
            hint,
            id,
            t,
            end,
            clock,
            frames,
        });
        rx
    }
}
impl Drop for Worker {
    fn drop(&mut self) {
        self.cancel()
    }
}

#[test]
#[ignore = "Requires a hardware decoder and VIDCORD_GPU_FIXTURE"]
fn hardware_fixture() {
    let Some(path) = std::env::var_os("VIDCORD_GPU_FIXTURE") else {
        return;
    };
    let mut reader = Reader::open(std::path::Path::new(&path), [540, 304]).unwrap();
    for t in [0., 6.72, 17.28, 0.5] {
        let (index, thumbs) = mpsc::sync_channel(4);
        let (frames, rx) = mpsc::sync_channel(1);
        let (hint, interim) = mpsc::sync_channel(1);
        reader
            .stream(
                &Job {
                    index: (t == 0.).then_some(index),
                    size: [540, 304],
                    hint: Some(hint),
                    id: 1,
                    t,
                    end: 24.,
                    clock: None,
                    frames,
                },
                &AtomicU64::new(1),
                &Context::default(),
            )
            .unwrap();
        let (time, image) = rx.try_recv().unwrap();
        assert_eq!(time, t);
        if t == 0. {
            let thumbnails: Vec<_> = thumbs.try_iter().collect();
            assert_eq!(thumbnails.len(), 4);
            assert!(thumbnails.iter().all(|(_, image)| image.size == [180, 102]));
            assert!(thumbnails.windows(2).all(|w| w[0].0 < w[1].0));
        }
        if let Ok((stamp, _)) = interim.try_recv() {
            assert!((0.12..=4.25).contains(&(t - stamp)));
        }
        if t == 0.5 && reader.exact.is_some() {
            let indexed = reader.lookup(t, [540, 304]).expect("missing indexed frame");
            // Compare with a new seek through the decoder, bypassing both caches.
            reader.exact = None;
            reader.cursor = None;
            let (frames, fresh) = mpsc::sync_channel(1);
            reader
                .stream(
                    &Job {
                        index: None,
                        size: [540, 304],
                        hint: None,
                        id: 2,
                        t,
                        end: 24.,
                        clock: None,
                        frames,
                    },
                    &AtomicU64::new(2),
                    &Context::default(),
                )
                .unwrap();
            let decoded = fresh.try_recv().unwrap().1;
            assert!(indexed.pixels == decoded.pixels);
        }
        let reference = command("ffmpeg")
            .args(["-ss", &t.to_string(), "-i"])
            .arg(&path)
            .args([
                "-map",
                "0:V:0",
                "-frames:v",
                "1",
                "-vf",
                "scale=540:304:flags=neighbor",
                "-pix_fmt",
                "rgb24",
                "-f",
                "rawvideo",
                "pipe:1",
            ])
            .stdout(Stdio::piped())
            .output()
            .unwrap();
        assert!(reference.status.success());
        assert_eq!(reference.stdout.len(), image.pixels.len() * 3);
        let diff = image
            .pixels
            .iter()
            .zip(reference.stdout.as_chunks::<3>().0)
            .map(|(pixel, rgb)| {
                pixel.r().abs_diff(rgb[0]) as u64
                    + pixel.g().abs_diff(rgb[1]) as u64
                    + pixel.b().abs_diff(rgb[2]) as u64
            })
            .sum::<u64>() as f64
            / reference.stdout.len() as f64;
        eprintln!("frame {time}, mean absolute channel difference {diff:.2}");
        assert!(
            diff < 5.,
            "GPU preview differs from FFmpeg at {time} seconds"
        );
    }
}
