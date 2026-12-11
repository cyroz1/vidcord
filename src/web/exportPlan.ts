import { effectiveAudioTrackCount } from "../audioTracks";
import { getCroppedDimensions } from "../videoMetadata";
import { GIF_PRESETS, normalizeGifTarget } from "../gifPresets";
import { gifOutputFormatLabel, normalizeGifOutputFormat } from "../gifOutputFormat";
import { normalizeBrowserAudioTrackIndices, type BrowserVideoMetadata } from "./webMedia";
import { normalizeBrowserFps, type BrowserMode, type BrowserSettings } from "./webSettings";

export { GIF_PRESETS } from "../gifPresets";

export const QUALITY_PRESETS = [
  { label: "20 MB · 480p", sizeMb: 20, targetHeight: 480 },
  { label: "50 MB · 720p", sizeMb: 50, targetHeight: 720 },
  { label: "100 MB · 1080p", sizeMb: 100, targetHeight: 1080 },
  { label: "500 MB · native", sizeMb: 500, targetHeight: null },
  { label: "1 GB · native", sizeMb: 1024, targetHeight: null },
] as const;

export const RESOLUTION_OPTIONS = ["Native", "1080p", "720p", "480p"] as const;
export const FPS_OPTIONS = [
  { label: "Source", value: "off", fps: null },
  { label: "24", value: "24", fps: 24 },
  { label: "30", value: "30", fps: 30 },
  { label: "60", value: "60", fps: 60 },
] as const;

const LOSSLESS_EXTENSIONS = new Set(["mp4", "mov", "mkv", "webm"]);
const VIDEO_METADATA_COMMENT = "Compressed with vidcord - vidcord.app";

export type ExportPlan = {
  mode: BrowserMode;
  outputExtension: "mp4" | "gif" | "webp" | "mov" | "mkv" | "webm";
  targetSizeMb: number | null;
  targetHeight: number | null;
  bitrateKbps: number | null;
  sourceBitrateKbps: number | null;
  startTime: number;
  endTime: number;
  selectedDuration: number;
  summary: string;
};

function clampTime(value: number, duration: number): number {
  const safeDuration = Number.isFinite(duration) && duration > 0 ? duration : 0;
  return Number.isFinite(value) ? Math.max(0, Math.min(value, safeDuration)) : 0;
}

function selectedRange(
  startTime: number,
  endTime: number,
  duration: number
): { startTime: number; endTime: number } {
  const start = clampTime(startTime, duration);
  const end = Math.max(start, clampTime(endTime, duration));
  return { startTime: start, endTime: end };
}

export function selectedDuration(startTime: number, endTime: number, duration: number): number {
  const range = selectedRange(startTime, endTime, duration);
  return Math.max(0.1, range.endTime - range.startTime);
}

export function targetBitrateKbps(
  sizeMb: number,
  duration: number,
  removeAudio: boolean,
  audioTracks = 1,
  sourceBitrateKbps = 0
): number {
  const totalKbits = sizeMb * 1024 * 8;
  const audioKbits = removeAudio ? 0 : 128 * audioTracks * duration;
  const targetBitrate = Math.max(
    100,
    Math.floor(((totalKbits - audioKbits) / Math.max(duration, 0.1)) * 0.95)
  );
  if (!Number.isFinite(sourceBitrateKbps) || sourceBitrateKbps <= 0) return targetBitrate;
  return Math.min(targetBitrate, Math.max(100, Math.floor(sourceBitrateKbps)));
}

export function getAvailableFpsOptions(sourceFrameRate: number | null | undefined) {
  const hasSourceFrameRate =
    typeof sourceFrameRate === "number" && Number.isFinite(sourceFrameRate) && sourceFrameRate > 0;
  // The browser does not expose a source frame rate for every supported file.
  // Keep the standard choices available in that case; a selected rate is
  // applied as requested when FFmpeg cannot validate it against the source.
  if (!hasSourceFrameRate) return FPS_OPTIONS;
  return FPS_OPTIONS.filter((option) => option.fps === null || option.fps < sourceFrameRate);
}

