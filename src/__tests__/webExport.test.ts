import { describe, expect, it, vi } from "vitest";

// The stall-error helpers live alongside the real engine module; mock the
// native FFmpeg imports so the module loads in Node.
vi.mock("@ffmpeg/core?url", () => ({ default: "/assets/core.js" }));
vi.mock("@ffmpeg/core/wasm?url", () => ({ default: "/assets/core.wasm" }));
vi.mock("@ffmpeg/core-mt?url", () => ({ default: "/assets/core-mt.js" }));
vi.mock("@ffmpeg/core-mt/wasm?url", () => ({ default: "/assets/core-mt.wasm" }));
vi.mock("@ffmpeg/core-mt/worker?url", () => ({ default: "/assets/core-mt-worker.js" }));
vi.mock("@ffmpeg/ffmpeg", () => ({
  FFFSType: { WORKERFS: "WORKERFS" },
  FFmpeg: class {},
}));

import { EncoderStallError } from "../web/ffmpegEngine";
import {
  buildAudioMixFilter,
  buildAudioPeakAnalysisArgs,
  buildCompressionArgs,
  buildGifArgs,
  buildGifPaletteArgs,
  buildLosslessArgs,
  canSeekInputForCodec,
  createExportPlan,
  buildVideoFilter,
  getAvailableFpsOptions,
  getRetryBitrate,
  outputFileName,
  parsePeakNormalizationGain,
  targetBitrateKbps,
  GIF_PRESETS,
} from "../web/exportPlan";
import {
  formatBrowserEta,
  formatDownloadEta,
  formatPassEta,
  progressFromMediaTime,
  progressInSegment,
} from "../web/browserProgress";
import { exportBrowserFile } from "../web/webExporter";
import { isAudioCompatibilityError } from "../web/webExporter";
import type { BrowserFfmpegEngine } from "../web/ffmpegEngine";
import { normalizeBrowserSettings } from "../web/webSettings";
import type { BrowserVideoMetadata } from "../web/webMedia";

const metadata: BrowserVideoMetadata = {
  name: "capture.mp4",
  sizeBytes: 42_000_000,
  duration: 30,
  width: 1920,
  height: 1080,
  frameRate: 60,
  bitrateKbps: 0,
  sourceBitrateKbps: 4_000,
  codec: "H264",
  hasAudio: true,
};

const settings = normalizeBrowserSettings({
  mode: "compress",
  qualityIndex: 0,
  crop: "16:9",
  fps: "30",
});

