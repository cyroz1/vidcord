import type {
  BrowserFfmpegEngine,
  BrowserFfmpegSession,
  FfmpegProgressHandler,
} from "./ffmpegEngine";
import { isEncoderStallError } from "./ffmpegEngine";
import {
  buildCompressionArgs,
  buildAudioPeakAnalysisArgs,
  buildGifArgs,
  buildGifPaletteArgs,
  buildLosslessArgs,
  buildWebpArgs,
  canSeekInputForCodec,
  createExportPlan,
  getFillBitrate,
  getRetryBitrate,
  outputFileName,
  parsePeakNormalizationGain,
  type ExportPlan,
} from "./exportPlan";
import { progressFromMediaTime } from "./browserProgress";
import {
  formatClock,
  formatFileSize,
  isMobileDevice,
  normalizeBrowserAudioTrackIndices,
  type BrowserVideoMetadata,
} from "./webMedia";
import type { BrowserMode, BrowserSettings } from "./webSettings";
import { gifOutputFormatLabel } from "../gifOutputFormat";
import { BrowserAv1ExportError, isAv1DecodeError } from "./inputCompatibility";

const SIZE_SAMPLE_MIN_DURATION_SECONDS = 120;
const SIZE_SAMPLE_DURATION_SECONDS = 4;
const GIF_SAMPLE_MIN_DURATION_SECONDS = 30;
const GIF_SAMPLE_DURATION_SECONDS = 1;
const SIZE_SAMPLE_SAFETY_MARGIN = 1.03;
const SIZE_REFINE_RATIO = 0.95;
const SIZE_UNDERSIZE_RETRY_LIMIT = 2;

export type ExportProgressSegment = {
  /** Overall progress where the current operation starts (0-1). */
  start: number;
  /** Overall progress where the current operation ends (0-1). */
  end: number;
  detail?: string;
  measured?: boolean;
};

export type ExportProgressHandler = (
  progress: number,
  status: string,
  segment?: ExportProgressSegment
) => void;

export type BrowserExportResult = {
  blob: Blob;
  fileName: string;
  bytes: number;
  wasOversized: boolean;
  normalizationSkipped: boolean;
  audioRemovedForCompatibility: boolean;
};

function extensionMimeType(extension: string): string {
  if (extension === "gif") return "image/gif";
  if (extension === "webp") return "image/webp";
  if (extension === "mov") return "video/quicktime";
  if (extension === "webm") return "video/webm";
  if (extension === "mkv") return "video/x-matroska";
  return "video/mp4";
}

function isTargetMet(bytes: number, targetSizeMb: number | null): boolean {
  return targetSizeMb === null || bytes <= targetSizeMb * 1024 * 1024;
}

export function isAudioCompatibilityError(message: string): boolean {
  // Match the failing audio line, not an unrelated video failure next to the
  // input's ordinary audio-stream description in the diagnostic log.
  return message
    .toLowerCase()
    .split("\n")
    .some(
      (line) =>
        /audio|aac|loudnorm|volumedetect|0:a|channel|sample.?fmt/.test(line) &&
        /error|failed|fail|invalid|unsupported|unknown|missing|unavailable|could not|cannot|not found|no such filter/.test(
          line
        )
    );
}

