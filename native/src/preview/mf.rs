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
// On a cold CLI launch the first hardware frame can lag behind probing.
// Decode one bounded NV12 hint in parallel. The probe must confirm geometry
// and color before presentation. The hardware frame still owns exact state.
struct PosterSpec {
    width: usize,
    height: usize,
    size: [usize; 2],
    tagged: bool,
    frames: FrameSender,
}
pub(super) struct Poster {
    decoder: Decoder,
    params: mpsc::Sender<PosterSpec>,
}

impl Poster {
    fn start(ctx: &Context, path: &std::path::Path, matrix: Receiver<bool>) -> Self {
        let mut cmd = raw_command("ffmpeg");
        cmd.args(["-nostdin", "-threads", "1", "-max_pixels", "8294400", "-i"])
            .arg(path)
            .args([
                "-map",
                "0:V:0",
                "-an",
                "-sn",
                "-frames:v",
                "1",
                "-filter_threads",
                "1",
                "-threads",
                "1",
                "-pix_fmt",
                "nv12",
                "-f",
                "rawvideo",
                "pipe:1",
            ]);
        let (params, rx) = mpsc::channel::<PosterSpec>();
        let decoder = launch(ctx, cmd, move |pipe, _, _| {
            let mut bytes = Vec::with_capacity(1920 * 1080 * 3 / 2 + 1);
            if pipe
                .take(3840 * 2160 * 3 / 2 + 1)
                .read_to_end(&mut bytes)
                .is_err()
            {
                return;
            }
            let Ok(PosterSpec {
                width,
                height,
                size,
                tagged,
                frames,
            }) = rx.recv()
            else {
                return;
            };
            if bytes.len() != width * height * 3 / 2 {
                return;
            }
            // Media Foundation can negotiate a different matrix from the
            // container tag. Wait off-thread for its decision on tagged input.
            let hd = if tagged {
                let Ok(hd) = matrix.recv_timeout(Duration::from_millis(500)) else {
                    return;
                };
                hd
            } else {
                false
            };
            let columns = sample_columns(width, size[0]);
            let mut pixels = vec![egui::Color32::TRANSPARENT; size[0] * size[1]];
            sample_nv12(
                &bytes,
                width,
                height,
                height,
                size,
                &columns,
                &mut pixels,
                Reader::color(hd, false),
            );
            let _ = frames.send((0., ColorImage::new(size, pixels)));
        });
        Self { params, decoder }
    }
    pub(super) fn accept(self, c: &Clip) -> Option<(Decoder, Receiver<(f64, ColorImage)>)> {
        let w = c.data["width"].as_u64()? as usize;
        let h = c.data["height"].as_u64()? as usize;
        if c.data["codec"] != "h264"
            || c.data["pix_fmt"] != "yuv420p"
            || c.data["tone_map_preview"] == true
            || matches!(
                c.data["color_transfer"].as_str(),
                Some("smpte2084" | "arib-std-b67")
            )
            || c.data["color_range"] == "pc"
            || c.data["start_time"].as_f64() != Some(0.)
            || w == 0
            || h == 0
            || w > 3840
            || h > 2160
            || (w | h) & 1 != 0
            || c.dimensions() != (w as f64, h as f64)
        {
            return None;
        }
        let (tx, rx) = mpsc::sync_channel(1);
        self.params
            .send(PosterSpec {
                width: w,
                height: h,
                size: preview_size(c),
                tagged: !c.data["color_space"].is_null(),
                frames: tx,
            })
            .ok()?;
        Some((self.decoder, rx))
    }
}

fn sample_columns(width: usize, w: usize) -> Vec<usize> {
    (0..w).map(|x| (2 * x + 1) * width / (2 * w)).collect()
}

