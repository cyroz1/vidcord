// Read only a bounded movie index. Skip mdat (encoded media) entirely.
export async function mp4Tracks(file: File, signal?: AbortSignal) {
  if (!/\.(mp4|mov|m4v)$/i.test(file.name)) return;
  for (let offset = 0, n = 0; n < 64 && offset + 8 <= file.size && !signal?.aborted; n++) {
    const header = new DataView(await file.slice(offset, offset + 16).arrayBuffer());
    const extended = header.getUint32(0) === 1;
    const length = extended ? Number(header.getBigUint64(8)) : header.getUint32(0);
    const start = offset + (extended ? 16 : 8);
    if (offset + length < start || offset + length > file.size) return;
    offset += length;
    if (header.getUint32(4) !== 0x6d6f6f76) continue; // moov
    if (length > 8 * 1024 * 1024) return;
    let view = new DataView(await file.slice(start, offset).arrayBuffer());
    type Box = { start: number; end: number };
    function* boxes(parent: Box, type: string) {
      for (let pos = parent.start; pos + 8 <= parent.end; ) {
        const size = view.getUint32(pos);
        if (size < 8 || pos + size > parent.end) return;
        if (String.fromCharCode(...new Uint8Array(view.buffer, pos + 4, 4)) === type)
          yield { start: pos + 8, end: pos + size };
        pos += size;
      }
    }
    function find(box: Box, ...path: string[]): Box | undefined {
      for (const type of path) {
        const child = boxes(box, type).next().value;
        if (!child) return;
        box = child;
      }
      return box;
    }
    // An empty edit delays the video in movie ticks. The following media
    // edit selects a range in track ticks, often skipping B-frame preroll.
    function timeline(track: Box) {
      const edits = find(track, "edts", "elst");
      if (!edits) return { delay: 0, start: 0, duration: Infinity };
      const header = find(movie, "mvhd");
      if (!header || header.start >= header.end || edits.start + 8 > edits.end) return;
      const scalePos = header.start + (view.getUint8(header.start) === 1 ? 20 : 12);
      if (scalePos + 4 > header.end) return;
      const movieScale = view.getUint32(scalePos);
      const version = view.getUint8(edits.start);
      const count = view.getUint32(edits.start + 4);
      const width = version === 1 ? 8 : 4;
      let pos = edits.start + 8,
        delay = 0;
      // Repeated segments, dwell edits and rate changes need a more complex
      // mapping. Keep average-rate stepping for those files.
      if (!movieScale || version > 1 || count > 2 || pos + count * (2 * width + 4) > edits.end)
        return;
      for (let i = 0; i < count; i++) {
        const length = version ? Number(view.getBigUint64(pos)) : view.getUint32(pos);
        pos += width;
        const start = version ? Number(view.getBigInt64(pos)) : view.getInt32(pos);
        pos += width;
        if (
          !Number.isSafeInteger(length) ||
          !Number.isSafeInteger(start) ||
          view.getInt32(pos) !== 65536
        )
          return;
        pos += 4;
        if (start === -1 && i === 0) delay = length / movieScale;
        else if (start >= 0 && i === count - 1)
          return { delay, start, duration: length ? length / movieScale : Infinity };
        else return;
      }
    }

    function presentationTimes(
      times: Float64Array,
      scale: number,
      edit: ReturnType<typeof timeline>
    ) {
      if (!edit) return;
      let n = 0;
      for (const pts of times.sort()) {
        const t = (pts - edit.start) / scale;
        if (t >= 0 && t < edit.duration) times[n++] = edit.delay + t;
      }
      return n ? times.subarray(0, n) : undefined;
    }

    // Decode time belongs to the video track. Movie duration can include an audio tail.
    function timing(track: Box, count: number) {
      const header = find(track, "mdia", "mdhd");
      const table = find(track, "mdia", "minf", "stbl");
      if (!header || header.start >= header.end || !table) return;
      const version = view.getUint8(header.start);
      const offset = header.start + (version === 1 ? 20 : 12);
      if (version > 1 || offset + 4 > header.end) return;
      const scale = view.getUint32(offset);
      if (!scale) return;
      const times = count <= 250000 ? new Float64Array(count) : undefined;
      let ticks = 0;
      function runs(box: Box | undefined, composition: boolean) {
        if (!box || box.start + 8 > box.end) return false;
        const entries = view.getUint32(box.start + 4);
        if (box.start + 8 + 8 * entries > box.end) return false;
        let sample = 0;
        for (let j = 0; j < entries; j++) {
          const pos = box.start + 8 + j * 8;
          const n = view.getUint32(pos);
          const value =
            composition && view.getUint8(box.start) === 1
              ? view.getInt32(pos + 4)
              : view.getUint32(pos + 4);
          if (!n || sample + n > count) return false;
          if (times)
            for (let k = 0; k < n; k++) {
              if (composition) times[sample + k] += value;
              else times[sample + k] = ticks + k * value;
            }
          if (!composition) ticks += n * value;
          sample += n;
        }
        return sample === count;
      }
      if (!runs(find(table, "stts"), false) || !ticks || !Number.isSafeInteger(ticks)) return;
      const frameRate = (count * scale) / ticks;
      const offsets = find(table, "ctts");
      if (!times || (offsets && !runs(offsets, true))) return { frameRate };
      const frames = presentationTimes(times, scale, timeline(track));
      const variable = frames?.some((t, i) => Math.abs(t - i / frameRate) > 0.00001);
      return { frameRate, frameTimes: variable ? frames : undefined };
    }
    // Fragmented MP4 keeps sample sizes and durations in moof, not stsz.
    // Limit both metadata reads and work for compressed default-size runs.
    async function fragments(movie: Box, extensions: Box) {
      let edit: ReturnType<typeof timeline>;
      const tracks = new Map<
        number,
        { audio: boolean; scale: number; duration: number; size: number; bytes: number }
      >();
      for (const track of boxes(movie, "trak")) {
        const tk = find(track, "tkhd"),
          md = find(track, "mdia", "mdhd"),
          h = find(track, "mdia", "hdlr");
        if (!tk || !md || !h || h.start + 12 > h.end || tracks.size >= 65) return;
        const idPos = tk.start + (view.getUint8(tk.start) === 1 ? 20 : 12);
        const scalePos = md.start + (view.getUint8(md.start) === 1 ? 20 : 12);
        if (idPos + 4 > tk.end || scalePos + 4 > md.end) return;
        const id = view.getUint32(idPos),
          scale = view.getUint32(scalePos),
          kind = view.getUint32(h.start + 8);
        if (!scale || tracks.has(id) || ![0x736f756e, 0x76696465].includes(kind)) return;
        if (kind === 0x76696465) edit = timeline(track);
        tracks.set(id, { audio: kind === 0x736f756e, scale, duration: 0, size: 0, bytes: 0 });
      }
      const video = [...tracks.values()].filter((t) => !t.audio);
      if (video.length !== 1) return;
      for (const defaults of boxes(extensions, "trex")) {
        if (defaults.start + 20 > defaults.end) return;
        const track = tracks.get(view.getUint32(defaults.start + 4));
        if (!track) return;
        track.duration = view.getUint32(defaults.start + 12);
        track.size = view.getUint32(defaults.start + 16);
      }
      let budget = 8 * 1024 * 1024 - length,
        nextDts = 0,
        ticks = 0,
        samples = 0;
      const pts: number[] = [];
      for (let n = 0; offset + 8 <= file.size && n < 512; n++) {
        signal?.throwIfAborted();
        const head = new DataView(await file.slice(offset, offset + 16).arrayBuffer());
        const extended = head.getUint32(0) === 1;
        const size = extended ? Number(head.getBigUint64(8)) : head.getUint32(0);
        const start = offset + (extended ? 16 : 8);
        if (offset + size < start || offset + size > file.size) return;
        offset += size;
        if (head.getUint32(4) !== 0x6d6f6f66) continue;
        budget -= size;
        if (budget < 0) return;
        view = new DataView(await file.slice(start, offset).arrayBuffer());
        for (const traf of boxes({ start: 0, end: view.byteLength }, "traf")) {
          const tf = find(traf, "tfhd");
          if (!tf || tf.start + 8 > tf.end) return;
          const flags = view.getUint32(tf.start);
          const track = tracks.get(view.getUint32(tf.start + 4));
          if (!track) return;
          let pos = tf.start + 8 + (flags & 1 ? 8 : 0) + (flags & 2 ? 4 : 0);
          const duration = flags & 8 ? view.getUint32(pos) : track.duration;
          if (flags & 8) pos += 4;
          const bytes = flags & 16 ? view.getUint32(pos) : track.size;
          if (pos + (flags & 16 ? 4 : 0) > tf.end) return;
          const base = find(traf, "tfdt");
          let dts = nextDts;
          if (!track.audio && base) {
            const long = view.getUint8(base.start) === 1;
            if (base.start + (long ? 12 : 8) > base.end) return;
            dts = long ? Number(view.getBigUint64(base.start + 4)) : view.getUint32(base.start + 4);
          }
          for (const run of boxes(traf, "trun")) {
            if (run.start + 8 > run.end) return;
            const f = view.getUint32(run.start),
              count = view.getUint32(run.start + 4);
            samples += count;
            if (samples > 1000000) return;
            let cursor = run.start + 8 + (f & 1 ? 4 : 0) + (f & 4 ? 4 : 0);
            const stride = 4 * [256, 512, 1024, 2048].filter((bit) => f & bit).length;
            if (cursor + stride * count > run.end) return;
            for (let k = 0; k < count; k++) {
              const delta = f & 256 ? view.getUint32(cursor) : duration;
              const size = f & 512 ? view.getUint32(cursor + (f & 256 ? 4 : 0)) : bytes;
              cursor += stride;
              if (!size || !delta) return;
              track.bytes += size;
              if (track.bytes > file.size) return;
              if (track.audio) continue;
              const shift =
                f & 2048
                  ? f >>> 24 === 1
                    ? view.getInt32(cursor - 4)
                    : view.getUint32(cursor - 4)
                  : 0;
              pts.push(dts + shift);
              if (pts.length > 250000) return;
              dts += delta;
              nextDts = dts;
              ticks += delta;
            }
          }
        }
      }
      if (offset !== file.size || !pts.length || !ticks) return;
      const scale = video[0].scale;
      return {
        frames: pts.length,
        frameRate: (pts.length * scale) / ticks,
        frameTimes: presentationTimes(Float64Array.from(pts), scale, edit),
        sizes: [...tracks.values()].filter((t) => t.audio).map((t) => t.bytes),
      };
    }
    const movie = { start: 0, end: view.byteLength };
    const extensions = find(movie, "mvex");
    if (extensions) {
      const first = find(movie, "trak", "mdia", "minf", "stbl", "stsz");
      if (first && first.start + 12 <= first.end && !view.getUint32(first.start + 8))
        return fragments(movie, extensions);
    }
    let video: ReturnType<typeof timing>;
    const sizes: number[] = [];
    let frames = 0;
    for (const track of boxes({ start: 0, end: view.byteLength }, "trak")) {
      const handler = find(track, "mdia", "hdlr");
      if (!handler || handler.start + 12 > handler.end) return;
      const kind = view.getUint32(handler.start + 8);
      const table = find(track, "mdia", "minf", "stbl", "stsz");
      if (!table || table.start + 12 > table.end) return;
      const count = view.getUint32(table.start + 8);
      if (!count) return; // fragmented MP4
      if (kind === 0x76696465 && !frames) {
        frames = count;
        video = timing(track, count);
      } // vide
      if (kind !== 0x736f756e) continue; // soun
      if (sizes.length >= 64) return;
      let bytes = view.getUint32(table.start + 4) * count;
      if (!bytes) {
        if (table.start + 12 + 4 * count > table.end) return;
        for (let i = 0; i < count; i++) bytes += view.getUint32(table.start + 12 + 4 * i);
      }
      if (bytes > file.size) return;
      sizes.push(bytes);
    }
    if (frames)
      return { frames, sizes, frameRate: video?.frameRate, frameTimes: video?.frameTimes };
  }
}

export function stepFrame(at: number, direction: number, rate: number, times?: Float64Array) {
  if (!times?.length) return at + direction / (rate || 30);
  let low = 0,
    high = times.length;
  while (low < high) {
    const mid = (low + high) >>> 1;
    if (direction > 0 ? times[mid] <= at + 0.00001 : times[mid] < at - 0.00001) low = mid + 1;
    else high = mid;
  }
  return times[Math.max(0, Math.min(times.length - 1, direction > 0 ? low : low - 1))];
}