function operationProgressHandler(
  onProgress: ExportProgressHandler | undefined,
  start: number,
  end: number,
  status: string,
  durationSeconds: number,
  fullDurationSeconds?: number
): FfmpegProgressHandler {
  let lastProgress = 0;
  let lastDetail = "";
  let lastDetailAt = 0;
  return ({ progress, time, frame, speed, bytes, stage }) => {
    if (stage === "reading") {
      onProgress?.(end, "Reading encoder output…", { start, end });
      return;
    }
    const safeProgress = progressFromMediaTime(
      time,
      durationSeconds,
      progress,
      Number.isFinite(progress) ? fullDurationSeconds : undefined
    );
    const monotonicProgress = Math.max(lastProgress, Math.min(0.99, safeProgress));
    lastProgress = monotonicProgress;
    // The UI applies progress at most every 100 ms, so rebuilding the
    // detail string for every encoder event wastes most of that work.
    // Rebuild it on the same cadence and reuse the previous string for
    // events inside the window.
    const now = Date.now();
    if (now - lastDetailAt >= 100) {
      lastDetailAt = now;
      const detail = [];
      if (Number.isFinite(time) && time >= 0) {
        detail.push(
          `${formatClock(Math.min(time / 1_000_000, durationSeconds))} / ${formatClock(durationSeconds)}`
        );
      }
      if (frame && frame > 0) detail.push(`${frame.toLocaleString()} frames`);
      if (speed && speed > 0) detail.push(`${speed.toFixed(2)}× speed`);
      if (bytes && bytes > 0) detail.push(formatFileSize(bytes));
      lastDetail = detail.join(" · ");
    }
    onProgress?.(start + (end - start) * monotonicProgress, status, {
      start,
      end,
      detail: lastDetail,
      measured: monotonicProgress > 0,
    });
  };
}