describe("browser export planning", () => {
  it("formats an ETA from observed browser export progress", () => {
    expect(formatBrowserEta(0, 2_000)).toBe("ETA: estimating…");
    expect(formatBrowserEta(50, 10_000)).toBe("ETA: 0:10");
    expect(formatBrowserEta(100, 10_000)).toBe("Complete");
  });

  it("estimates download time from bytes received after joining warmup", () => {
    expect(formatDownloadEta(80, 100, 80, 2_000)).toBe("ETA: estimating…");
    expect(formatDownloadEta(90, 100, 80, 10_000)).toBe("ETA: 0:10");
    expect(formatDownloadEta(50, 100, 0, 10_000)).toBe("ETA: 0:10");
    expect(formatDownloadEta(100, 100, 80, 10_000)).toBe("Complete");
    expect(formatDownloadEta(10, 100, 80, 10_000)).toBe("ETA: estimating…");
  });

  it("keeps an in-flight export distinct from a completed pass", () => {
    const base = { passPercent: 50, fileProgress: 0.2, elapsedMs: 10_000 };
    // Mid-pass keeps the normal per-pass ETA.
    expect(formatPassEta(base)).toBe("ETA: 0:10");
    // A complete encode pass may still need output-size checks or another pass.
    expect(formatPassEta({ ...base, passPercent: 100, fileProgress: 1 / 3 })).toBe(
      "Checking output…"
    );
    // FFmpeg is done, but the browser still needs to publish the result.
    expect(formatPassEta({ ...base, passPercent: 100, fileProgress: 1 })).toBe("Finishing export…");
  });

  it("uses encoded media time for browser progress and falls back safely", () => {
    expect(progressFromMediaTime(3_000_000, 30, 0.9)).toBeCloseTo(0.1);
    expect(progressFromMediaTime(0, 30, 0.25)).toBe(0);
    expect(progressFromMediaTime(Number.NaN, 30, 0.25)).toBe(0.25);
  });

  it("prefers FFmpeg's self-consistent ratio when the full duration is known", () => {
    // Time-based progress is the primary signal.
    expect(progressFromMediaTime(6_000_000, 12, 0.5, 12)).toBeCloseTo(0.5);
    expect(progressFromMediaTime(5_000_000, 10, 5 / 60, 60)).toBeCloseTo(0.5);
    // A bogus 100% ratio while media time is near zero is ignored.
    expect(progressFromMediaTime(0, 12, 1, 12)).toBe(0);
    // Guard: never report 100% from media time while FFmpeg's own ratio says
    // the encode is still in flight (browser/FFmpeg duration disagreement).
    expect(progressFromMediaTime(12_000_000, 10, 0.5, 10)).toBeCloseTo(0.5);
  });

  it("measures progress within the current export segment", () => {
    expect(progressInSegment(0.5, 1 / 3, 2 / 3)).toBeCloseTo(0.5);
    expect(progressInSegment(1 / 3, 1 / 3, 2 / 3)).toBe(0);
    expect(progressInSegment(2 / 3, 1 / 3, 2 / 3)).toBe(1);
    expect(progressInSegment(0.9, 1 / 3, 2 / 3)).toBe(1);
    expect(progressInSegment(0.5, 0.5, 0.5)).toBe(0.5);
    expect(progressInSegment(Number.NaN, 0, 1)).toBe(0);
  });

  it("calculates a target-aware bitrate with an audio allowance", () => {
    expect(targetBitrateKbps(20, 30, false)).toBe(5066);
    expect(targetBitrateKbps(20, 30, true)).toBeGreaterThan(targetBitrateKbps(20, 30, false));
    expect(targetBitrateKbps(20, 30, false, 2)).toBe(4945);
    expect(targetBitrateKbps(20, 30, false, 1, 3_200)).toBe(3_200);
  });

  it("builds the standard, GIF, and lossless command shapes", () => {
    const plan = createExportPlan(metadata, settings, "compress", 2, 20);
    const standard = buildCompressionArgs(
      "input.mp4",
      "output.mp4",
      metadata,
      settings,
      plan,
      3000
    );
    const gif = buildGifArgs(
      "input.mp4",
      "output.gif",
      metadata,
      settings,
      createExportPlan(metadata, settings, "gif", 2, 20),
      480
    );
    const gifPalette = buildGifPaletteArgs(
      "input.mp4",
      "palette.png",
      metadata,
      settings,
      createExportPlan(metadata, settings, "gif", 2, 20),
      null
    );
    const lossless = buildLosslessArgs("input.mp4", "output.mp4", 2, 20);
    const losslessWithoutAudio = buildLosslessArgs("input.mp4", "output.mp4", 2, 20, true);

    expect(standard).toContain("libx264");
    expect(standard).toContain("2.000");
    expect(standard.indexOf("-i")).toBeLessThan(standard.indexOf("-ss"));
    expect(standard.indexOf("-ss")).toBeLessThan(standard.indexOf("-t"));
    expect(standard).toContain("-maxrate");
    expect(standard).toContain("3000k");
    expect(standard.some((argument) => argument.includes("crop="))).toBe(true);
    expect(standard.some((argument) => argument.includes("fps=30"))).toBe(true);
    expect(gif.some((argument) => argument.includes("palettegen"))).toBe(true);
    expect(gif).toContain("-filter_complex");
    expect(gif).toContain("[gif]");
    expect(gif).toContain("-an");
    expect(gif.indexOf("-i")).toBeLessThan(gif.indexOf("-ss"));
    expect(gif.indexOf("-ss")).toBeLessThan(gif.indexOf("-t"));
    expect(gifPalette).not.toContain("-ss");
    expect(gifPalette[gifPalette.indexOf("-vf") + 1]).toContain("trim=start=2.000,");
    expect(gifPalette.indexOf("-t")).toBeLessThan(gifPalette.indexOf("-i"));
    expect(lossless).toContain("copy");
    expect(lossless).not.toContain("-vf");
    expect(lossless).not.toContain("-an");
    expect(losslessWithoutAudio).toContain("-an");
  });

  it("uses the shared 5, 10, and 20 MB GIF targets", () => {
    expect(GIF_PRESETS.map((preset) => preset.sizeMb)).toEqual([5, 10, 20]);

    const plan = createExportPlan(
      metadata,
      normalizeBrowserSettings({ gifTargetMb: 20 }),
      "gif",
      0,
      20
    );

    expect(plan.targetSizeMb).toBe(20);
    expect(plan.targetHeight).toBe(720);
  });

  it("keeps source-quality advanced exports at the source bitrate", () => {
    const advanced = normalizeBrowserSettings({ mode: "advanced", advancedTargetSize: "" });
    const plan = createExportPlan(metadata, advanced, "advanced", 0, 20);
    const args = buildCompressionArgs("input.mp4", "output.mp4", metadata, advanced, plan, 4_000);

    expect(plan.bitrateKbps).toBe(4_000);
    expect(args).toContain("-b:v");
    expect(args).not.toContain("-maxrate");
    expect(args).not.toContain("-bufsize");
  });

  it("matches desktop FPS filtering and peak-normalization analysis", () => {
    expect(getAvailableFpsOptions(30).map((option) => option.value)).toEqual(["off", "24"]);
    expect(getAvailableFpsOptions(null).map((option) => option.value)).toEqual([
      "off",
      "24",
      "30",
      "60",
    ]);
    expect(
      parsePeakNormalizationGain(
        "[volumedetect] max_volume: -12.5 dB\n[volumedetect] max_volume: -2.0 dB"
      )
    ).toBe(2);
    expect(parsePeakNormalizationGain("[volumedetect] max_volume: -inf dB")).toBe(0);
    expect(parsePeakNormalizationGain("[Parsed_astats_1] Peak level dB: 4.082397")).toBe(-4.082397);

    const plan = createExportPlan(
      metadata,
      { ...settings, audioNormalize: true },
      "compress",
      2,
      20
    );
    const analysis = buildAudioPeakAnalysisArgs("input.mp4", plan);
    const normalized = buildCompressionArgs(
      "input.mp4",
      "output.mp4",
      metadata,
      { ...settings, audioNormalize: true },
      plan,
      3_000,
      [2]
    );
    expect(analysis).not.toContain("-ss");
    expect(analysis.slice(0, 6)).toEqual(["-t", "20.000", "-i", "input.mp4", "-loglevel", "info"]);
    expect(analysis).toContain(
      "atrim=start=2.000:end=20.000,asetpts=PTS-STARTPTS,volumedetect@peak0"
    );
    const seekedAnalysis = buildAudioPeakAnalysisArgs("input.mp4", plan, [0], true);
    expect(seekedAnalysis.slice(0, 5)).toEqual(["-ss", "2.000", "-t", "18.000", "-i"]);
    expect(seekedAnalysis).toContain(
      "atrim=start=0.000:end=18.000,asetpts=PTS-STARTPTS,volumedetect@peak0"
    );
    expect(normalized).toContain("volume=2.000000dB");
  });

  it("merges selected tracks into one mixed stream only when enabled", () => {
    const multiTrackMetadata: BrowserVideoMetadata = {
      ...metadata,
      audioTrackCount: 2,
      audioTracks: [
        { index: 0, label: "Track 1", language: "" },
        { index: 1, label: "Track 2", language: "" },
      ],
    };
    const merging = normalizeBrowserSettings({
      mode: "advanced",
      advancedTargetSize: "5",
      audioMergeTracks: true,
    });
    const separate = normalizeBrowserSettings({ mode: "advanced", advancedTargetSize: "5" });
    const mergedPlan = createExportPlan(multiTrackMetadata, merging, "advanced", 2, 20, [0, 1]);
    const separatePlan = createExportPlan(multiTrackMetadata, separate, "advanced", 2, 20, [0, 1]);

    // The merged plan reserves one audio stream in the video bitrate budget.
    expect(mergedPlan.bitrateKbps).toBe(targetBitrateKbps(5, 18, false, 1, 4_000));
    expect(separatePlan.bitrateKbps).toBe(targetBitrateKbps(5, 18, false, 2, 4_000));

    const mergedArgs = buildCompressionArgs(
      "input.mp4",
      "output.mp4",
      multiTrackMetadata,
      merging,
      mergedPlan,
      3_000,
      null,
      false,
      [0, 1]
    );
    expect(mergedArgs[mergedArgs.indexOf("-filter_complex") + 1]).toBe(
      "[0:a:0][0:a:1]amix=inputs=2:duration=longest:normalize=0,volume=1/2[aout]"
    );
    expect(mergedArgs).toContain("[aout]");
    expect(mergedArgs).not.toContain("0:a:0?");
    expect(mergedArgs).not.toContain("-af");
    expect(mergedArgs.filter((argument) => argument === "128k")).toHaveLength(1);

    // Default behavior is unchanged: selected tracks stay separate streams.
    const separateArgs = buildCompressionArgs(
      "input.mp4",
      "output.mp4",
      multiTrackMetadata,
      separate,
      separatePlan,
      3_000,
      null,
      false,
      [0, 1]
    );
    expect(separateArgs).not.toContain("-filter_complex");
    expect(separateArgs).toContain("0:a:0?");
    expect(separateArgs).toContain("0:a:1?");

    expect(buildAudioMixFilter([2, 0])).toBe(
      "[0:a:2][0:a:0]amix=inputs=2:duration=longest:normalize=0,volume=1/2[aout]"
    );
  });

  it.each([false, true])("normalizes tracks individually with merge set to %s", async (merge) => {
    const analyses: string[][] = [];
    let encodeArgs: string[] = [];
    const engine = {
      run: async (_file: File, argsForInput: (inputName: string) => string[]) => {
        analyses.push(argsForInput("input.mp4"));
        return "[volumedetect@peak1 @ 0x1] max_volume: -12.0 dB\n[volumedetect@peak0 @ 0x2] max_volume: -3.0 dB";
      },
      transcode: async (_file: File, argsForInput: (inputName: string) => string[]) => {
        encodeArgs = argsForInput("input.mp4");
        return new Uint8Array([1]);
      },
    } as unknown as BrowserFfmpegEngine;
    await exportBrowserFile({
      engine,
      file: { name: "capture.mp4" } as File,
      metadata: { ...metadata, audioTrackCount: 2 },
      settings: normalizeBrowserSettings({
        mode: "advanced",
        advancedTargetSize: "",
        audioNormalize: true,
        audioMergeTracks: merge,
      }),
      audioTrackSelection: [1, 0],
      mode: "advanced",
      startTime: 2,
      endTime: 20,
    });

    expect(analyses).toHaveLength(1);
    expect(analyses[0].filter((arg) => arg.startsWith("0:a:"))).toEqual(["0:a:0?", "0:a:1?"]);
    expect(analyses[0]).toContain("-filter:a:1");
    if (merge) {
      expect(encodeArgs[encodeArgs.indexOf("-filter_complex") + 1]).toBe(
        "[0:a:0]volume=3.000000dB[anorm0];[0:a:1]volume=12.000000dB[anorm1];" +
          "[anorm0][anorm1]amix=inputs=2:duration=longest:normalize=0,volume=1/2[aout]"
      );
    } else {
      expect(encodeArgs.indexOf("0:a:0?")).toBeLessThan(encodeArgs.indexOf("0:a:1?"));
      expect(encodeArgs[encodeArgs.indexOf("-filter:a:0") + 1]).toBe("volume=3.000000dB");
      expect(encodeArgs[encodeArgs.indexOf("-filter:a:1") + 1]).toBe("volume=12.000000dB");
    }
  });

  it("uses literal encoded heights and applies Advanced FPS without source metadata", () => {
    const portrait = { ...metadata, width: 1080, height: 1920 };
    const advanced = normalizeBrowserSettings({
      mode: "advanced",
      resolution: "720p",
      fps: "60",
    });
    const portraitFilter = buildVideoFilter(portrait, advanced, 720, "advanced");
    const unknownFpsFilter = buildVideoFilter(
      { ...metadata, frameRate: null },
      advanced,
      720,
      "advanced"
    );

    expect(portraitFilter).toContain("scale=-2:720");
    expect(portraitFilter).not.toContain("scale=720:-2");
    expect(unknownFpsFilter).toContain("fps=60");
  });

  it("keeps cropped H.264 dimensions even for odd square sources", () => {
    const oddSource = { ...metadata, width: 1081, height: 721 };
    const settingsWithSquareCrop = normalizeBrowserSettings({ crop: "1:1" });
    const filter = buildVideoFilter(oddSource, settingsWithSquareCrop, null, "compress");

    expect(filter).toContain("crop=trunc(min(iw\\,ih)/2)*2:trunc(min(iw\\,ih)/2)*2");
    expect(filter).not.toContain("scale=trunc(iw/2)*2:trunc(ih/2)*2");
  });

  it("plans bitrate for the single audio stream the browser output keeps", () => {
    const multiTrackMetadata = { ...metadata, audioTrackCount: 2, sourceBitrateKbps: 8_000 };
    const plan = createExportPlan(
      multiTrackMetadata,
      normalizeBrowserSettings({ qualityIndex: 0 }),
      "compress",
      0,
      30
    );

    expect(plan.bitrateKbps).toBe(targetBitrateKbps(20, 30, false, 1, 8_000));
  });

  it("plans the 1 GB Nitro preset at native resolution", () => {
    const plan = createExportPlan(
      metadata,
      normalizeBrowserSettings({ qualityIndex: 4 }),
      "compress",
      0,
      30
    );

    expect(plan.targetSizeMb).toBe(1024);
    expect(plan.targetHeight).toBeNull();
    expect(plan.bitrateKbps).toBe(targetBitrateKbps(1024, 30, false, 1, 4_000));
    expect(plan.summary).toContain("Up to 1024 MB");
    expect(plan.summary).toContain("Native");
  });

  it("omits audio mapping when metadata confirms the source has no audio", () => {
    const silentMetadata = { ...metadata, hasAudio: false, audioTrackCount: 0 };
    const settings = normalizeBrowserSettings({ qualityIndex: 0 });
    const plan = createExportPlan(silentMetadata, settings, "compress", 0, 30);
    const args = buildCompressionArgs(
      "input.mp4",
      "output.mp4",
      silentMetadata,
      settings,
      plan,
      plan.bitrateKbps
    );

    expect(args).toContain("-an");
    expect(args).not.toContain("0:a:0?");
    expect(args).not.toContain("-c:a");
  });

  it("matches the native GIF quality tradeoff across FPS and retries", () => {
    const gifSettings = normalizeBrowserSettings({ mode: "gif", gifTargetMb: 20, gifFps: 15 });
    const gifPlan = createExportPlan(metadata, gifSettings, "gif", 0, 20);
    const standardFilter = buildGifArgs(
      "input.mp4",
      "output.gif",
      metadata,
      gifSettings,
      gifPlan,
      gifPlan.targetHeight ?? 480
    ).find((argument) => argument.includes("palettegen"));
    const highFpsFilter = buildGifArgs(
      "input.mp4",
      "output.gif",
      metadata,
      { ...gifSettings, gifFps: 50 },
      gifPlan,
      gifPlan.targetHeight ?? 480
    ).find((argument) => argument.includes("palettegen"));
    const retryFilter = buildGifArgs(
      "input.mp4",
      "output.gif",
      metadata,
      gifSettings,
      gifPlan,
      gifPlan.targetHeight ?? 480,
      Math.floor((gifPlan.bitrateKbps ?? 1) * 0.25)
    ).find((argument) => argument.includes("palettegen"));

    expect(standardFilter).toContain("max_colors=256");
    expect(highFpsFilter).toContain("fps=50");
    expect(highFpsFilter).toContain("max_colors=256");
    expect(retryFilter).toContain("max_colors=128");
    expect(retryFilter).toContain("scale=640:360");
  });

  it("retries an export without audio normalization when its filter fails", async () => {
    const encodedArgs: string[][] = [];
    let transcodeCount = 0;
    const engine = {
      run: async () => "[volumedetect] max_volume: -6.0 dB",
      transcode: async (
        _file: File,
        argsForInput: (inputName: string) => string[],
        _outputName: string
      ) => {
        encodedArgs.push(argsForInput("input.mp4"));
        transcodeCount += 1;
        if (transcodeCount === 1) throw new Error("audio filter failed");
        return new Uint8Array(16_000);
      },
    } as unknown as BrowserFfmpegEngine;

    const normalized = normalizeBrowserSettings({
      mode: "advanced",
      advancedTargetSize: "",
      audioNormalize: true,
    });
    const result = await exportBrowserFile({
      engine,
      file: { name: "capture.mp4" } as File,
      metadata,
      settings: normalized,
      mode: "advanced",
      startTime: 2,
      endTime: 20,
    });

    expect(transcodeCount).toBe(2);
    expect(encodedArgs[0]).toContain("volume=6.000000dB");
    expect(encodedArgs[1]).not.toContain("-af");
    expect(result.normalizationSkipped).toBe(true);
    expect(result.audioRemovedForCompatibility).toBe(false);
  });

  it("falls back to a video-only export when the source audio path fails", async () => {
    const encodedArgs: string[][] = [];
    let transcodeCount = 0;
    const engine = {
      run: async () => "[volumedetect] max_volume: -6.0 dB",
      transcode: async (
        _file: File,
        argsForInput: (inputName: string) => string[],
        _outputName: string
      ) => {
        encodedArgs.push(argsForInput("input.mp4"));
        transcodeCount += 1;
        if (transcodeCount < 3) throw new Error("audio stream failed");
        return new Uint8Array(16_000);
      },
    } as unknown as BrowserFfmpegEngine;

    const result = await exportBrowserFile({
      engine,
      file: { name: "capture.mp4" } as File,
      metadata,
      settings: normalizeBrowserSettings({
        mode: "advanced",
        advancedTargetSize: "",
        audioNormalize: true,
      }),
      mode: "advanced",
      startTime: 2,
      endTime: 20,
    });

    expect(transcodeCount).toBe(3);
    expect(encodedArgs[2]).toContain("-an");
    expect(encodedArgs[2]).not.toContain("0:a:0?");
    expect(result.audioRemovedForCompatibility).toBe(true);
  });

  it("does not change the requested media shape after an unrelated encode failure", async () => {
    let transcodeCount = 0;
    const engine = {
      run: async () => "[volumedetect] max_volume: -6.0 dB",
      transcode: async () => {
        transcodeCount += 1;
        throw new Error("filter graph failed while allocating frames");
      },
    } as unknown as BrowserFfmpegEngine;

    await expect(
      exportBrowserFile({
        engine,
        file: { name: "capture.mp4" } as File,
        metadata,
        settings: normalizeBrowserSettings({ mode: "advanced", audioNormalize: true }),
        mode: "advanced",
        startTime: 0,
        endTime: 20,
      })
    ).rejects.toThrow("filter graph failed");
    expect(transcodeCount).toBe(1);
    expect(isAudioCompatibilityError("filter graph failed while allocating frames")).toBe(false);
    expect(isAudioCompatibilityError("audio filter failed")).toBe(true);
    expect(
      isAudioCompatibilityError(
        "Stream #0:1: Audio: aac\n[libx264] Error opening encoder\nConversion failed!\nAborted()"
      )
    ).toBe(false);
    expect(
      isAudioCompatibilityError("[aac] Unsupported channel layout\nConversion failed!\nAborted()")
    ).toBe(true);
    expect(isAudioCompatibilityError("Invalid stream specifier: 0:v")).toBe(false);
  });

  it("gives browser GIF exports the same four bounded adaptive attempts", async () => {
    const filters: string[] = [];
    let transcodeCount = 0;
    const engine = {
      transcode: async (
        _file: File,
        argsForInput: (inputName: string) => string[],
        _outputName: string
      ) => {
        const args = argsForInput("input.mp4");
        filters.push(args[args.indexOf("-filter_complex") + 1] ?? "");
        transcodeCount += 1;
        return new Uint8Array(5 * 1024 * 1024 + 1);
      },
    } as unknown as BrowserFfmpegEngine;

    const settings = normalizeBrowserSettings({ mode: "gif", gifTargetMb: 5 });
    const result = await exportBrowserFile({
      engine,
      file: { name: "capture.mp4" } as File,
      metadata,
      settings,
      mode: "gif",
      startTime: 0,
      endTime: 20,
    });

    expect(transcodeCount).toBe(4);
    expect(new Set(filters).size).toBeGreaterThan(1);
    expect(result.wasOversized).toBe(true);
  });

  it("does not repeat an impossible target once bitrate reaches the floor", async () => {
    let transcodeCount = 0;
    const engine = {
      transcode: async () => {
        transcodeCount += 1;
        return new Uint8Array(200_000);
      },
    } as unknown as BrowserFfmpegEngine;

    await expect(
      exportBrowserFile({
        engine,
        file: { name: "capture.mp4" } as File,
        metadata,
        settings: normalizeBrowserSettings({ mode: "advanced", advancedTargetSize: "0.0001" }),
        mode: "advanced",
        startTime: 0,
        endTime: 30,
      })
    ).rejects.toThrow("Could not reach the selected 0.0001 MB target");

    expect(transcodeCount).toBe(1);
  });

  it("corrects oversized target encodes and sanitizes browser downloads", () => {
    expect(getRetryBitrate(4000, 30 * 1024 * 1024, 20)).toBe(2533);
    expect(outputFileName("my capture (final).mov", "mp4", 0)).toBe(
      "my capture - final-vidcord.mp4"
    );
    expect(outputFileName("capture.mp4", "mp4", 2)).toBe("capture-vidcord-3.mp4");
    expect(outputFileName(`${"x".repeat(255)}.mp4`, "mp4").length).toBeLessThan(255);
  });

  it("uses safe internal filenames for Lossless Trim", async () => {
    const transcode = vi.fn(async (args: (input: string) => string[], output: string) => {
      expect(output).toBe("output.mp4");
      const command = args("input.mp4");
      expect(command[command.length - 1]).toBe("output.mp4");
      return new Uint8Array(100);
    });
    const engine = {
      createSession: async () => ({ transcode, dispose: async () => undefined }),
    } as unknown as BrowserFfmpegEngine;
    const result = await exportBrowserFile({
      engine,
      file: { name: "-clip.mp4" } as File,
      metadata,
      settings: normalizeBrowserSettings({}),
      mode: "lossless",
      startTime: 0,
      endTime: 10,
    });
    expect(result.fileName).toContain("clip");
    expect(transcode).toHaveBeenCalledOnce();
  });

  it("builds a separate GIF palette without buffering the whole clip in a split graph", async () => {
    const operations: string[][] = [];
    const dispose = vi.fn(async () => undefined);
    const engine = {
      createSession: async () => ({
        prepareFile: async (args: (input: string) => string[]) => {
          operations.push(args("input.mp4"));
        },
        transcode: async (args: (input: string) => string[]) => {
          operations.push(args("input.mp4"));
          return new Uint8Array(5 * 1024 * 1024 * 0.95);
        },
        dispose,
      }),
    } as unknown as BrowserFfmpegEngine;
    await exportBrowserFile({
      engine,
      file: { name: "clip.mp4" } as File,
      metadata,
      settings: normalizeBrowserSettings({ crop: "1:1", gifTargetMb: 5 }),
      mode: "gif",
      startTime: 0,
      endTime: 10,
    });
    expect(operations).toHaveLength(2);
    expect(operations[0].join(" ")).toContain("palettegen");
    expect(operations[0][operations[0].length - 1]).toBe("palette-0.png");
    expect(operations[1]).toContain("palette-0.png");
    expect(operations[1].join(" ")).toContain("paletteuse");
    expect(operations[1].join(" ")).not.toContain("split[");
    expect(dispose).toHaveBeenCalledOnce();
  });

  it("pins which codecs may seek at the input", () => {
    expect(canSeekInputForCodec("h264", 12)).toBe(true);
    expect(canSeekInputForCodec("hevc", 12)).toBe(true);
    expect(canSeekInputForCodec("vp9", 12)).toBe(true);
    expect(canSeekInputForCodec("h264", 8)).toBe(true);
    // AV1 can lose its sequence header on an input seek; unknown and
    // unprobed codecs keep the conservative output-side seek.
    expect(canSeekInputForCodec("av1", 12)).toBe(false);
    expect(canSeekInputForCodec("vp8", 12)).toBe(false);
    expect(canSeekInputForCodec("mpeg4", 12)).toBe(false);
    expect(canSeekInputForCodec(null, 12)).toBe(false);
    // Short trims decode-and-discard little, so they keep output seeking.
    expect(canSeekInputForCodec("h264", 7.999)).toBe(false);
    expect(canSeekInputForCodec("hevc", 0)).toBe(false);
  });

  it.each(["h264", "hevc", "vp9"])("seeks late trims at the input for %s", async (codec) => {
    const commands: string[][] = [];
    const engine = {
      createSession: async () => ({
        readVideoCodec: async () => codec,
        transcode: async (args: (input: string) => string[]) => {
          commands.push(args("input.mp4"));
          return new Uint8Array([1, 2, 3]);
        },
        dispose: async () => undefined,
      }),
    } as unknown as BrowserFfmpegEngine;
    await exportBrowserFile({
      engine,
      file: { name: "clip.mp4" } as File,
      metadata,
      settings: normalizeBrowserSettings({}),
      mode: "advanced",
      startTime: 12,
      endTime: 20,
    });
    expect(commands[0].slice(0, 4)).toEqual(["-ss", "12.000", "-i", "input.mp4"]);
  });

  it.each(["vp8", null])(
    "keeps output-side seeking for late trims when the codec is %s",
    async (codec) => {
      const commands: string[][] = [];
      const engine = {
        createSession: async () => ({
          readVideoCodec: async () => codec,
          transcode: async (args: (input: string) => string[]) => {
            commands.push(args("input.mp4"));
            return new Uint8Array([1, 2, 3]);
          },
          dispose: async () => undefined,
        }),
      } as unknown as BrowserFfmpegEngine;
      await exportBrowserFile({
        engine,
        file: { name: "clip.mp4" } as File,
        metadata,
        settings: normalizeBrowserSettings({}),
        mode: "advanced",
        startTime: 12,
        endTime: 20,
      });
      expect(commands[0].slice(0, 4)).toEqual(["-i", "input.mp4", "-ss", "12.000"]);
    }
  );

  it("keeps output-side seeking for short H.264 trims", async () => {
    const commands: string[][] = [];
    const engine = {
      createSession: async () => ({
        readVideoCodec: async () => "h264",
        transcode: async (args: (input: string) => string[]) => {
          commands.push(args("input.mp4"));
          return new Uint8Array([1, 2, 3]);
        },
        dispose: async () => undefined,
      }),
    } as unknown as BrowserFfmpegEngine;
    await exportBrowserFile({
      engine,
      file: { name: "clip.mp4" } as File,
      metadata,
      settings: normalizeBrowserSettings({}),
      mode: "advanced",
      startTime: 4,
      endTime: 20,
    });
    expect(commands[0].slice(0, 4)).toEqual(["-i", "input.mp4", "-ss", "4.000"]);
  });

  it("reuses the progress detail string inside the 100 ms UI window", async () => {
    // Control the wall clock: the first toLocaleString() in a fresh
    // worker can take longer than the window itself, which would make
    // a real-clock version of this test flaky.
    let fakeNow = 1_000;
    const dateNow = vi.spyOn(Date, "now").mockImplementation(() => (fakeNow += 10));
    const details: string[] = [];
    const engine = {
      transcode: async (
        _file: File,
        _argsForInput: (inputName: string) => string[],
        _outputName: string,
        onProgress?: (event: {
          progress: number;
          time: number;
          frame?: number;
          speed?: number;
        }) => void
      ) => {
        onProgress?.({ progress: 0.2, time: 6_000_000, frame: 100 });
        onProgress?.({ progress: 0.4, time: 12_000_000, frame: 200 });
        onProgress?.({ progress: 0.5, time: 15_000_000, frame: 300, speed: 2 });
        return new Uint8Array([1, 2, 3]);
      },
    } as unknown as BrowserFfmpegEngine;
    await exportBrowserFile({
      engine,
      file: { name: "clip.mp4" } as File,
      metadata,
      settings: normalizeBrowserSettings({}),
      mode: "advanced",
      startTime: 0,
      endTime: 30,
      onProgress: (_value, _status, segment) => {
        if (segment?.detail) details.push(segment.detail);
      },
    }).finally(() => dateNow.mockRestore());
    expect(details.length).toBeGreaterThanOrEqual(2);
    expect(details[0]).toContain("100 frames");
    // The second event lands inside the window, so its detail is the
    // first event's string rather than a rebuild from the new frame count.
    expect(details[1]).toBe(details[0]);
    expect(details[2]).toContain("300 frames · 2.00× speed");
  });

  it.each(["compress", "advanced", "gif"] as const)(
    "blocks AV1 %s before starting a decode pass",
    async (mode) => {
      const transcode = vi.fn();
      const dispose = vi.fn(async () => undefined);
      const engine = {
        createSession: async () => ({ readVideoCodec: async () => "av1", transcode, dispose }),
      } as unknown as BrowserFfmpegEngine;
      await expect(
        exportBrowserFile({
          engine,
          file: { name: "clip.mp4" } as File,
          metadata,
          settings,
          mode,
          startTime: 0,
          endTime: 5,
        })
      ).rejects.toThrow("Browser export can’t re-encode AV1");
      expect(transcode).not.toHaveBeenCalled();
      expect(dispose).toHaveBeenCalledOnce();
    }
  );

  it("reports AV1 decode failures when codec probing returns no result", async () => {
    const transcode = vi.fn(async () => {
      throw new Error("[av1 @ 0x12] Missing Sequence Header.\n[aac @ 0x23] Error");
    });
    const engine = {
      createSession: async () => ({
        readVideoCodec: async () => null,
        transcode,
        dispose: async () => undefined,
      }),
    } as unknown as BrowserFfmpegEngine;
    await expect(
      exportBrowserFile({
        engine,
        file: { name: "clip.mp4" } as File,
        metadata,
        settings,
        mode: "advanced",
        startTime: 0,
        endTime: 5,
      })
    ).rejects.toThrow("Browser export can’t re-encode AV1");
    expect(transcode).toHaveBeenCalledOnce();
  });

  it("maps FFmpeg progress across every adaptive browser encode pass", async () => {
    const progress: number[] = [];
    let transcodeCount = 0;
    const engine = {
      transcode: async (
        _file: File,
        _argsForInput: (inputName: string) => string[],
        _outputName: string,
        onProgress?: (event: { progress: number; time: number }) => void
      ) => {
        transcodeCount += 1;
        onProgress?.({ progress: 0.5, time: 15_000_000 });
        return new Uint8Array(30 * 1024 * 1024 + 1);
      },
    } as unknown as BrowserFfmpegEngine;

    const advanced = normalizeBrowserSettings({
      mode: "advanced",
      advancedTargetSize: "20",
    });
    await expect(
      exportBrowserFile({
        engine,
        file: { name: "capture.mp4" } as File,
        metadata,
        settings: advanced,
        mode: "advanced",
        startTime: 0,
        endTime: 30,
        onProgress: (value) => progress.push(value),
      })
    ).rejects.toThrow("Could not reach the selected 20 MB target");

    expect(transcodeCount).toBe(4);
    expect(progress.some((value) => value > 0 && value < 1)).toBe(true);
    expect(progress[progress.length - 1]).toBe(1);
  });

  it("maps the encoded timestamp instead of the unreliable FFmpeg ratio", async () => {
    const progress: number[] = [];
    const engine = {
      transcode: async (
        _file: File,
        _argsForInput: (inputName: string) => string[],
        _outputName: string,
        onProgress?: (event: { progress: number; time: number }) => void
      ) => {
        onProgress?.({ progress: 0.9, time: 3_000_000 });
        return new Uint8Array(200_000);
      },
    } as unknown as BrowserFfmpegEngine;

    const advanced = normalizeBrowserSettings({ mode: "advanced", advancedTargetSize: "" });
    await exportBrowserFile({
      engine,
      file: { name: "capture.mp4" } as File,
      metadata,
      settings: advanced,
      mode: "advanced",
      startTime: 0,
      endTime: 30,
      onProgress: (value) => progress.push(value),
    });

    expect(progress[1]).toBeCloseTo(0.1);
  });

  it("reuses one prepared input across audio analysis and adaptive passes", async () => {
    const inputNames: string[] = [];
    let sessionTranscodes = 0;
    const engine = {
      createSession: async () => ({
        run: async (argsForInput: (inputName: string) => string[]) => {
          inputNames.push(
            argsForInput("input-1.mp4")[argsForInput("input-1.mp4").indexOf("-i") + 1]
          );
          return "[volumedetect] max_volume: -6.0 dB";
        },
        transcode: async (argsForInput: (inputName: string) => string[], _outputName: string) => {
          const args = argsForInput("input-1.mp4");
          inputNames.push(args[args.indexOf("-i") + 1]);
          sessionTranscodes += 1;
          return new Uint8Array(30 * 1024 * 1024 + 1);
        },
        dispose: async () => undefined,
      }),
    } as unknown as BrowserFfmpegEngine;

    await expect(
      exportBrowserFile({
        engine,
        file: { name: "capture.mp4" } as File,
        metadata,
        settings: normalizeBrowserSettings({
          mode: "advanced",
          advancedTargetSize: "20",
          audioNormalize: true,
        }),
        mode: "advanced",
        startTime: 0,
        endTime: 30,
      })
    ).rejects.toThrow("Could not reach the selected 20 MB target");

    expect(sessionTranscodes).toBe(4);
    expect(new Set(inputNames)).toEqual(new Set(["input-1.mp4"]));
  });

  it("accepts bounded custom advanced FPS values and rejects unsafe settings", () => {
    const normalized = normalizeBrowserSettings({
      resolution: "4k",
      fps: "120.5",
      crop: "javascript:",
      gifFps: 12,
    });

    expect(normalized.resolution).toBe("Native");
    expect(normalized.fps).toBe("120.5");
    expect(normalized.crop).toBe("off");
    expect(normalized.gifFps).toBe(15);
    expect(normalized.gifTargetMb).toBe(5);
    expect(normalizeBrowserSettings({ gifQualityIndex: 0 }).gifTargetMb).toBe(20);
    expect(normalizeBrowserSettings({ gifQualityIndex: 1 }).gifTargetMb).toBe(20);
    expect(normalizeBrowserSettings({ gifQualityIndex: 2 }).gifTargetMb).toBe(5);
    expect(normalizeBrowserSettings({ gifQualityIndex: 3 }).gifTargetMb).toBe(5);

    expect(normalizeBrowserSettings({ fps: "240.01" }).fps).toBe("off");
    expect(normalizeBrowserSettings({ fps: "javascript:" }).fps).toBe("off");
  });

  it("uses a faster x264 preset on mobile and keeps veryfast on desktop", () => {
    const plan = createExportPlan(metadata, settings, "compress", 2, 20);
    const desktop = buildCompressionArgs("input.mp4", "output.mp4", metadata, settings, plan, 3000);
    expect(desktop[desktop.indexOf("-preset") + 1]).toBe("veryfast");
    const mobile = buildCompressionArgs(
      "input.mp4",
      "output.mp4",
      metadata,
      settings,
      plan,
      3000,
      null,
      true
    );
    expect(mobile[mobile.indexOf("-preset") + 1]).toBe("superfast");
  });

  it("restarts the encoder and retries the attempt once when the worker stalls", async () => {
    let transcodeCalls = 0;
    let sessionCount = 0;
    const session = {
      run: async () => "[volumedetect] max_volume: -6.0 dB",
      transcode: async () => {
        transcodeCalls += 1;
        if (transcodeCalls === 1) throw new EncoderStallError("encoding the video");
        return new Uint8Array(16_000);
      },
      prepareFile: async () => undefined,
      dispose: async () => undefined,
    };
    const engine = {
      createSession: async () => {
        sessionCount += 1;
        return session;
      },
    } as unknown as BrowserFfmpegEngine;

    const statuses: string[] = [];
    const result = await exportBrowserFile({
      engine,
      file: { name: "capture.mp4" } as File,
      metadata,
      settings: normalizeBrowserSettings({
        mode: "advanced",
        advancedTargetSize: "",
        audioNormalize: true,
      }),
      mode: "advanced",
      startTime: 2,
      endTime: 20,
      onProgress: (_progress, status) => {
        statuses.push(status);
      },
    });

    expect(transcodeCalls).toBe(2);
    expect(sessionCount).toBe(2);
    expect(statuses).toContain("Encoder stalled; retrying…");
    expect(result.bytes).toBe(16_000);
  });

  it("recovers when the worker stalls during audio analysis instead of reporting a cancellation", async () => {
    let sessionCount = 0;
    const engine = {
      createSession: async () => {
        sessionCount += 1;
        const mine = sessionCount;
        return {
          run: async () => {
            if (mine === 1) throw new EncoderStallError("analyzing audio");
            return "[volumedetect] max_volume: -6.0 dB";
          },
          transcode: async () => new Uint8Array(16_000),
          prepareFile: async () => undefined,
          dispose: async () => undefined,
        };
      },
    } as unknown as BrowserFfmpegEngine;

    const result = await exportBrowserFile({
      engine,
      file: { name: "capture.mp4" } as File,
      metadata,
      settings: normalizeBrowserSettings({
        mode: "advanced",
        advancedTargetSize: "",
        audioNormalize: true,
      }),
      mode: "advanced",
      startTime: 2,
      endTime: 20,
    });

    expect(sessionCount).toBe(2);
    expect(result.bytes).toBe(16_000);
  });

  it("recovers when the worker stalls during GIF palette preparation", async () => {
    let sessionCount = 0;
    const engine = {
      createSession: async () => {
        sessionCount += 1;
        const mine = sessionCount;
        return {
          prepareFile: async () => {
            if (mine === 1) throw new EncoderStallError("building the palette");
          },
          transcode: async () => new Uint8Array(5 * 1024 * 1024 * 0.95),
          dispose: async () => undefined,
        };
      },
    } as unknown as BrowserFfmpegEngine;

    const result = await exportBrowserFile({
      engine,
      file: { name: "clip.mp4" } as File,
      metadata,
      settings: normalizeBrowserSettings({ crop: "1:1", gifTargetMb: 5 }),
      mode: "gif",
      startTime: 0,
      endTime: 10,
    });

    expect(sessionCount).toBe(2);
    expect(result.bytes).toBeGreaterThan(0);
  });

  it("rebuilds the GIF palette in the replacement worker after a render stalls", async () => {
    let sessionCount = 0;
    const palettes: string[][] = [];
    const engine = {
      createSession: async () => {
        const index = sessionCount++;
        const prepared: string[] = [];
        palettes.push(prepared);
        return {
          prepareFile: async (_args: unknown, name: string) => {
            prepared.push(name);
          },
          transcode: async (args: (input: string) => string[]) => {
            if (index === 0) throw new EncoderStallError("render stalled");
            const inputs = args("input.mp4");
            const palette = inputs[inputs.lastIndexOf("-i") + 1];
            if (!prepared.includes(palette)) throw new Error("No such palette");
            return new Uint8Array(16_000);
          },
          dispose: async () => undefined,
        };
      },
    } as unknown as BrowserFfmpegEngine;
    const result = await exportBrowserFile({
      engine,
      file: { name: "capture.mp4" } as File,
      metadata,
      settings: normalizeBrowserSettings({ mode: "gif" }),
      mode: "gif",
      startTime: 0,
      endTime: 4,
    });
    expect(palettes).toEqual([["palette-0.png"], ["palette-0.png"]]);
    expect(result.bytes).toBe(16_000);
  });

  it("surfaces the stall error instead of retrying forever", async () => {
    let transcodeCalls = 0;
    const session = {
      run: async () => "[volumedetect] max_volume: -6.0 dB",
      transcode: async () => {
        transcodeCalls += 1;
        throw new EncoderStallError("The browser encoder stopped responding while testing.");
      },
      prepareFile: async () => undefined,
      dispose: async () => undefined,
    };
    const engine = {
      createSession: async () => session,
    } as unknown as BrowserFfmpegEngine;

    await expect(
      exportBrowserFile({
        engine,
        file: { name: "capture.mp4" } as File,
        metadata,
        settings: normalizeBrowserSettings({
          mode: "advanced",
          advancedTargetSize: "",
          audioNormalize: true,
        }),
        mode: "advanced",
        startTime: 2,
        endTime: 20,
      })
    ).rejects.toThrow("stopped responding");
    // Initial attempt plus exactly one retry.
    expect(transcodeCalls).toBe(2);
  });
});
