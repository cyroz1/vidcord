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
    const view = new DataView(await file.slice(start, offset).arrayBuffer());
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
      if (kind === 0x76696465 && !frames) frames = count; // vide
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
    if (frames) return { frames, sizes };
  }
}