export function resolutionToHeight(value: string): number | null {
  if (value === "1080p") return 1080;
  if (value === "720p") return 720;
  if (value === "480p") return 480;
  return null;
}

function formatTargetSize(sizeMb: number | null): string {
  return sizeMb === null ? "Source quality" : `Up to ${sizeMb} MB`;
}

function formatCrop(crop: string): string {
  return crop === "off" ? "No crop" : crop;
}

function formatFps(fps: string): string {
  return fps === "off" ? "Keep source FPS" : `${fps} fps`;
}

export function createExportPlan(
  metadata: BrowserVideoMetadata,
  settings: BrowserSettings,
  mode: BrowserMode,
  startTime: number,
  endTime: number,
  audioTrackSelection: readonly number[] | null = null
): ExportPlan {
  const range = selectedRange(startTime, endTime, metadata.duration);
  const duration = Math.max(0.1, range.endTime - range.startTime);
  const sourceBitrateKbps =
    typeof metadata.sourceBitrateKbps === "number" &&
    Number.isFinite(metadata.sourceBitrateKbps) &&
    metadata.sourceBitrateKbps > 0
      ? metadata.sourceBitrateKbps
      : metadata.bitrateKbps;

  if (mode === "lossless") {
    const sourceExtension = metadata.name.split(".").pop()?.toLowerCase() ?? "";
    const outputExtension = LOSSLESS_EXTENSIONS.has(sourceExtension)
      ? (sourceExtension as ExportPlan["outputExtension"])
      : "mp4";
    return {
      mode,
      outputExtension,
      targetSizeMb: null,
      targetHeight: null,
      bitrateKbps: null,
      sourceBitrateKbps: null,
      startTime: range.startTime,
      endTime: range.endTime,
      selectedDuration: duration,
      summary: `Stream copy · ${formatCrop("off")} · No re-encode`,
    };
  }

  if (mode === "gif") {
    const preset =
      GIF_PRESETS.find(
        (candidate) => candidate.sizeMb === normalizeGifTarget(settings.gifTargetMb)
      ) ?? GIF_PRESETS[0];
    const outputFormat = normalizeGifOutputFormat(settings.gifOutputFormat);
    return {
      mode,
      outputExtension: outputFormat,
      targetSizeMb: preset.sizeMb,
      targetHeight: preset.targetHeight,
      bitrateKbps: targetBitrateKbps(preset.sizeMb, duration, true, 0),
      sourceBitrateKbps: null,
      startTime: range.startTime,
      endTime: range.endTime,
      selectedDuration: duration,
      summary: `${gifOutputFormatLabel(outputFormat)} · ${formatTargetSize(preset.sizeMb)} · ${formatCrop(settings.crop)} · ${settings.gifFps} fps`,
    };
  }

  const isAdvanced = mode === "advanced";
  const advancedSize = Number(settings.advancedTargetSize.trim());
  const targetSizeMb = isAdvanced
    ? Number.isFinite(advancedSize) && advancedSize > 0
      ? advancedSize
      : null
    : (QUALITY_PRESETS[settings.qualityIndex] ?? QUALITY_PRESETS[0]).sizeMb;
  const targetHeight = isAdvanced
    ? resolutionToHeight(settings.resolution)
    : (QUALITY_PRESETS[settings.qualityIndex] ?? QUALITY_PRESETS[0]).targetHeight;
  const exportFps = getExportFps(metadata, settings, mode);
  const outputAudioTrackCount = effectiveAudioTrackCount(
    normalizeBrowserAudioTrackIndices(audioTrackSelection, metadata, settings.removeAudio).length,
    settings.audioMergeTracks
  );
  const bitrateKbps =
    targetSizeMb === null
      ? Number.isFinite(sourceBitrateKbps) && sourceBitrateKbps > 0
        ? Math.max(100, Math.floor(sourceBitrateKbps))
        : null
      : targetBitrateKbps(
          targetSizeMb,
          duration,
          settings.removeAudio,
          outputAudioTrackCount,
          sourceBitrateKbps
        );
  return {
    mode,
    outputExtension: "mp4",
    targetSizeMb,
    targetHeight,
    bitrateKbps,
    sourceBitrateKbps:
      Number.isFinite(sourceBitrateKbps) && sourceBitrateKbps > 0
        ? Math.max(100, Math.floor(sourceBitrateKbps))
        : null,
    startTime: range.startTime,
    endTime: range.endTime,
    selectedDuration: duration,
    summary: `${formatTargetSize(targetSizeMb)} · ${targetHeight ? `${targetHeight}p` : "Native"} · ${formatCrop(settings.crop)} · ${formatFps(exportFps)}`,
  };
}