export async function exportBrowserFile({
  engine,
  file,
  metadata,
  settings,
  audioTrackSelection = null,
  mode,
  startTime,
  endTime,
  fileIndex = 0,
  onProgress,
}: {
  engine: BrowserFfmpegEngine;
  file: File;
  metadata: BrowserVideoMetadata;
  settings: BrowserSettings;
  audioTrackSelection?: readonly number[] | null;
  mode: BrowserMode;
  startTime: number;
  endTime: number;
  fileIndex?: number;
  onProgress?: ExportProgressHandler;
}): Promise<BrowserExportResult> {
  const selectedAudioTrackIndices = normalizeBrowserAudioTrackIndices(
    audioTrackSelection,
    metadata,
    settings.removeAudio
  );
  const plan = createExportPlan(
    metadata,
    settings,
    mode,
    startTime,
    endTime,
    selectedAudioTrackIndices
  );
  const baseName = outputFileName(file.name, plan.outputExtension, fileIndex);
  // Keep user-facing filenames out of FFmpeg's option parser and virtual FS.
  const encodedName = `output.${plan.outputExtension}`;
  // The browser FFmpeg build is software x264 (single-threaded unless the
  // page is cross-origin isolated); phones get a faster preset so 1080p
  // exports don't take several minutes per minute of video.
  const preferFastEncode = isMobileDevice();

  const engineWithSession = engine as BrowserFfmpegEngine & {
    createSession?: (file: File) => Promise<BrowserFfmpegSession>;
  };
  let session: BrowserFfmpegSession | null = null;

  try {
    const createSession = engineWithSession.createSession;
    let stallRetries = 0;
    // One shared stall-recovery budget for every phase (analysis,
    // preflight, palette, render): a wedged worker is replaced with a
    // fresh session and the caller retries its phase once. Returns false
    // when recovery is unavailable or the budget is spent.
    const recoverFromStall = async (): Promise<boolean> => {
      if (stallRetries >= 1 || typeof createSession !== "function") return false;
      stallRetries += 1;
      await session?.dispose().catch(() => undefined);
      try {
        session = await createSession.call(engine, file);
      } catch {
        // Recovery failed too; callers rethrow the original stall error.
        return false;
      }
      return true;
    };

    if (typeof createSession === "function") {
      try {
        session = await createSession.call(engine, file);
      } catch (error: unknown) {
        if (!isEncoderStallError(error) || !(await recoverFromStall())) throw error;
      }
    }

    // Probe the actual file because playback support is separate from the
    // bundled encoder. H.264, HEVC, and VP9 can also use fast input-side
    // seeking (see canSeekInputForCodec for the per-codec rationale).
    let inputCodec: string | null = null;
    if (mode !== "lossless" && session?.readVideoCodec) {
      onProgress?.(0, "Checking video format…");
      const readInputCodec = async () => (await session?.readVideoCodec?.()) ?? null;
      try {
        inputCodec = await readInputCodec();
      } catch (error: unknown) {
        if (!isEncoderStallError(error) || !(await recoverFromStall())) throw error;
        inputCodec = await readInputCodec();
      }
      // The core only provides FFmpeg's hardware-dependent AV1 decoder.
      // The browser's playback decoder is separate from the WASM worker.
      if (inputCodec === "av1") throw new BrowserAv1ExportError();
    }
    const canSeekInput = canSeekInputForCodec(inputCodec, plan.startTime);

    // Move the trim seek ahead of the first input, keeping other inputs
    // (such as a GIF palette) and output options in their original order.
    const seekInput = (args: string[]) => {
      if (!canSeekInput || args[0] !== "-i") return args;
      const seekIndex = args.indexOf("-ss", 2);
      if (seekIndex < 0) return args;
      return [
        ...args.slice(seekIndex, seekIndex + 2),
        ...args.slice(0, seekIndex),
        ...args.slice(seekIndex + 2),
      ];
    };

    const transcodeFile = (
      argsForInput: (inputName: string) => string[],
      outputName: string,
      progressHandler?: FfmpegProgressHandler
    ) =>
      session
        ? session.transcode(
            (inputName) => seekInput(argsForInput(inputName)),
            outputName,
            progressHandler
          )
        : engine.transcode(file, argsForInput, outputName, progressHandler);
    const runFile = (
      argsForInput: (inputName: string) => string[],
      progressHandler?: FfmpegProgressHandler,
      logHandler?: (message: string) => void
    ) =>
      session
        ? session.run(
            (inputName) => seekInput(argsForInput(inputName)),
            progressHandler,
            logHandler
          )
        : engine.run(file, argsForInput, progressHandler, logHandler);
    const buildAnimatedImageArgs = (
      inputName: string,
      outputName: string,
      encodeSettings: BrowserSettings,
      encodePlan: ExportPlan,
      qualityBitrateKbps: number | null,
      paletteName?: string
    ) =>
      encodeSettings.gifOutputFormat === "webp"
        ? buildWebpArgs(
            inputName,
            outputName,
            metadata,
            encodeSettings,
            encodePlan,
            encodePlan.targetHeight ?? 480,
            qualityBitrateKbps
          )
        : buildGifArgs(
            inputName,
            outputName,
            metadata,
            encodeSettings,
            encodePlan,
            encodePlan.targetHeight ?? 480,
            qualityBitrateKbps,
            paletteName
          );

    if (mode === "lossless") {
      onProgress?.(0, "Encoding lossless trim…", { start: 0, end: 1 });
      const trim = () =>
        transcodeFile(
          (inputName) =>
            buildLosslessArgs(
              inputName,
              encodedName,
              plan.startTime,
              plan.endTime,
              settings.removeAudio
            ),
          encodedName,
          operationProgressHandler(
            onProgress,
            0,
            1,
            "Encoding lossless trim…",
            plan.selectedDuration,
            metadata.duration
          )
        );
      let bytes: Uint8Array<ArrayBuffer>;
      try {
        bytes = await trim();
      } catch (error: unknown) {
        if (!isEncoderStallError(error) || !(await recoverFromStall())) throw error;
        onProgress?.(0, "Encoder stalled; retrying lossless trim…");
        bytes = await trim();
      }
      onProgress?.(1, "Finishing export…", { start: 0, end: 1 });
      const outputBytes = bytes.byteLength;
      const blob = new Blob([bytes], { type: extensionMimeType(plan.outputExtension) });
      bytes = new Uint8Array();
      return {
        blob,
        fileName: baseName,
        bytes: outputBytes,
        wasOversized: false,
        normalizationSkipped: false,
        audioRemovedForCompatibility: false,
      };
    }

    const maximumAttempts = mode === "gif" ? 4 : plan.targetSizeMb === null ? 1 : 4;
    let bitrate = plan.bitrateKbps;
    let audioGainDb: number | null = null;
    let normalizationSkipped = false;
    let audioRemovedForCompatibility = false;
    let bestBytes: Uint8Array<ArrayBuffer> | null = null;
    let bestNormalizationSkipped = false;
    let bestAudioRemovedForCompatibility = false;
    let smallestOversizeBytes: number | null = null;
    let undersizeRetries = 0;
    let lastOversizedBytes: Uint8Array<ArrayBuffer> | null = null;

    const shouldAnalyzeAudio =
      settings.audioNormalize && selectedAudioTrackIndices.length > 0 && mode !== "gif";
    const canDropAudio = mode !== "gif" && selectedAudioTrackIndices.length > 0;
    const analysisEnd = shouldAnalyzeAudio ? 0.12 : 0;
    const preflightDuration =
      mode === "gif" ? GIF_SAMPLE_DURATION_SECONDS : SIZE_SAMPLE_DURATION_SECONDS;
    const shouldRunSizePreflight =
      plan.targetSizeMb !== null &&
      bitrate !== null &&
      plan.selectedDuration >=
        (mode === "gif" ? GIF_SAMPLE_MIN_DURATION_SECONDS : SIZE_SAMPLE_MIN_DURATION_SECONDS);
    const preflightSpan = shouldRunSizePreflight ? 0.06 : 0;
    const encodingStart = analysisEnd + preflightSpan;
    const encodingSpan = 1 - encodingStart;
    // Each pass can finish the export. Give the first pass most of the bar,
    // and use the remaining space only when a size retry is actually needed.
    const passBoundary = (passes: number) =>
      passes >= maximumAttempts ? 1 : encodingStart + encodingSpan * (1 - 0.2 ** passes);

    if (shouldAnalyzeAudio) {
      onProgress?.(0, "Analyzing audio peak…", { start: 0, end: analysisEnd });
      const attemptAnalysis = async (): Promise<number | null> => {
        const analysisLog = await runFile(
          (inputName) =>
            buildAudioPeakAnalysisArgs(
              inputName,
              plan,
              selectedAudioTrackIndices,
              canSeekInput,
              settings.audioMergeTracks
            ),
          operationProgressHandler(
            onProgress,
            0,
            analysisEnd,
            "Analyzing audio peak…",
            plan.selectedDuration,
            metadata.duration
          )
        );
        return parsePeakNormalizationGain(analysisLog);
      };
      try {
        audioGainDb = await attemptAnalysis();
      } catch (error: unknown) {
        if (String(error).toLowerCase().includes("cancel")) throw error;
        if (isEncoderStallError(error)) {
          // A stall kills the session: swallowing it here would continue
          // on a dead worker and surface a fake cancellation from the
          // next phase. Recover and retry the analysis once instead.
          if (await recoverFromStall()) {
            audioGainDb = await attemptAnalysis();
          } else {
            throw error;
          }
        } else {
          // Keep the export usable when a browser FFmpeg build cannot expose an
          // audio stream for analysis. The encode below will try loudnorm first,
          // then retry without an audio filter if that fallback is unavailable.
          audioGainDb = null;
        }
      }
      onProgress?.(analysisEnd, "Preparing encoder…", { start: analysisEnd, end: 1 });
    }

    if (shouldRunSizePreflight && bitrate !== null && plan.targetSizeMb !== null) {
      // Narrowed locals: the attempt closure below outlives this block's
      // property narrowing.
      const targetSizeMb = plan.targetSizeMb;
      const sampleDuration = Math.min(preflightDuration, plan.selectedDuration);
      const samplePlan: ExportPlan = {
        ...plan,
        endTime: plan.startTime + sampleDuration,
        selectedDuration: sampleDuration,
      };
      const preflightStart = analysisEnd;
      const preflightEnd = preflightStart + preflightSpan;
      const sampleOutputName = `size-sample.${plan.outputExtension}`;
      onProgress?.(preflightStart, "Estimating output size…", {
        start: preflightStart,
        end: preflightEnd,
      });
      let sizeAdjusted = false;
      const attemptPreflight = async (): Promise<void> => {
        // The outer guard established a non-null bitrate, but the closure
        // cannot keep that narrowing on the mutable binding.
        const currentBitrate = bitrate;
        if (currentBitrate === null) return;
        let paletteName: string | undefined;
        let sampleStart = preflightStart;
        if (mode === "gif" && settings.gifOutputFormat === "gif" && session?.prepareFile) {
          paletteName = "size-sample-palette.png";
          sampleStart = preflightStart + preflightSpan * 0.35;
          await session.prepareFile(
            (inputName) =>
              buildGifPaletteArgs(
                inputName,
                paletteName!,
                metadata,
                settings,
                samplePlan,
                bitrate,
                canSeekInput
              ),
            paletteName,
            operationProgressHandler(
              onProgress,
              preflightStart,
              sampleStart,
              `Estimating ${gifOutputFormatLabel(settings.gifOutputFormat)} size…`,
              sampleDuration,
              metadata.duration
            )
          );
        }

        onProgress?.(sampleStart, "Estimating output size…", {
          start: sampleStart,
          end: preflightEnd,
        });
        const sampleBytes = await transcodeFile(
          (inputName) =>
            mode === "gif"
              ? buildAnimatedImageArgs(
                  inputName,
                  sampleOutputName,
                  settings,
                  samplePlan,
                  currentBitrate,
                  paletteName
                )
              : buildCompressionArgs(
                  inputName,
                  sampleOutputName,
                  metadata,
                  settings,
                  samplePlan,
                  currentBitrate,
                  audioGainDb,
                  preferFastEncode,
                  selectedAudioTrackIndices
                ),
          sampleOutputName,
          operationProgressHandler(
            onProgress,
            sampleStart,
            preflightEnd,
            "Estimating output size…",
            sampleDuration,
            metadata.duration
          )
        );
        const projectedBytes = Math.ceil(
          (sampleBytes.byteLength * plan.selectedDuration * SIZE_SAMPLE_SAFETY_MARGIN) /
            sampleDuration
        );
        const targetBytes = targetSizeMb * 1024 * 1024;
        const adjustedBitrate =
          projectedBytes > targetBytes
            ? getRetryBitrate(currentBitrate, projectedBytes, targetSizeMb)
            : getFillBitrate(currentBitrate, projectedBytes, targetSizeMb, plan.sourceBitrateKbps);
        if (adjustedBitrate !== currentBitrate) {
          bitrate = adjustedBitrate;
          sizeAdjusted = true;
        }
      };
      try {
        await attemptPreflight();
      } catch (error: unknown) {
        if (String(error).toLowerCase().includes("cancel")) throw error;
        if (isEncoderStallError(error)) {
          // Same dead-session trap as the analysis phase: recover and
          // retry the preflight once, or surface the stall itself.
          if (await recoverFromStall()) {
            await attemptPreflight();
          } else {
            throw error;
          }
        }
        // Other preflight failures stay best-effort: the full encode
        // proceeds with the unadjusted bitrate.
      }
      onProgress?.(
        preflightEnd,
        sizeAdjusted
          ? "Starting full export with an adjusted size estimate…"
          : "Starting full export…",
        {
          start: preflightStart,
          end: preflightEnd,
        }
      );
    }

    for (let attempt = 0; attempt < maximumAttempts; attempt += 1) {
      const attemptLabel = attempt > 0 ? ` · size retry ${attempt}` : "";
      const attemptStart = passBoundary(attempt);
      const attemptEnd = passBoundary(attempt + 1);
      const imageLabel = gifOutputFormatLabel(settings.gifOutputFormat);
      const encodingStatus =
        mode === "gif" ? `Rendering ${imageLabel}${attemptLabel}` : `Encoding${attemptLabel}`;
      onProgress?.(attemptStart, encodingStatus, { start: attemptStart, end: attemptEnd });
      const outputName = `${attempt}-${encodedName}`;
      let paletteName: string | undefined;
      let renderStart = attemptStart;
      const preparePalette = async () => {
        if (mode !== "gif" || settings.gifOutputFormat !== "gif" || !session?.prepareFile) return;
        paletteName = `palette-${attempt}.png`;
        renderStart = attemptStart + (attemptEnd - attemptStart) * 0.4;
        onProgress?.(attemptStart, `Building ${imageLabel} palette${attemptLabel}`, {
          start: attemptStart,
          end: renderStart,
        });
        // A separate palette pass avoids buffering the entire decoded clip
        // behind palettegen's end-of-stream output in a split filter graph.
        await session.prepareFile(
          (inputName) =>
            buildGifPaletteArgs(
              inputName,
              paletteName!,
              metadata,
              settings,
              plan,
              bitrate,
              canSeekInput
            ),
          paletteName,
          operationProgressHandler(
            onProgress,
            attemptStart,
            renderStart,
            `Building ${imageLabel} palette${attemptLabel}`,
            plan.selectedDuration,
            metadata.duration
          )
        );
      };
      try {
        await preparePalette();
      } catch (error: unknown) {
        // The palette pass sits outside the transcode retry loop, so a
        // stall here needs the same recovery instead of failing the
        // export on a wedged worker.
        if (isEncoderStallError(error) && (await recoverFromStall())) {
          await preparePalette();
        } else {
          throw error;
        }
      }
      const transcode = (encodeSettings: BrowserSettings, gainDb: number | null) => {
        if (paletteName) {
          onProgress?.(renderStart, encodingStatus, { start: renderStart, end: attemptEnd });
        }
        return transcodeFile(
          (inputName) =>
            mode === "gif"
              ? buildAnimatedImageArgs(
                  inputName,
                  outputName,
                  encodeSettings,
                  plan,
                  bitrate,
                  paletteName
                )
              : buildCompressionArgs(
                  inputName,
                  outputName,
                  metadata,
                  encodeSettings,
                  plan,
                  bitrate,
                  gainDb,
                  preferFastEncode,
                  selectedAudioTrackIndices
                ),
          outputName,
          operationProgressHandler(
            onProgress,
            renderStart,
            attemptEnd,
            encodingStatus,
            plan.selectedDuration,
            metadata.duration
          )
        );
      };
      let bytes: Uint8Array<ArrayBuffer>;
      while (true) {
        const encodeSettings = {
          ...settings,
          audioNormalize: normalizationSkipped ? false : settings.audioNormalize,
          removeAudio: audioRemovedForCompatibility || settings.removeAudio,
        };
        try {
          bytes = await transcode(
            encodeSettings,
            normalizationSkipped || audioRemovedForCompatibility ? null : audioGainDb
          );
          break;
        } catch (error: unknown) {
          const errorMessage = String(error).toLowerCase();
          if (errorMessage.includes("cancel")) throw error;

          // A wedged encoder worker (phones can kill it silently under memory
          // pressure) fails the attempt loudly instead of parking the UI on
          // "Continuing…". Give it one fresh worker and retry the same
          // attempt before surfacing the error.
          if (isEncoderStallError(error) && (await recoverFromStall())) {
            onProgress?.(attemptStart, "Encoder stalled; retrying…", {
              start: attemptStart,
              end: attemptEnd,
            });
            await preparePalette();
            continue;
          }

          // Decode errors can resemble audio failures elsewhere in the same log.
          if (!bestBytes && isAv1DecodeError(errorMessage)) throw new BrowserAv1ExportError();
          const audioCompatibilityFailure = isAudioCompatibilityError(errorMessage);

          if (shouldAnalyzeAudio && audioCompatibilityFailure && !normalizationSkipped) {
            normalizationSkipped = true;
            onProgress?.(attemptStart, "Audio normalization unavailable; retrying export…", {
              start: attemptStart,
              end: attemptEnd,
            });
            continue;
          }

          if (canDropAudio && audioCompatibilityFailure && !audioRemovedForCompatibility) {
            audioRemovedForCompatibility = true;
            onProgress?.(attemptStart, "Audio track unavailable; retrying video-only export…", {
              start: attemptStart,
              end: attemptEnd,
            });
            continue;
          }

          if (bestBytes) {
            bytes = bestBytes;
            break;
          }

          throw error;
        }
      }
      onProgress?.(attemptEnd, "Checking output size…", { start: attemptStart, end: attemptEnd });

      if (isTargetMet(bytes.byteLength, plan.targetSizeMb)) {
        lastOversizedBytes = null;
        const improved = bestBytes === null || bytes.byteLength > bestBytes.byteLength;
        if (improved) {
          bestBytes = bytes;
          bestNormalizationSkipped = normalizationSkipped;
          bestAudioRemovedForCompatibility = audioRemovedForCompatibility;
        }

        if (
          improved &&
          mode !== "gif" &&
          bitrate !== null &&
          plan.targetSizeMb !== null &&
          undersizeRetries < (preferFastEncode ? 1 : SIZE_UNDERSIZE_RETRY_LIMIT) &&
          attempt + 1 < maximumAttempts &&
          bytes.byteLength <
            plan.targetSizeMb * 1024 * 1024 * (preferFastEncode ? 0.85 : SIZE_REFINE_RATIO)
        ) {
          const nextBitrate = getFillBitrate(
            bitrate,
            bytes.byteLength,
            plan.targetSizeMb,
            plan.sourceBitrateKbps
          );
          if (nextBitrate > bitrate) {
            bitrate = nextBitrate;
            undersizeRetries += 1;
            continue;
          }
        }
        break;
      }

      if (bitrate !== null && plan.targetSizeMb !== null) {
        if (mode === "gif" && bestBytes === null) lastOversizedBytes = bytes;
        smallestOversizeBytes =
          smallestOversizeBytes === null
            ? bytes.byteLength
            : Math.min(smallestOversizeBytes, bytes.byteLength);
        const nextBitrate = getRetryBitrate(bitrate, bytes.byteLength, plan.targetSizeMb);
        if (nextBitrate >= bitrate || attempt + 1 >= maximumAttempts) break;
        bitrate = nextBitrate;
      } else {
        break;
      }
    }

    onProgress?.(1, "Finishing export…", { start: 0, end: 1 });
    if (bestBytes) {
      const outputBytes = bestBytes.byteLength;
      const blob = new Blob([bestBytes], { type: extensionMimeType(plan.outputExtension) });
      bestBytes = null;
      return {
        blob,
        fileName: baseName,
        bytes: outputBytes,
        wasOversized: false,
        normalizationSkipped: bestNormalizationSkipped,
        audioRemovedForCompatibility: bestAudioRemovedForCompatibility,
      };
    }
    if (mode === "gif" && lastOversizedBytes) {
      const outputBytes = lastOversizedBytes.byteLength;
      const blob = new Blob([lastOversizedBytes], {
        type: extensionMimeType(plan.outputExtension),
      });
      return {
        blob,
        fileName: baseName,
        bytes: outputBytes,
        wasOversized: true,
        normalizationSkipped,
        audioRemovedForCompatibility,
      };
    }
    if (plan.targetSizeMb !== null && smallestOversizeBytes !== null) {
      throw new Error(
        `Could not reach the selected ${plan.targetSizeMb} MB target. The smallest attempt was ${(smallestOversizeBytes / (1024 * 1024)).toFixed(2)} MB.`
      );
    }
    throw new Error("The video export did not produce an output file.");
  } catch (error: unknown) {
    if (mode !== "lossless" && isAv1DecodeError(String(error))) {
      throw new BrowserAv1ExportError();
    }
    throw error;
  } finally {
    if (session) await session.dispose().catch(() => undefined);
  }
}