struct Runtime {
    radeon: bool,
}
impl Drop for Runtime {
    fn drop(&mut self) {
        // SAFETY: balanced on the thread that initialized both runtimes.
        unsafe {
            let _ = MFShutdown();
            CoUninitialize();
        }
    }
}
struct Readback {
    context: ID3D11DeviceContext,
    stage: ID3D11Texture2D,
    mapped: D3D11_MAPPED_SUBRESOURCE,
    rows: usize,
}
impl Drop for Readback {
    fn drop(&mut self) {
        // SAFETY: constructed only after a successful Map of subresource zero.
        unsafe { self.context.Unmap(&self.stage, 0) }
    }
}
struct Reader {
    exact: Option<exact::Frames>,
    coverage: exact::Coverage,
    scan_left: Duration,
    opening: Option<(u32, i64, Option<IMFSample>)>,
    source: IMFSourceReader,
    staging: Option<ID3D11Texture2D>,
    pixels: Vec<u8>,
    columns: Vec<usize>,
    rows: usize,
    width: usize,
    stride: usize,
    offset: Option<i64>,
    cursor: Option<f64>,
    fresh: bool,
    resume: bool,
    height: usize,
    size: [usize; 2],
    hd: bool,
    full: bool,
    attrs: IMFAttributes,
    runtime: std::rc::Rc<Runtime>,
}
impl Reader {
    fn open(path: &std::path::Path, size: [usize; 2]) -> Result<Self> {
        let (attrs, runtime) = Self::device()?;
        Self::with_device(path, size, attrs, runtime)
    }
    fn device() -> Result<(IMFAttributes, std::rc::Rc<Runtime>)> {
        // SAFETY: all out arguments point to initialized locals, COM references
        // are retained by the reader. No interface escapes this worker thread.
        unsafe {
            CoInitializeEx(None, COINIT_MULTITHREADED).ok()?;
            if let Err(e) = MFStartup(MF_VERSION, MFSTARTUP_FULL) {
                CoUninitialize();
                return Err(e);
            }
            let mut runtime = Runtime { radeon: false };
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
            // Use the adapter that actually owns the decoder on hybrid systems.
            use windows::Win32::Graphics::Dxgi::IDXGIDevice;
            runtime.radeon = dev
                .cast::<IDXGIDevice>()
                .and_then(|dx| dx.GetAdapter())
                .and_then(|a| a.GetDesc())
                .is_ok_and(|desc| desc.VendorId == 0x1002);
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

            Ok((attrs, std::rc::Rc::new(runtime)))
        }
    }
    fn with_device(
        path: &std::path::Path,
        size: [usize; 2],
        attrs: IMFAttributes,
        runtime: std::rc::Rc<Runtime>,
    ) -> Result<Self> {
        // SAFETY: all readers use the same device manager on its owning COM thread.
        unsafe {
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
                opening: None,
                source,
                staging: None,
                pixels: vec![],
                columns: vec![],
                rows: height,
                width,
                stride: width,
                offset: None,
                cursor: None,
                fresh: true,
                resume: false,
                height,
                size,
                hd,
                full: fmt.GetUINT32(&MF_MT_VIDEO_NOMINAL_RANGE).ok()
                    == Some(MFNominalRange_0_255.0 as u32),
                attrs,
                runtime,
            })
        }
    }
    fn resize(&mut self, size: [usize; 2]) {
        self.size = size;
        let [w, _] = size;
        if self.columns.len() != w {
            self.columns = sample_columns(self.width, w);
        }
    }
    fn read_sample(&self) -> Result<(u32, i64, Option<IMFSample>)> {
        let (mut flags, mut stamp, mut sample) = (0, 0, None);
        // SAFETY: synchronous read on the owning thread into local out parameters.
        unsafe {
            self.source.ReadSample(
                VIDEO,
                0,
                None,
                Some(&mut flags),
                Some(&mut stamp),
                Some(&mut sample),
            )?;
        }
        Ok((flags, stamp, sample))
    }

    fn stream(&mut self, job: &Job, current: &AtomicU64, ctx: &Context) -> Result<()> {
        // Some drivers omit the nominal range. Refuse a limited-range
        // conversion of explicitly full-range input and use the software fallback.
        if job.full_range && !self.full {
            return Err(windows::Win32::Foundation::E_FAIL.into());
        }
        self.resize(job.size);
        let mut scan = None;
        if job.clock.is_none() {
            if let Some(image) = self.lookup(job.t, job.size) {
                let _ = job.frames.try_send((job.t, image));
                super::frame_ready(ctx);
                // A hit leaves the native reader at its previous cursor. Resume
                // an interrupted scan there only when the user has stopped moving.
                if let (Some(tx), Some(_)) = (&job.index, self.cursor) {
                    if !idle_for_scan(current, job.id, false) {
                        return Ok(());
                    }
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
            // A new source reader already starts at zero. Do not flush
            // the first decode, but still seek on replay or after EOF.
            let at_start = std::mem::take(&mut self.fresh) && job.t == 0.;
            if scan.is_none()
                && !at_start
                && !self.cursor.is_some_and(|pos| {
                    job.t > pos + 0.00001 && (self.resume || job.t - pos <= 0.45)
                })
            {
                self.opening = None;
                self.cursor = None;
                self.source
                    .SetCurrentPosition(&GUID::zeroed(), &((job.t * SECOND) as i64).into())?;
            }
            let mut last = -1.;
            let mut first_pts = None;
            let mut queue: VecDeque<(i64, i64, IMFSample)> = VecDeque::new();
            let mut prior = self.cursor.map(|t| (t * SECOND).round() as i64);
            let mut last_hint = f64::NEG_INFINITY;
            while current.load(Ordering::Acquire) == job.id {
                let (flags, stamp, sample) = match self.opening.take() {
                    Some(sample) => sample,
                    None => self.read_sample()?,
                };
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
                let cache_previous = previous.filter(|_| {
                    job.clock.is_none()
                        && self.exact.as_ref().is_some_and(|c| {
                            (!c.rolling() || t >= job.t - 0.5)
                                && c.yuv.len() == self.size[0] * self.size[1] * 3
                                && c.needs(pts)
                        })
                });
                if let Some(prev) = cache_previous {
                    queue.push_back((prev, pts, sample.clone()));
                    if queue.len() > 3 {
                        let (before, stamp, frame) = queue.pop_front().unwrap();
                        let time = stamp as f64 / SECOND;
                        let due = scan.is_some() && time - last >= 0.25 - 0.00001;
                        let thumb = self.store_sample(before, stamp, frame, due)?;
                        if let (Some((_, tx)), Some(img)) = (scan, thumb) {
                            if tx.try_send((time, img)).is_err() {
                                break;
                            }
                            last = time;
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
                    || job.clock.as_ref().is_some_and(|clock| {
                        if !clock.high_rate {
                            return false;
                        }
                        let first = *first_pts.get_or_insert(t);
                        let interval = |pts: f64| ((pts - first + 0.0005) * 60.).floor();
                        interval(t) <= interval(last)
                    })
                {
                    continue;
                }
                if job.clock.is_some() && t >= job.end {
                    break;
                }
                // A preroll hint can also be an exact history entry. Sample
                // the GPU surface once, then color the same YUV for display.
                let img = if early && cache_previous.is_some() {
                    let (before, stamp, frame) = queue.pop_back().unwrap();
                    self.store_sample(before, stamp, frame, false)?;
                    Self::index_image(
                        &self.exact.as_ref().unwrap().yuv,
                        self.size,
                        self.hd,
                        self.full,
                    )
                } else {
                    let buffer = sample.GetBufferByIndex(0)?;
                    buffer.cast::<IMFDXGIBuffer>()?;
                    self.image(&buffer)?
                };
                if early {
                    last_hint = t;
                    if job
                        .hint
                        .as_ref()
                        .is_some_and(|tx| tx.try_send((t, img)).is_ok())
                    {
                        super::frame_ready(ctx);
                    }
                    continue;
                }
                if current.load(Ordering::Acquire) != job.id {
                    break;
                }
                if let Some(clock) = &job.clock {
                    if !clock.present(t, img) {
                        break;
                    }
                } else if job.frames.send((job.t, img)).is_err() {
                    break;
                }
                super::frame_ready(ctx);
                // A backward nudge often arrives before the idle timer fires.
                // Retain the final preroll samples before another request can
                // discard them. The target itself is already in the UI cache.
                if scan.is_none() && job.clock.is_none() {
                    for (prev, stamp, frame) in queue.drain(..) {
                        if stamp < pts {
                            self.store_sample(prev, stamp, frame, false)?;
                        }
                    }
                }
                if let Some(tx) = &job.index {
                    // First frame is already delivered. Only scan on idle, using
                    // the same reader. Any foreground request wakes and cancels us.
                    if self.exact.is_none() {
                        self.exact = exact::Frames::new(job.size, self.coverage.clone());
                    }
                    if !idle_for_scan(current, job.id, at_start) {
                        return Ok(());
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
                    self.store_sample(prev, stamp, frame, false)?;
                }
            }
        }
        Ok(())
    }
    fn lookup(&mut self, t: f64, size: [usize; 2]) -> Option<ColorImage> {
        let yuv = self.exact.as_mut()?.get(t, size)?;
        Some(Self::index_image(yuv, size, self.hd, self.full))
    }
    fn index_image(yuv: &[u8], size: [usize; 2], hd: bool, full: bool) -> ColorImage {
        let color = Self::color(hd, full);
        ColorImage::new(
            size,
            yuv.as_chunks::<3>().0.iter().map(|&px| color(px)).collect(),
        )
    }
    fn store_sample(
        &mut self,
        previous: i64,
        pts: i64,
        sample: IMFSample,
        thumbnail: bool,
    ) -> Result<Option<ColorImage>> {
        // SAFETY: A decoded sample on the owning Media Foundation thread.
        let buffer = unsafe { sample.GetBufferByIndex(0)? };
        buffer.cast::<IMFDXGIBuffer>()?;
        let Some(cache) = &mut self.exact else {
            return Ok(None);
        };
        if cache.yuv.len() != self.size[0] * self.size[1] * 3 {
            return Ok(None);
        }
        // Reads and writes run on this same worker. Reuse the read buffer
        // for sampling instead of allocating one YUV frame per index entry.
        let mut data = std::mem::take(&mut cache.yuv);
        let result = self.map(&buffer, |reader, pixels, stride, rows| {
            reader.sample_into(pixels, stride, rows, data.as_chunks_mut::<3>().0, |px| px);
        });
        let cache = self.exact.as_mut().unwrap();
        cache.yuv = data;
        result?;
        cache.put(previous, pts);
        // Match Preview::thumbnail's sampling grid without reading back the
        // cache file or converting pixels that the thumbnail discards.
        Ok(thumbnail.then(|| Self::index_thumbnail(&cache.yuv, self.size, self.hd, self.full)))
    }
    fn index_thumbnail(data: &[u8], [w, h]: [usize; 2], hd: bool, full: bool) -> ColorImage {
        let color = Self::color(hd, full);
        let mut pixels = Vec::with_capacity(w.div_ceil(3) * h.div_ceil(3));
        for row in data.as_chunks::<3>().0.chunks_exact(w).step_by(3) {
            pixels.extend(row.iter().step_by(3).map(|&px| color(px)));
        }
        ColorImage::new([w.div_ceil(3), h.div_ceil(3)], pixels)
    }
    fn image(&mut self, buffer: &IMFMediaBuffer) -> Result<ColorImage> {
        self.map(buffer, |reader, pixels, stride, rows| {
            ColorImage::new(reader.size, {
                let mut out = vec![egui::Color32::TRANSPARENT; reader.size[0] * reader.size[1]];
                reader.sample_into(
                    pixels,
                    stride,
                    rows,
                    &mut out,
                    Self::color(reader.hd, reader.full),
                );
                out
            })
        })
    }
    // One reusable staging surface across all cursors. Lock2D on every decoder
    // surface can retain a full-resolution CPU copy for each slot in every pool.
    fn readback(&mut self, buffer: &IMFMediaBuffer) -> Option<Readback> {
        use windows::Win32::Graphics::Dxgi::Common::DXGI_FORMAT_NV12;
        let dx = buffer.cast::<IMFDXGIBuffer>().ok()?;
        // SAFETY: GetResource returns an owned reference to the requested interface.
        unsafe {
            let mut ptr = std::ptr::null_mut();
            dx.GetResource(&ID3D11Texture2D::IID, &mut ptr).ok()?;
            if ptr.is_null() {
                return None;
            }
            let tex = ID3D11Texture2D::from_raw(ptr);
            let device = tex.GetDevice().ok()?;
            let context = device.GetImmediateContext().ok()?;
            let mut desc = D3D11_TEXTURE2D_DESC::default();
            tex.GetDesc(&mut desc);
            let sub = dx.GetSubresourceIndex().ok()?;
            if desc.Format != DXGI_FORMAT_NV12
                || desc.MipLevels != 1
                || sub >= desc.ArraySize
                || desc.SampleDesc.Count != 1
                || !(self.width..=self.width + 128).contains(&(desc.Width as usize))
                || !(self.height..=self.height + 128).contains(&(desc.Height as usize))
            {
                return None;
            }
            if self.staging.as_ref().is_none_or(|old| {
                let mut prev = D3D11_TEXTURE2D_DESC::default();
                old.GetDesc(&mut prev);
                prev.Width != desc.Width
                    || prev.Height != desc.Height
                    || old.GetDevice().ok().as_ref() != Some(&device)
            }) {
                desc.ArraySize = 1;
                desc.Usage = D3D11_USAGE_STAGING;
                desc.CPUAccessFlags = D3D11_CPU_ACCESS_READ.0 as u32;
                desc.BindFlags = 0;
                desc.MiscFlags = 0;
                let mut stage = None;
                device.CreateTexture2D(&desc, None, Some(&mut stage)).ok()?;
                self.staging = stage;
            }
            let stage = self.staging.as_ref()?.clone();
            context.CopySubresourceRegion(&stage, 0, 0, 0, 0, &tex, sub, None);
            let mut mapped = D3D11_MAPPED_SUBRESOURCE::default();
            context
                .Map(&stage, 0, D3D11_MAP_READ, 0, Some(&mut mapped))
                .ok()?;
            Some(Readback {
                context,
                stage,
                mapped,
                rows: desc.Height as usize,
            })
        }
    }
    fn map<T>(
        &mut self,
        buffer: &IMFMediaBuffer,
        convert: impl FnOnce(&Self, &[u8], usize, usize) -> T,
    ) -> Result<T> {
        if let Some(surface) = self.readback(buffer) {
            let stride = surface.mapped.RowPitch as usize;
            let rows = surface.rows;
            if !surface.mapped.pData.is_null()
                && (self.width..=16384).contains(&stride)
                && rows.is_multiple_of(2)
            {
                // SAFETY: NV12 has rows of Y followed by rows/2 of interleaved
                // UV at the same pitch. The guard remains live through conversion.
                let pixels = unsafe {
                    std::slice::from_raw_parts(surface.mapped.pData.cast(), rows * stride * 3 / 2)
                };
                return Ok(convert(self, pixels, stride, rows));
            }
        }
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
                    return Ok(convert(
                        self,
                        unsafe { std::slice::from_raw_parts(top, len) },
                        self.stride,
                        self.rows,
                    ));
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
        Ok(convert(self, &self.pixels, self.stride, self.rows))
    }
    fn color(hd: bool, full: bool) -> impl Fn([u8; 3]) -> egui::Color32 {
        let (rv, gu, gv, bu) = match (hd, full) {
            (true, false) => (459, 55, 136, 541),
            (false, false) => (409, 100, 208, 516),
            (true, true) => (403, 48, 120, 475),
            (false, true) => (359, 88, 183, 454),
        };
        move |[y, u, v]| {
            let byte = |v: i32| (v >> 8).clamp(0, 255) as u8;
            let l = if full {
                256 * y as i32
            } else {
                298 * (y as i32 - 16)
            } + 128;
            let u = u as i32 - 128;
            let v = v as i32 - 128;
            egui::Color32::from_rgb(
                byte(l + rv * v),
                byte(l - gu * u - gv * v),
                byte(l + bu * u),
            )
        }
    }
    fn sample_into<T>(
        &self,
        pixels: &[u8],
        stride: usize,
        rows: usize,
        out: &mut [T],
        convert: impl Fn([u8; 3]) -> T,
    ) {
        sample_nv12(
            pixels,
            stride,
            rows,
            self.height,
            self.size,
            &self.columns,
            out,
            convert,
        )
    }
}
#[allow(clippy::too_many_arguments)]
fn sample_nv12<T>(
    pixels: &[u8],
    stride: usize,
    rows: usize,
    height: usize,
    [w, h]: [usize; 2],
    columns: &[usize],
    out: &mut [T],
    convert: impl Fn([u8; 3]) -> T,
) {
    let (y, uv) = pixels.split_at(rows * stride);
    for (row, dst) in out.chunks_exact_mut(w).enumerate() {
        let j = (2 * row + 1) * height / (2 * h);
        let y = &y[j * stride..][..stride];
        let uv = &uv[(j / 2) * stride..][..stride];
        for (px, &i) in dst.iter_mut().zip(columns) {
            let k = i & !1;
            *px = convert([y[i], uv[k], uv[k + 1]]);
        }
    }
}
#[test]
fn nominal_range_preserves_full_range_shadows_and_highlights() {
    for hd in [false, true] {
        let full = Reader::color(hd, true);
        let limited = Reader::color(hd, false);
        for y in [0, 16, 128, 235, 255] {
            assert_eq!(full([y, 128, 128]), egui::Color32::from_gray(y));
        }
        assert_eq!(limited([16, 128, 128]), egui::Color32::BLACK);
        assert_eq!(limited([235, 128, 128]), egui::Color32::WHITE);
    }
}

#[test]
fn index_thumbnails_match_decoded_grid() {
    for size in [[1, 1], [11, 7], [540, 304]] {
        let bytes: Vec<u8> = (0..size[0] * size[1] * 3).map(|n| n as u8).collect();
        for (hd, full) in [(false, false), (true, false), (false, true), (true, true)] {
            let color = Reader::color(hd, full);
            let image = ColorImage::new(
                size,
                bytes
                    .as_chunks::<3>()
                    .0
                    .iter()
                    .map(|&px| color(px))
                    .collect(),
            );
            assert_eq!(Reader::index_image(&bytes, size, hd, full), image);
            assert_eq!(
                Reader::index_thumbnail(&bytes, size, hd, full),
                Preview::thumbnail(&image)
            );
        }
    }
}
// A previous cancel can leave an unpark token behind. Wait until the
// actual idle deadline before resuming disk writes between drag events.
fn idle_for_scan(current: &AtomicU64, id: u64, initial: bool) -> bool {
    // Let startup settle. After a seek, resume within a frame so the
    // decoder can cover nearby positions before the next jump.
    let deadline = Instant::now() + Duration::from_millis(if initial { 100 } else { 12 });
    while current.load(Ordering::Acquire) == id {
        let remaining = deadline.saturating_duration_since(Instant::now());
        if remaining.is_zero() {
            return true;
        }
        std::thread::park_timeout(remaining);
    }
    false
}
#[test]
fn cancelled_scan_cannot_resume_from_a_stale_wake() {
    std::thread::spawn(|| {
        let current = AtomicU64::new(12);
        assert!(!idle_for_scan(&current, 11, false));
        std::thread::current().unpark();
        let start = Instant::now();
        assert!(idle_for_scan(&current, 12, true));
        assert!(start.elapsed() >= Duration::from_millis(100));
    })
    .join()
    .unwrap();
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
    full_range: bool,
    size: [usize; 2],
    id: u64,
    t: f64,
    end: f64,
    clock: Option<Arc<audio::Clock>>,
    hint: Option<FrameSender>,
    frames: mpsc::SyncSender<(f64, ColorImage)>,
}
fn resume_from(keys: &[f64], target: f64, cursor: Option<f64>) -> bool {
    let Some(pos) = cursor else { return false };
    let i = keys.partition_point(|&k| k <= target);
    i > 0 && pos >= keys[i - 1] - 0.00001 && pos + 0.00001 < target
}

// Opening another decoder is expensive, especially at UHD. A cursor near
// a keyframe either saves little preroll or has little usable range left.
fn worth_parking(keys: &[f64], pos: f64, end: f64, conservative: bool) -> bool {
    let i = keys.partition_point(|&k| k <= pos);
    if !conservative {
        return pos > 0.45;
    }
    let margin = 0.65;
    i > 0
        && pos - keys[i - 1] >= margin
        && keys.get(i).copied().unwrap_or(end).min(end) - pos >= margin
}

// Park only decoder state. File, preview geometry and exact cache all belong
// to this single clip. Only one reader ever decodes on the worker thread.
fn select_reader(
    reader: &mut Reader,
    spare: &mut Vec<Reader>,
    keys: &[f64],
    job: &Job,
    path: &std::path::Path,
) {
    reader.resume = false;
    if job.clock.is_some() {
        spare.clear();
        return;
    }
    if keys.is_empty() || reader.coverage.offset(job.t).is_some() {
        return;
    }
    let usable = |r: &Reader| resume_from(keys, job.t, r.cursor);
    if usable(reader) {
        reader.resume = true;
        return;
    }
    // A third concurrent source reader can stall Radeon hardware for
    // seconds. Retain at most one useful spare, as for a UHD source.
    let conservative = reader.runtime.radeon || reader.width * reader.height > 2560 * 1440;
    let max_spares = if conservative { 1 } else { 2 };
    // Lock2D fallback can retain per-surface CPU allocations.
    let mut next = if let Some(i) = spare.iter().position(usable) {
        let mut next = spare.remove(i);
        next.resume = true;
        next
    } else if reader.cursor.is_some_and(|t| {
        worth_parking(keys, t, job.end, conservative) && !resume_from(keys, t, Some(job.t))
    }) && spare.len() < max_spares
        && (spare.len() + 2) * reader.width * reader.height <= 6 * 2560 * 1440
        && reader.staging.is_some()
        && keys.windows(2).any(|k| k[1] - k[0] > 0.75)
    {
        let Ok(next) =
            Reader::with_device(path, job.size, reader.attrs.clone(), reader.runtime.clone())
        else {
            return;
        };
        if (next.width, next.height, next.hd, next.full)
            != (reader.width, reader.height, reader.hd, reader.full)
        {
            return;
        }
        next
    } else {
        return;
    };
    std::mem::swap(&mut reader.staging, &mut next.staging);
    next.offset = reader.offset;
    std::mem::swap(&mut reader.columns, &mut next.columns);
    std::mem::swap(&mut reader.exact, &mut next.exact);
    std::mem::swap(&mut reader.coverage, &mut next.coverage);
    std::mem::swap(&mut reader.scan_left, &mut next.scan_left);
    spare.push(std::mem::replace(reader, next));
}
pub(super) struct Worker {
    tx: mpsc::Sender<Job>,
    pub(super) coverage: exact::Coverage,
    pub(super) thumbnails: Receiver<(f64, ColorImage)>,
    current: Arc<AtomicU64>,
    thread: std::thread::Thread,
}
// Rendezvous only with a ready device. A timeout, unsupported GPU or
// import during startup takes the normal open path without waiting.
pub(super) struct Standby {
    path: mpsc::SyncSender<std::path::PathBuf>,
    worker: Worker,
}
impl Standby {
    pub(super) fn new(ctx: Context) -> Self {
        let (path, rx) = mpsc::sync_channel::<std::path::PathBuf>(0);
        let worker = Worker::spawn(ctx, move || {
            let (attrs, runtime) = Reader::device().ok()?;
            let path = rx.recv_timeout(Duration::from_secs(15)).ok()?;
            let reader = Reader::with_device(&path, [1, 1], attrs, runtime);
            Some((path, reader))
        });
        Self { path, worker }
    }

    pub(super) fn take(self, path: &std::path::Path) -> Option<Worker> {
        self.path.try_send(path.to_owned()).ok()?;
        Some(self.worker)
    }
}

impl Worker {
    pub(super) fn cold(ctx: &Context, path: &std::path::Path) -> (Self, Poster) {
        let (tx, rx) = mpsc::channel();
        let clip = path.to_owned();
        let worker = Self::spawn(ctx.clone(), move || {
            let reader = Reader::open(&clip, [1, 1]);
            if let Ok(r) = &reader {
                let _ = tx.send(r.hd);
            }
            Some((clip, reader))
        });
        (worker, Poster::start(ctx, path, rx))
    }
    pub fn new(ctx: Context, path: std::path::PathBuf) -> Self {
        Self::spawn(ctx, move || {
            let reader = Reader::open(&path, [1, 1]);
            Some((path, reader))
        })
    }

    fn spawn(
        ctx: Context,
        open: impl FnOnce() -> Option<(std::path::PathBuf, Result<Reader>)> + Send + 'static,
    ) -> Self {
        let (tx, rx) = mpsc::channel::<Job>();
        let (index, thumbnails) = mpsc::sync_channel(128);
        let coverage = exact::Coverage::default();
        let shared = coverage.clone();
        let current = Arc::new(AtomicU64::new(0));
        let id = current.clone();
        let thread = std::thread::spawn(move || {
            let Some((path, reader)) = open() else { return };
            if let Ok(mut reader) = reader {
                reader.coverage = shared;
                // While FFprobe is still running, prime the hardware decoder.
                // Keep flags and timestamps intact for the normal stream checks.
                // A nonzero first request drops the surface before seeking.
                if id.load(Ordering::Acquire) == 0 && Arc::strong_count(&id) > 1 {
                    let Ok(sample) = reader.read_sample() else {
                        return;
                    };
                    reader.opening = Some(sample);
                }
                let mut first = true;
                let mut pending_index = true;
                let mut spare = Vec::new();
                let (keys_tx, keys_rx) = mpsc::channel();

                let mut keys = vec![];
                loop {
                    let incoming = if spare.is_empty() {
                        rx.recv().ok()
                    } else {
                        match rx.recv_timeout(Duration::from_millis(900)) {
                            Ok(job) => Some(job),
                            Err(mpsc::RecvTimeoutError::Timeout) => {
                                spare.clear();
                                continue;
                            }
                            Err(_) => None,
                        }
                    };
                    let Some(mut job) = incoming else { break };
                    if job.id != id.load(Ordering::Acquire) {
                        continue;
                    }
                    if first && job.end > 30. {
                        pending_index = false;
                    }
                    if first
                        && job.clock.is_none()
                        && job.end <= 30.
                        && reader.width * reader.height <= 3 * 2560 * 1440
                    {
                        let path = path.clone();
                        let tx = keys_tx.clone();
                        std::thread::spawn(move || {
                            let _ = tx.send(keyframes(&path, "%+31").unwrap_or_default());
                        });
                    }
                    if let Ok(k) = keys_rx.try_recv() {
                        keys = k;
                    }
                    select_reader(&mut reader, &mut spare, &keys, &job, &path);
                    if job.id != id.load(Ordering::Acquire) {
                        first = false;
                        continue;
                    }
                    if job.clock.is_none() && job.end > 30. && job.t > 0. && reader.exact.is_none()
                    {
                        reader.exact =
                            Some(exact::Frames::recent(job.size, reader.coverage.clone()));
                    }
                    if job.clock.is_none()
                        && job.end <= 30.
                        && !reader.exact.as_ref().is_some_and(exact::Frames::rolling)
                        && !reader.scan_left.is_zero()
                        && (pending_index || reader.exact.is_some())
                    {
                        job.index = Some(index.clone());
                    }
                    first = false;
                    let result = reader.stream(&job, &id, &ctx);
                    // An immediate drag can supersede the opening frame before
                    // stream allocates the index. Let the next still try then.
                    if job.index.is_some()
                        && (reader.exact.is_some() || job.id == id.load(Ordering::Acquire))
                    {
                        pending_index = false;
                    }
                    if reader.cursor.is_none() {
                        spare.clear();
                    }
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
        full_range: bool,
    ) -> Receiver<(f64, ColorImage)> {
        let (frames, rx) = mpsc::sync_channel(1);
        let id = self.current.fetch_add(1, Ordering::AcqRel) + 1;
        let _ = self.tx.send(Job {
            full_range,
            index: None,
            size,
            hint,
            id,
            t,
            end,
            clock,
            frames,
        });
        self.thread.unpark();
        rx
    }
}
impl Drop for Worker {
    fn drop(&mut self) {
        self.cancel()
    }
}

#[test]
fn reject_ambiguous_opening_hints_before_delivery() {
    let meta = serde_json::json!({"width":1920,"height":1080,"display_width":1920,"display_height":1080,
        "codec":"h264","pix_fmt":"yuv420p","start_time":0.,"duration":5.});
    for (field, value) in [
        ("width", serde_json::json!(1080)),
        ("display_height", serde_json::json!(1920)),
        ("start_time", serde_json::json!(0.1)),
        ("color_range", serde_json::json!("pc")),
        ("color_transfer", serde_json::json!("smpte2084")),
        ("pix_fmt", serde_json::json!("yuv420p10le")),
        ("codec", serde_json::json!("hevc")),
    ] {
        let mut bad = meta.clone();
        bad[field] = value;
        let clip = Clip::new("unused.mp4".into(), bad.into());
        let (params, rx) = mpsc::channel();
        let poster = Poster {
            decoder: Decoder::default(),
            params,
        };
        assert!(poster.accept(&clip).is_none(), "{field}");
        assert!(rx.try_recv().is_err());
    }
}

#[test]
#[ignore = "Requires a zero-start SDR H.264 VIDCORD_GPU_FIXTURE and hardware decoding"]
fn startup_hint_matches_hardware_pixels() {
    let _media = crate::ffmpeg::media_test_guard();
    let Some(path) = std::env::var_os("VIDCORD_GPU_FIXTURE") else {
        return;
    };
    let path = std::path::PathBuf::from(path);
    let meta =
        ffmpeg::probe_video(&path.to_string_lossy(), ffmpeg::start_probe_generation()).unwrap();
    let clip = Clip::new(path.clone(), meta);
    let ctx = Context::default();
    let (worker, poster) = Worker::cold(&ctx, &path);
    let (_decoder, rx) = poster.accept(&clip).expect("supported startup clip");
    let (_, hint) = rx.recv_timeout(Duration::from_secs(5)).unwrap();

    let frames = worker.request(0., clip.duration, None, preview_size(&clip), None, false);
    let (_, exact) = frames.recv_timeout(Duration::from_secs(5)).unwrap();
    assert_eq!(hint.size, exact.size);
    assert!(
        hint.pixels == exact.pixels,
        "opening pixels differ ({:?} vs {:?})",
        hint.pixels[0],
        exact.pixels[0]
    );
}

#[test]
#[ignore = "Requires a hardware decoder and VIDCORD_GPU_FIXTURE"]
fn hardware_fixture() {
    let _media = crate::ffmpeg::media_test_guard();
    let Some(path) = std::env::var_os("VIDCORD_GPU_FIXTURE") else {
        return;
    };
    let mut reader = Reader::open(std::path::Path::new(&path), [540, 304]).unwrap();
    let meta = ffmpeg::probe_video(
        &std::path::Path::new(&path).to_string_lossy(),
        ffmpeg::start_probe_generation(),
    )
    .unwrap();
    let clip = Clip::new(std::path::PathBuf::from(&path), meta);
    assert_eq!(reader.full, clip.data["color_range"] == "pc");
    reader.opening = Some(reader.read_sample().unwrap());
    for t in [0., 6.72, 17.28, 0.5] {
        let (index, thumbs) = mpsc::sync_channel(4);
        let (frames, rx) = mpsc::sync_channel(1);
        let (hint, interim) = mpsc::sync_channel(1);
        reader
            .stream(
                &Job {
                    full_range: clip.data["color_range"] == "pc",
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
                        full_range: clip.data["color_range"] == "pc",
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
            .args(["-ss", &clip.video_seek(t).to_string(), "-i"])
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
        // Compare the app's actual full-resolution PNG too. This exercises
        // the snapshot command independently of the raw reference pipeline.
        let png = super::snapshot(&clip, t, None, false).unwrap();
        let saved = image::load_from_memory(&png)
            .unwrap()
            .resize_exact(540, 304, image::imageops::FilterType::Nearest)
            .into_rgb8();
        let snapshot_diff = image
            .pixels
            .iter()
            .zip(saved.pixels())
            .map(|(a, b)| {
                a.r().abs_diff(b[0]) as u64
                    + a.g().abs_diff(b[1]) as u64
                    + a.b().abs_diff(b[2]) as u64
            })
            .sum::<u64>() as f64
            / saved.as_raw().len() as f64;
        eprintln!("frame {time}, snapshot difference {snapshot_diff:.2}");
        assert!(
            snapshot_diff < 5.,
            "GPU preview differs from saved PNG at {time} seconds"
        );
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

#[test]
fn park_only_cursors_with_useful_preroll_and_room_ahead() {
    let keys = [0., 2., 4.];
    assert!(!worth_parking(&keys, 2.01, 6., true));
    assert!(!worth_parking(&keys, 3.9, 6., true));
    assert!(!worth_parking(&keys, 5., 5.1, true));
    assert!(worth_parking(&keys, 3., 6., true));
    assert!(!worth_parking(&keys, 3.5, 6., true));
    assert!(worth_parking(&keys, 3.5, 6., false));
    assert!(!worth_parking(&keys, 0.2, 6., false));
}
#[test]
fn only_resume_before_target_within_keyframe_interval() {
    let keys = [0., 4.166667, 8.333333];
    assert!(resume_from(&keys, 7.99, Some(4.1666667)));
    assert!(resume_from(&keys, 4.15, Some(1.2)));
    assert!(!resume_from(&keys, 4.17, Some(4.15)));
    assert!(!resume_from(&keys, 4.17, Some(4.17)));
    assert!(!resume_from(&keys, 4.17, Some(4.18)));
    assert!(!resume_from(&keys, 4.17, None));
    assert!(!resume_from(&[], 4.17, Some(4.)));
}

#[test]
#[ignore = "Requires hardware decoding and a 24s or longer VIDCORD_GPU_FIXTURE"]
fn cold_seeks_match_continuous_decode() {
    let _media = crate::ffmpeg::media_test_guard();
    let Some(path) = std::env::var_os("VIDCORD_GPU_FIXTURE") else {
        return;
    };
    let path = std::path::PathBuf::from(path);
    let meta =
        ffmpeg::probe_video(&path.to_string_lossy(), ffmpeg::start_probe_generation()).unwrap();
    let duration = meta["duration"].as_f64().unwrap();
    let size = [540, 304];
    let ctx = Context::default();
    let worker = Worker::new(ctx.clone(), path.clone());
    let mut received = Vec::new();
    // Bound the continuous reference decode on hour-long captures. Keep the
    // full duration on the worker so long files exercise the rolling cache.
    let span = duration.min(32.);
    for t in std::iter::once(0.)
        .chain((0..20).map(|n| span * (0.03 + ((n * 37 + 38) % 97) as f64 / 105.)))
        .chain((0..20).map(|n| span * 0.72 - n as f64 / 60.))
    {
        worker.cancel();
        let rx = worker.request(t, duration, None, size, None, meta["color_range"] == "pc");
        let (stamp, img) = rx.recv_timeout(Duration::from_secs(8)).unwrap();
        assert_eq!(stamp, t);
        received.push((t, img));
    }
    drop(worker);
    // Force a single forward decode, never seeking or consulting either cache.
    received.sort_by(|a, b| a.0.total_cmp(&b.0));
    let mut reference = Reader::open(&path, size).unwrap();
    reference.resume = true;
    for (t, image) in received {
        let (frames, rx) = mpsc::sync_channel(1);
        reference
            .stream(
                &Job {
                    full_range: meta["color_range"] == "pc",
                    index: None,
                    size,
                    id: 1,
                    t,
                    end: duration,
                    clock: None,
                    hint: None,
                    frames,
                },
                &AtomicU64::new(1),
                &ctx,
            )
            .unwrap();
        let (_, expected) = rx.try_recv().unwrap();
        assert!(image.pixels == expected.pixels, "frame mismatch at {t} s");
    }
}