function getExportFps(
  metadata: BrowserVideoMetadata,
  settings: BrowserSettings,
  mode: BrowserMode
): string {
  const normalized = normalizeBrowserFps(settings.fps);
  const hasSourceFrameRate =
    typeof metadata.frameRate === "number" &&
    Number.isFinite(metadata.frameRate) &&
    metadata.frameRate > 0;
  if (mode !== "compress" || normalized === "off") return normalized;

  const option = FPS_OPTIONS.find((candidate) => candidate.value === normalized);
  if (!option) return "off";
  if (
    hasSourceFrameRate &&
    option.fps !== null &&
    typeof metadata.frameRate === "number" &&
    Number.isFinite(metadata.frameRate) &&
    metadata.frameRate > 0 &&
    option.fps >= metadata.frameRate
  ) {
    return "off";
  }
  return normalized;
}

function cropFilter(crop: string): string | null {
  switch (crop) {
    case "16:9":
      return "crop=trunc(if(gt(iw/ih\\,16/9)\\,ih*16/9\\,iw)/2)*2:trunc(if(gt(iw/ih\\,16/9)\\,ih\\,iw*9/16)/2)*2";
    case "1:1":
      return "crop=trunc(min(iw\\,ih)/2)*2:trunc(min(iw\\,ih)/2)*2";
    case "9:16":
      return "crop=trunc(if(gt(iw/ih\\,9/16)\\,ih*9/16\\,iw)/2)*2:trunc(if(gt(iw/ih\\,9/16)\\,ih\\,iw*16/9)/2)*2";
    case "4:3":
      return "crop=trunc(if(gt(iw/ih\\,4/3)\\,ih*4/3\\,iw)/2)*2:trunc(if(gt(iw/ih\\,4/3)\\,ih\\,iw*3/4)/2)*2";
    case "3:4":
      return "crop=trunc(if(gt(iw/ih\\,3/4)\\,ih*3/4\\,iw)/2)*2:trunc(if(gt(iw/ih\\,3/4)\\,ih\\,iw*4/3)/2)*2";
    case "4:5":
      return "crop=trunc(if(gt(iw/ih\\,4/5)\\,ih*4/5\\,iw)/2)*2:trunc(if(gt(iw/ih\\,4/5)\\,ih\\,iw*5/4)/2)*2";
    case "5:4":
      return "crop=trunc(if(gt(iw/ih\\,5/4)\\,ih*5/4\\,iw)/2)*2:trunc(if(gt(iw/ih\\,5/4)\\,ih\\,iw*4/5)/2)*2";
    default:
      return null;
  }
}

function scaleFilter(
  metadata: BrowserVideoMetadata,
  crop: string,
  targetHeight: number | null
): string | null {
  if (!targetHeight) return null;
  const [croppedWidth, croppedHeight] = getCroppedDimensions(metadata.width, metadata.height, crop);
  if (croppedWidth <= 0 || croppedHeight <= 0 || targetHeight >= croppedHeight) return null;
  return `scale=-2:${targetHeight}`;
}

function evenDimension(value: number): number {
  return Math.max(2, Math.round(value / 2) * 2);
}

function gifScaleFilter(
  metadata: BrowserVideoMetadata,
  crop: string,
  targetHeight: number,
  dimensionScale: number
): string {
  const [croppedWidth, croppedHeight] = getCroppedDimensions(metadata.width, metadata.height, crop);
  const baseHeight =
    targetHeight > 0 && targetHeight < croppedHeight ? targetHeight : croppedHeight;
  const baseWidth =
    targetHeight > 0 && targetHeight < croppedHeight
      ? (croppedWidth / Math.max(croppedHeight, 1)) * targetHeight
      : croppedWidth;
  return `scale=${evenDimension(baseWidth * dimensionScale)}:${evenDimension(baseHeight * dimensionScale)}:flags=lanczos`;
}

