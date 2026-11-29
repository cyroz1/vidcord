// Each entry describes a common profile. Export support is based on actual
// transcodes with the bundled WASM core (H.264 video or AAC audio). Recheck
// these entries when replacing the core. Its native AV1 decoder cannot
// produce frames in WASM, even when the browser provides AV1 playback.
const INPUT_FORMATS = [
  { label: "H.264 in MP4", canReencode: true, types: ['video/mp4; codecs="avc1.42E01E"'] },
  {
    label: "HEVC (H.265) in MP4",
    canReencode: true,
    types: ['video/mp4; codecs="hvc1.1.6.L93.B0"', 'video/mp4; codecs="hev1.1.6.L93.B0"'],
  },
  { label: "AV1 in MP4", canReencode: false, types: ['video/mp4; codecs="av01.0.05M.08"'] },
  { label: "AV1 in WebM", canReencode: false, types: ['video/webm; codecs="av01.0.05M.08"'] },
  { label: "VP8 in WebM", canReencode: true, types: ['video/webm; codecs="vp8"'] },
  { label: "VP9 in WebM", canReencode: true, types: ['video/webm; codecs="vp09.00.10.08"'] },
  { label: "AAC in MP4", canReencode: true, types: ['audio/mp4; codecs="mp4a.40.2"'] },
  { label: "Opus in WebM", canReencode: true, types: ['audio/webm; codecs="opus"'] },
  { label: "Dolby Digital (AC-3) in MP4", canReencode: true, types: ['audio/mp4; codecs="ac-3"'] },
  { label: "Apple ProRes in MOV", canReencode: true, types: ['video/quicktime; codecs="apcn"'] },
] as const;

export function getInputCompatibility(canPlayType: (type: string) => string) {
  return INPUT_FORMATS.map(({ label, types, canReencode }) => {
    if (!canReencode) return { label, status: "Browser export unavailable" };
    const playback = types.map(canPlayType);
    const status = playback.includes("probably")
      ? "Supported"
      : playback.includes("maybe")
        ? "Playback unconfirmed"
        : "Playback unavailable";
    return { label, status };
  });
}

export function describeInputPlaybackError(file: Pick<File, "type">, code?: number): string {
  const codecs = /(?:^|;)\s*codecs\s*=\s*(?:"([^"]+)"|([^;]+))/i.exec(file.type);
  const declaredCodecs = (codecs?.[1] ?? codecs?.[2])?.trim().slice(0, 100);
  const subject = declaredCodecs ? `this file's declared codecs (${declaredCodecs})` : "this file";
  const reason =
    code === 3
      ? `This browser could not decode ${subject} on this device.`
      : `This browser could not open ${subject} on this device. Its codec or container may be unsupported, or the file may be damaged.`;
  return `${reason} See Input codec compatibility near the editor heading.`;
}

export class BrowserAv1ExportError extends Error {
  constructor() {
    super(
      "Browser export can’t re-encode AV1, even if your browser can play it. Use the desktop app with an AV1-capable FFmpeg build."
    );
    this.name = "BrowserAv1ExportError";
  }
}

export function isAv1DecodeError(message: string): boolean {
  return /\[av1 @ [^\r\n]*?(missing sequence header|failed to get pixel format|hardware accelerated av1 decoding)/i.test(
    message
  );
}