export function buildVideoFilter(
  metadata: BrowserVideoMetadata,
  settings: BrowserSettings,
  targetHeight: number | null,
  mode: BrowserMode = "advanced"
): string | null {
  const crop = cropFilter(settings.crop);
  const scale = scaleFilter(metadata, settings.crop, targetHeight);
  const filters = [crop].filter((value): value is string => Boolean(value));
  const normalizedFps = getExportFps(metadata, settings, mode);
  const fps = normalizedFps !== "off" ? Number(normalizedFps) : 0;
  if (Number.isFinite(fps) && fps > 0) filters.push(`fps=${fps}`);
  if (scale) filters.push(scale);
  if (!crop && !scale && (metadata.width % 2 !== 0 || metadata.height % 2 !== 0)) {
    filters.push("scale=trunc(iw/2)*2:trunc(ih/2)*2");
  }
  return filters.length > 0 ? filters.join(",") : null;
}

function peakNormalizationFilter(gainDb: number): string {
  const safeGain = Number.isFinite(gainDb) ? Math.max(-1000, Math.min(1000, gainDb)) : 0;
  return `volume=${safeGain.toFixed(6)}dB`;
}

export function parsePeakNormalizationGain(log: string): number | null {
  const pattern =
    /(?:max_volume|Peak level dB):\s*([+-]?(?:\d+(?:\.\d*)?|\.\d+)|-inf)(?:[ \t]*dB)?[ \t]*\r?$/gim;
  let sawReport = false;
  let maxVolumeDb: number | null = null;

  for (const match of log.matchAll(pattern)) {
    const value = match[1];
    sawReport = true;
    if (!value || value.toLowerCase() === "-inf") continue;
    const parsed = Number(value);
    if (!Number.isFinite(parsed)) continue;
    maxVolumeDb = maxVolumeDb === null ? parsed : Math.max(maxVolumeDb, parsed);
  }

  if (!sawReport) return null;
  if (maxVolumeDb === null) return 0;
  const gainDb = -maxVolumeDb;
  return Math.abs(gainDb) < 0.000001 ? 0 : gainDb;
}

/**
 * Codecs whose decoders tolerate an input-side seek: the demuxer drops
 * packets up to the previous keyframe and accurate seek decodes forward
 * from there, so no stream state is lost. AV1 is the documented exception
 * (see buildAudioPeakAnalysisArgs): a seek can hand its decoder a packet
 * without the sequence header. Unknown codecs keep the conservative
 * output-side seek, which decodes and discards from the file start.
 */
const INPUT_SEEK_CODECS: ReadonlySet<string> = new Set(["h264", "hevc", "vp9"]);

/**
 * Whether a re-encode pass may move its trim seek ahead of the input.
 * Short starts keep the output-side seek: the discard it performs is
 * small, and it stays frame-exact for every codec.
 */
export function canSeekInputForCodec(codec: string | null, startTime: number): boolean {
  return startTime >= 8 && codec !== null && INPUT_SEEK_CODECS.has(codec);
}

/**
 * Filter graph that mixes the selected tracks into one output stream.
 * `normalize=0` keeps each track at its own level: amix's default
 * normalization scales every input by 1/inputs, which would make a merged
 * track unexpectedly quiet. `duration=longest` keeps the full length of
 * the longest track instead of cutting at the shortest.
 */
export function buildAudioMixFilter(
  audioTrackIndices: readonly number[],
  tailFilter: string | null = null
): string {
  const inputs = audioTrackIndices.map((index) => `[0:a:${index}]`).join("");
  const mix = `${inputs}amix=inputs=${audioTrackIndices.length}:duration=longest:normalize=0`;
  return `${tailFilter ? `${mix},${tailFilter}` : mix}[aout]`;
}

function buildAudioPeakMixFilter(
  audioTrackIndices: readonly number[],
  trimFilter: string | null
): string {
  if (!trimFilter) {
    const inputs = audioTrackIndices.map((index) => `[0:a:${index}]`).join("");
    return `${inputs}amix=inputs=${audioTrackIndices.length}:duration=longest:normalize=0,astats=measure_perchannel=none:measure_overall=Peak_level[aout]`;
  }
  const chains = audioTrackIndices.map(
    (index, ordinal) => `[0:a:${index}]${trimFilter}[atrim${ordinal}]`
  );
  const inputs = audioTrackIndices.map((_, ordinal) => `[atrim${ordinal}]`).join("");
  return `${chains.join(";")};${inputs}amix=inputs=${audioTrackIndices.length}:duration=longest:normalize=0,astats=measure_perchannel=none:measure_overall=Peak_level[aout]`;
}

export function buildAudioPeakAnalysisArgs(
  inputName: string,
  plan: ExportPlan,
  audioTrackIndices: readonly number[] = [0],
  seekInput = false,
  mergeAudio = false
): string[] {
  // Re-encoded browser passes open the source before applying the selected range.
  // Input-side seeking can hand the AV1 decoder a packet without its sequence header.
  const seek = ["-ss", plan.startTime.toFixed(3)];
  const input = ["-i", inputName];
  const needsTrim = !seekInput && plan.startTime > 0;
  const peakFilter = needsTrim
    ? `atrim=start=${plan.startTime.toFixed(3)}:end=${plan.endTime.toFixed(3)},volumedetect`
    : "volumedetect";
  const base = [
    ...(seekInput ? [...seek, ...input] : [...input, ...seek]),
    "-t",
    plan.selectedDuration.toFixed(3),
    "-vn",
    "-sn",
    "-dn",
  ];
  if (mergeAudio && audioTrackIndices.length > 1) {
    // Measure the mixed stream so peak normalization targets the level
    // listeners will actually hear, not the loudest single track.
    const trimFilter = needsTrim
      ? `atrim=start=${plan.startTime.toFixed(3)}:end=${plan.endTime.toFixed(3)}`
      : null;
    return [
      ...base,
      "-filter_complex",
      buildAudioPeakMixFilter(audioTrackIndices, trimFilter),
      "-map",
      "[aout]",
      "-f",
      "null",
      "-",
    ];
  }
  return [
    ...base,
    ...audioTrackIndices.flatMap((index) => ["-map", `0:a:${index}?`]),
    "-af",
    peakFilter,
    "-f",
    "null",
    "-",
  ];
}

export function buildCompressionArgs(
  inputName: string,
  outputName: string,
  metadata: BrowserVideoMetadata,
  settings: BrowserSettings,
  plan: ExportPlan,
  bitrateKbps: number | null,
  audioGainDb: number | null = null,
  isMobile = false,
  audioTrackSelection: readonly number[] | null = null
): string[] {
  const args = [
    "-i",
    inputName,
    "-ss",
    plan.startTime.toFixed(3),
    "-t",
    plan.selectedDuration.toFixed(3),
    "-sn",
    "-map",
    "0:v:0",
  ];
  const filter = buildVideoFilter(metadata, settings, plan.targetHeight, plan.mode);
  if (filter) args.push("-vf", filter);
  // The browser FFmpeg build is software x264: at 1080p,
  // veryfast needs several minutes per minute of video on a phone CPU.
  // superfast roughly halves that at a modest efficiency cost, which the
  // target-size bitrate controller absorbs. Desktops keep veryfast quality.
  args.push(
    "-c:v",
    "libx264",
    "-preset",
    isMobile ? "superfast" : "veryfast",
    "-pix_fmt",
    "yuv420p"
  );
  if (bitrateKbps !== null) {
    args.push("-b:v", `${bitrateKbps}k`);
    if (plan.targetSizeMb !== null) {
      args.push("-maxrate", `${bitrateKbps}k`, "-bufsize", `${Math.round(bitrateKbps * 2)}k`);
    }
  } else {
    args.push("-crf", "23");
  }
  const selectedAudioTrackIndices = normalizeBrowserAudioTrackIndices(
    audioTrackSelection,
    metadata,
    settings.removeAudio
  );
  if (selectedAudioTrackIndices.length === 0) {
    args.push("-an");
  } else if (settings.audioMergeTracks && selectedAudioTrackIndices.length > 1) {
    const normalizeFilter = settings.audioNormalize
      ? audioGainDb === null
        ? "loudnorm=I=-14:TP=0.0:LRA=11"
        : peakNormalizationFilter(audioGainDb)
      : null;
    args.push(
      "-filter_complex",
      buildAudioMixFilter(selectedAudioTrackIndices, normalizeFilter),
      "-map",
      "[aout]",
      "-c:a",
      "aac",
      "-b:a",
      "128k"
    );
  } else {
    for (const index of selectedAudioTrackIndices) {
      args.push("-map", `0:a:${index}?`);
    }
    args.push("-c:a", "aac", "-b:a", "128k");
    if (settings.audioNormalize) {
      args.push(
        "-af",
        audioGainDb === null ? "loudnorm=I=-14:TP=0.0:LRA=11" : peakNormalizationFilter(audioGainDb)
      );
    }
  }
  args.push(
    "-movflags",
    "+faststart",
    "-metadata",
    `comment=${VIDEO_METADATA_COMMENT}`,
    outputName
  );
  return args;
}

function gifFilters(
  metadata: BrowserVideoMetadata,
  settings: BrowserSettings,
  plan: ExportPlan,
  targetHeight: number,
  qualityBitrateKbps: number | null = plan.bitrateKbps
): { visual: string; colors: number; webpQuality: number } {
  const initialBitrate = Math.max(plan.bitrateKbps ?? 100, 1);
  const retryQuality = Math.sqrt(
    Math.max(0.04, Math.min(1, (qualityBitrateKbps ?? initialBitrate) / initialBitrate))
  );
  const fps = Math.max(1, settings.gifFps);
  const temporalQuality = Math.max(0.5, Math.min(1, Math.sqrt(15 / fps)));
  const dimensionScale = retryQuality * temporalQuality;
  const colors = Math.max(32, Math.min(256, Math.round(256 * retryQuality)));
  const visualFilters = [
    cropFilter(settings.crop),
    `fps=${fps}`,
    gifScaleFilter(metadata, settings.crop, targetHeight, dimensionScale),
  ].filter((value): value is string => Boolean(value));
  return {
    visual: visualFilters.join(","),
    colors,
    webpQuality: Math.max(20, Math.round(78 * retryQuality)),
  };
}

export function buildGifPaletteArgs(
  inputName: string,
  paletteName: string,
  metadata: BrowserVideoMetadata,
  settings: BrowserSettings,
  plan: ExportPlan,
  qualityBitrateKbps: number | null,
  seekInput = false
): string[] {
  const { visual, colors } = gifFilters(
    metadata,
    settings,
    plan,
    plan.targetHeight ?? 480,
    qualityBitrateKbps
  );
  // Limit decoding to the selected end, then feed only selected frames to
  // palettegen. A codec that needs headers from the beginning never seeks.
  const start = seekInput ? 0 : plan.startTime;
  const paletteFilter = `${start > 0 ? `trim=start=${start.toFixed(3)},setpts=PTS-STARTPTS,` : ""}${visual},palettegen=max_colors=${colors}:stats_mode=diff`;
  return [
    ...(seekInput ? ["-ss", plan.startTime.toFixed(3)] : []),
    "-t",
    (start + plan.selectedDuration).toFixed(3),
    "-i",
    inputName,
    "-vf",
    paletteFilter,
    "-frames:v",
    "1",
    paletteName,
  ];
}

export function buildWebpArgs(
  inputName: string,
  outputName: string,
  metadata: BrowserVideoMetadata,
  settings: BrowserSettings,
  plan: ExportPlan,
  targetHeight: number,
  qualityBitrateKbps: number | null = plan.bitrateKbps
): string[] {
  const { visual, webpQuality } = gifFilters(
    metadata,
    settings,
    plan,
    targetHeight,
    qualityBitrateKbps
  );
  return [
    "-i",
    inputName,
    "-ss",
    plan.startTime.toFixed(3),
    "-t",
    plan.selectedDuration.toFixed(3),
    "-vf",
    visual,
    "-map",
    "0:v:0",
    "-an",
    "-c:v",
    "libwebp_anim",
    "-quality",
    String(webpQuality),
    "-loop",
    "0",
    "-metadata",
    `comment=${VIDEO_METADATA_COMMENT}`,
    outputName,
  ];
}

export function buildGifArgs(
  inputName: string,
  outputName: string,
  metadata: BrowserVideoMetadata,
  settings: BrowserSettings,
  plan: ExportPlan,
  targetHeight: number,
  qualityBitrateKbps: number | null = plan.bitrateKbps,
  paletteName?: string
): string[] {
  const { visual, colors } = gifFilters(metadata, settings, plan, targetHeight, qualityBitrateKbps);
  const filter = paletteName
    ? `[0:v]${visual}[gif_source];[gif_source][1:v]paletteuse=dither=sierra2_4a:diff_mode=rectangle[gif]`
    : `${visual},split[gif_source][palette_source];[palette_source]palettegen=max_colors=${colors}:stats_mode=diff[palette];[gif_source][palette]paletteuse=dither=sierra2_4a:diff_mode=rectangle[gif]`;
  return [
    "-i",
    inputName,
    ...(paletteName ? ["-i", paletteName] : []),
    "-ss",
    plan.startTime.toFixed(3),
    "-t",
    plan.selectedDuration.toFixed(3),
    "-filter_complex",
    filter,
    "-map",
    "[gif]",
    "-an",
    "-loop",
    "0",
    "-metadata",
    `comment=${VIDEO_METADATA_COMMENT}`,
    outputName,
  ];
}

export function buildLosslessArgs(
  inputName: string,
  outputName: string,
  startTime: number,
  endTime: number,
  removeAudio = false
): string[] {
  const args = [
    "-ss",
    Math.max(0, startTime).toFixed(3),
    "-i",
    inputName,
    "-t",
    Math.max(0.1, endTime - startTime).toFixed(3),
    "-map",
    "0",
    "-c",
    "copy",
    "-avoid_negative_ts",
    "make_zero",
  ];
  if (removeAudio) args.push("-an");
  args.push(outputName);
  return args;
}

export function getRetryBitrate(
  currentKbps: number,
  outputBytes: number,
  targetSizeMb: number
): number {
  const targetBytes = targetSizeMb * 1024 * 1024;
  const correction = targetBytes / Math.max(outputBytes, targetBytes);
  return Math.max(100, Math.floor(currentKbps * correction * 0.95));
}

export function getFillBitrate(
  currentKbps: number,
  outputBytes: number,
  targetSizeMb: number,
  sourceBitrateKbps: number | null
): number {
  const targetBytes = targetSizeMb * 1024 * 1024;
  if (outputBytes <= 0 || outputBytes >= targetBytes * 0.95) return currentKbps;

  const estimate = Math.floor(currentKbps * (targetBytes / outputBytes) * 0.92);
  const stepLimit = Math.floor(currentKbps * 1.5);
  const sourceLimit =
    sourceBitrateKbps !== null && Number.isFinite(sourceBitrateKbps) && sourceBitrateKbps > 0
      ? Math.floor(sourceBitrateKbps)
      : Number.MAX_SAFE_INTEGER;
  return Math.max(currentKbps, Math.min(estimate, stepLimit, sourceLimit));
}

export function outputFileName(name: string, extension: string, index = 0): string {
  const stem =
    name
      .replace(/\.[^/.]+$/, "")
      .replace(/[^a-zA-Z0-9._ -]+/g, "-")
      .replace(/-+/g, "-")
      .replace(/\s*-\s*/g, " - ")
      .replace(/\s+-\s*$/, "")
      .trim()
      .slice(0, 180) || "video";
  const suffix = index > 0 ? `-${index + 1}` : "";
  return `${stem}-vidcord${suffix}.${extension}`;
}
