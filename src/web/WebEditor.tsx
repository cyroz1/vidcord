import { EditorPopup, EditorSwitch } from "./EditorPopup";
import PreviewCrop from "../components/PreviewCrop";
import { drawPausedFrame } from "../previewFrame";
import {
  useCallback,
  useEffect,
  useMemo,
  useRef,
  useState,
  type ChangeEvent,
  type DragEvent,
  type SyntheticEvent,
  type MutableRefObject,
} from "react";
import {
  getAvailableCropOptions,
  formatAverageBitrate,
  formatFrameRate,
  formatVideoDuration,
} from "../videoMetadata";
import { normalizeLosslessKeyframes, snapLosslessTrimRange } from "../losslessTrim";
import { applyPreviewAudioTrackSelection, effectiveAudioTrackCount } from "../audioTracks";
import { GIF_OUTPUT_FORMATS, gifOutputFormatLabel } from "../gifOutputFormat";
import {
  isQueueItemDrag,
  moveQueueItem,
  QUEUE_ITEM_DRAG_TYPE,
  queueItemDragId,
  reorderQueueItem,
} from "../queueReordering";
import WebTrimTimeline from "./WebTrimTimeline";
import {
  GIF_PRESETS,
  getAvailableFpsOptions,
  QUALITY_PRESETS,
  RESOLUTION_OPTIONS,
  createExportPlan,
  type ExportPlan,
} from "./exportPlan";
import type { BrowserEncoderLoadProgress, BrowserFfmpegEngine } from "./ffmpegEngine";
import {
  BrowserAv1ExportError,
  describeInputPlaybackError,
  getInputCompatibility,
  isAv1DecodeError,
} from "./inputCompatibility";
import { buildKeyframeProbeArgs, parseKeyframeTimes } from "./keyframes";
import { WebExportProgress, type WebExportProgressHandle } from "./WebExportProgress";
import { formatDownloadEta, formatPassEta, progressInSegment } from "./browserProgress";
import { effectiveBrowserExportMode, shouldCopyBrowserExport } from "./webExportState";
import {
  loadBrowserSettings,
  normalizeBrowserFps,
  saveBrowserSettings,
  type BrowserMode,
  type BrowserSettings,
} from "./webSettings";
import {
  blobFromCanvas,
  downloadBlob,
  fileStem,
  formatFileSize,
  getPreviewUrl,
  isBrowserFileSizeSupported,
  isVideoFile,
  MAX_BROWSER_INPUT_LABEL,
  normalizeBrowserAudioTrackIndices,
  readVideoMetadata,
  tryCopyBlobToClipboard,
  VIDEO_FILE_ACCEPT,
  type BrowserVideoMetadata,
} from "./webMedia";
import {
  browserBatchStatusLabel,
  isBrowserBatchItemRetryable,
  type BrowserBatchItemStatus,
  type BrowserBatchQueueItem,
} from "./webBatchQueue";
import "./WebApp.css";

type Notice = { type: "success" | "error" | "warning" | "info"; message: string };

const MAX_BROWSER_BATCH_FILES = 12;
const KEYFRAME_PROBE_TIMEOUT_MS = 60_000;
const MAX_BROWSER_KEYFRAMES = 100_000;
const BROWSER_MEMORY_WARNING_BYTES = 256 * 1024 * 1024;
const SIZE_SAMPLE_SAFETY_MARGIN = 1.1;
type BrowserExportModule = typeof import("./browserExport");
function loadBrowserExportModule(): Promise<BrowserExportModule> {
  return import("./browserExport");
}

type IconName = "video" | "snapshot" | "check" | "play" | "stop";

function Icon({ name, size = 20 }: { name: IconName; size?: number }) {
  const common = {
    width: size,
    height: size,
    viewBox: "0 0 24 24",
    fill: "none",
    stroke: "currentColor",
    strokeWidth: 1.8,
    strokeLinecap: "round" as const,
    strokeLinejoin: "round" as const,
    "aria-hidden": true,
  };

  if (name === "snapshot") {
    return (
      <svg {...common}>
        <path d="M4 7h3l1.5-2h7L17 7h3v11H4Z" />
        <circle cx="12" cy="12.5" r="3.2" />
      </svg>
    );
  }
  if (name === "check") {
    return (
      <svg {...common}>
        <path d="m5 12 4 4L19 6" />
      </svg>
    );
  }
  if (name === "play") {
    return (
      <svg {...common}>
        <path d="m9 6 7 6-7 6V6Z" fill="currentColor" stroke="none" />
      </svg>
    );
  }
  if (name === "stop") {
    return (
      <svg {...common}>
        <rect x="7" y="7" width="10" height="10" rx="1.5" fill="currentColor" stroke="none" />
      </svg>
    );
  }
  return (
    <svg {...common}>
      <rect x="3" y="5" width="18" height="14" rx="3" />
      <path d="m10 9 5 3-5 3V9Z" fill="currentColor" stroke="none" />
    </svg>
  );
}

type AudioIconType = "mute" | "normalize";

function AudioIcon({ type, active }: { type: AudioIconType; active: boolean }) {
  if (type === "mute") {
    return (
      <svg
        className="web-audio-icon"
        width="13"
        height="13"
        viewBox="0 0 24 24"
        fill="none"
        stroke="currentColor"
        strokeWidth="2.2"
        strokeLinecap="round"
        strokeLinejoin="round"
        aria-hidden="true"
      >
        {active ? (
          <>
            <line x1="1" y1="1" x2="23" y2="23" />
            <path d="M9 9L6 12H2v4h4l5 4v-5.58" />
          </>
        ) : (
          <>
            <polygon points="11 5 6 9 2 9 2 15 6 15 11 19 11 5" />
            <path d="M15.54 8.46a5 5 0 0 1 0 7.07" />
          </>
        )}
      </svg>
    );
  }

  return (
    <svg
      className="web-audio-icon"
      width="13"
      height="13"
      viewBox="0 0 24 24"
      fill="none"
      stroke="currentColor"
      strokeWidth={active ? "2.5" : "2"}
      strokeLinecap="round"
      strokeLinejoin="round"
      aria-hidden="true"
    >
      {active ? (
        <>
          <line x1="3" y1="6" x2="3" y2="18" />
          <line x1="7.5" y1="3" x2="7.5" y2="21" />
          <line x1="12" y1="2" x2="12" y2="22" />
          <line x1="16.5" y1="3" x2="16.5" y2="21" />
          <line x1="21" y1="6" x2="21" y2="18" />
        </>
      ) : (
        <>
          <line x1="4" y1="10" x2="4" y2="14" />
          <line x1="9" y1="7" x2="9" y2="17" />
          <line x1="14" y1="5" x2="14" y2="19" />
          <line x1="19" y1="9" x2="19" y2="15" />
        </>
      )}
    </svg>
  );
}

type WebAudioActionsProps = {
  removeAudio: boolean;
  audioNormalize: boolean;
  audioAvailable?: boolean;
  disabled?: boolean;
  onRemoveAudioChange: (value: boolean) => void;
  onAudioNormalizeChange: (value: boolean) => void;
};

function WebAudioActions({
  removeAudio,
  audioNormalize,
  audioAvailable = true,
  disabled = false,
  onRemoveAudioChange,
  onAudioNormalizeChange,
}: WebAudioActionsProps) {
  const audioMuted = audioAvailable && removeAudio;
  const audioNormalized = audioAvailable && audioNormalize && !removeAudio;

  return (
    <div className="web-audio-actions" role="group" aria-label="Audio controls">
      <button
        type="button"
        className={`web-audio-button web-mute-button${audioMuted ? " active" : ""}`}
        title={
          audioAvailable ? (removeAudio ? "Unmute audio" : "Mute audio") : "No audio track detected"
        }
        aria-label={
          audioAvailable ? (removeAudio ? "Unmute audio" : "Mute audio") : "No audio track detected"
        }
        aria-pressed={audioMuted}
        disabled={disabled || !audioAvailable}
        onClick={() => onRemoveAudioChange(!removeAudio)}
      >
        <AudioIcon type="mute" active={audioMuted} />
      </button>
      <button
        type="button"
        className={`web-audio-button web-normalize-button${audioNormalized ? " active" : ""}`}
        title={
          !audioAvailable
            ? "No audio track detected"
            : removeAudio
              ? "Audio is muted"
              : "Peak-normalize audio so its highest sample peak reaches 0 dB"
        }
        aria-label={audioAvailable ? "Peak-normalize audio to 0 dB" : "No audio track detected"}
        aria-pressed={audioNormalized}
        disabled={disabled || removeAudio || !audioAvailable}
        onClick={() => onAudioNormalizeChange(!audioNormalize)}
      >
        <AudioIcon type="normalize" active={audioNormalized} />
      </button>
    </div>
  );
}

function formatMetadata(metadata: BrowserVideoMetadata): string {
  const frameRate =
    typeof metadata.frameRate === "number" &&
    Number.isFinite(metadata.frameRate) &&
    metadata.frameRate > 0
      ? formatFrameRate(metadata.frameRate)
      : null;
  const codecValue = metadata.codec.trim();
  const codec = codecValue && codecValue.toLowerCase() !== "unknown" ? codecValue : "Browser media";
  const bitrate =
    Number.isFinite(metadata.bitrateKbps) && metadata.bitrateKbps > 0
      ? `~${formatAverageBitrate(metadata.bitrateKbps)} average`
      : "Bitrate unavailable";
  const duration =
    Number.isFinite(metadata.duration) && metadata.duration > 0
      ? formatVideoDuration(metadata.duration)
      : "Duration unavailable";
  return [`${metadata.width}×${metadata.height}`, frameRate, codec, bitrate, duration]
    .filter((value): value is string => value !== null)
    .join(" · ");
}

function browserModeLabel(mode: BrowserMode): string {
  if (mode === "advanced") return "Advanced";
  if (mode === "lossless") return "Lossless Trim";
  if (mode === "gif") return "GIF";
  return "Compress";
}

export type PageDropHandler = (files: readonly File[]) => void;
export type PendingPageDrop = { id: number; files: readonly File[] };

type WebEditorProps = {
  dropHandlerRef: MutableRefObject<PageDropHandler | null>;
  pendingDrop: PendingPageDrop | null;
  onPendingDropHandled: (dropId: number) => void;
};

export default function WebEditor({
  dropHandlerRef,
  pendingDrop,
  onPendingDropHandled,
}: WebEditorProps) {
  const [settings, setSettings] = useState<BrowserSettings>(() => loadBrowserSettings());
  const settingsRef = useRef(settings);
  const [queueItems, setQueueItems] = useState<BrowserBatchQueueItem[]>([]);
  const [activeFileIndex, setActiveFileIndex] = useState(0);
  const [queueStatuses, setQueueStatuses] = useState<Record<number, BrowserBatchItemStatus>>({});
  const [previewUrl, setPreviewUrl] = useState<string | null>(null);
  const [inputCompatibility] = useState(() => {
    const media = document.createElement("video");
    return getInputCompatibility((type) => media.canPlayType(type));
  });
  const [previewError, setPreviewError] = useState<string | null>(null);
  const [previewFrameReady, setPreviewFrameReady] = useState(false);
  const [metadata, setMetadata] = useState<BrowserVideoMetadata | null>(null);
  const [audioTrackSelection, setAudioTrackSelection] = useState<number[] | null>(null);
  const [metadataLoading, setMetadataLoading] = useState(false);
  const [startTime, setStartTime] = useState(0);
  const [endTime, setEndTime] = useState(0);
  const [losslessKeyframes, setLosslessKeyframes] = useState<number[]>([]);
  const [losslessKeyframesLoading, setLosslessKeyframesLoading] = useState(false);
  const [losslessKeyframeError, setLosslessKeyframeError] = useState<string | null>(null);
  const [mixerOpen, setMixerOpen] = useState(false);
  const [previewSound, setPreviewSound] = useState(true);
  const [previewPlaying, setPreviewPlaying] = useState(false);
  const pausedFrameRef = useRef<HTMLCanvasElement>(null);
  const [loopPlayback, setLoopPlayback] = useState(false);
  const [dragging, setDragging] = useState(false);
  const [notice, setNotice] = useState<Notice | null>(null);
  const [isExporting, setIsExporting] = useState(false);
  const [wasmLoading, setWasmLoading] = useState(false);
  const [encoderPreloading, setEncoderPreloading] = useState(false);
  const [lastExport, setLastExport] = useState<{ name: string; bytes: number } | null>(null);
  // Export progress lives in the WebExportProgress panel's own state and
  // is updated through this handle, so progress events never re-render
  // the editor body.
  const progressPanelRef = useRef<WebExportProgressHandle | null>(null);
  const fileInputRef = useRef<HTMLInputElement>(null);
  const videoRef = useRef<HTMLVideoElement>(null);
  const pendingPreviewSeekRef = useRef<{ source: string; time: number } | null>(null);
  const playbackTimeRef = useRef<HTMLSpanElement>(null);
  const loadGenerationRef = useRef(0);
  const keyframeProbeGenerationRef = useRef(0);
  const keyframeCacheRef = useRef(new WeakMap<File, number[]>());
  const metadataCacheRef = useRef(new WeakMap<File, BrowserVideoMetadata>());
  const exportCancelledRef = useRef(false);
  const exportControllerRef = useRef<AbortController | null>(null);
  const exportProgressRef = useRef(0);
  const exportFileProgressRef = useRef(0);
  const exportUiUpdatedAtRef = useRef(0);
  const exportUiStatusRef = useRef<{ status: string; index: number } | null>(null);
  const exportSegmentRef = useRef<{
    itemId: number;
    status: string;
    start: number;
    end: number;
    startedAt: number;
  } | null>(null);
  const encoderLoadSampleRef = useRef<{
    bytes: number;
    startedAt: number;
    updatedAt: number;
  } | null>(null);
  const encoderWarmupStartedRef = useRef(false);
  const componentMountedRef = useRef(true);
  const engineRef = useRef<BrowserFfmpegEngine | null>(null);
  const [draggedQueueItemId, setDraggedQueueItemId] = useState<number | null>(null);
  const [dragOverQueueItemId, setDragOverQueueItemId] = useState<number | null>(null);

  const files = useMemo(() => queueItems.map((item) => item.file), [queueItems]);
  const activeFile = files[activeFileIndex] ?? null;
  const batchMode = files.length > 1;
  const activeMode: BrowserMode | "batch" = batchMode ? "batch" : settings.mode;
  const exportMode = effectiveBrowserExportMode(activeMode);
  // WebM can have audio even when the browser exposes no track list.
  // Use the same fallback for the mixer, preview and Advanced export.
  const browserAudioTracks = useMemo(
    () =>
      metadata?.audioTracks?.length
        ? metadata.audioTracks
        : metadata?.hasAudio
          ? [{ index: 0, label: "Track 1", language: "", sizeBytes: undefined }]
          : [],
    [metadata]
  );
  const selectedAudioTrackIndices = useMemo(
    () =>
      metadata
        ? normalizeBrowserAudioTrackIndices(
            activeMode === "advanced"
              ? (audioTrackSelection ?? browserAudioTracks.map((t) => t.index))
              : activeMode === "lossless"
                ? [0]
                : null,
            metadata
          )
        : [],
    [activeMode, audioTrackSelection, browserAudioTracks, metadata]
  );
  const previewAudioTrackIndices = useMemo(
    () =>
      !previewSound || activeMode === "gif" || settings.removeAudio
        ? []
        : selectedAudioTrackIndices,
    [activeMode, selectedAudioTrackIndices, settings.removeAudio, previewSound]
  );
  const duration = metadata?.duration ?? 0;
  const cropOptions = useMemo(
    () =>
      getAvailableCropOptions(
        batchMode ? undefined : (metadata?.displayWidth ?? metadata?.width),
        batchMode ? undefined : (metadata?.displayHeight ?? metadata?.height)
      ),
    [batchMode, metadata?.displayHeight, metadata?.displayWidth, metadata?.height, metadata?.width]
  );
  const standardFpsOptions = useMemo(
    () => getAvailableFpsOptions(metadata?.frameRate),
    [metadata?.frameRate]
  );
  const plan = useMemo<ExportPlan | null>(
    () =>
      metadata
        ? createExportPlan(
            metadata,
            settings,
            exportMode,
            startTime,
            endTime || metadata.duration,
            selectedAudioTrackIndices
          )
        : null,
    [endTime, exportMode, metadata, selectedAudioTrackIndices, settings, startTime]
  );
  const selectedQuality = QUALITY_PRESETS[settings.qualityIndex] ?? QUALITY_PRESETS[0];
  const estimatedBrowserOutputBytes = batchMode
    ? selectedQuality.sizeMb * 1024 * 1024
    : !metadata || !plan
      ? 0
      : activeMode === "lossless" || plan.bitrateKbps === null
        ? metadata.sizeBytes * (plan.selectedDuration / Math.max(metadata.duration, 0.1))
        : (plan.bitrateKbps +
            (settings.removeAudio
              ? 0
              : 128 *
                effectiveAudioTrackCount(
                  selectedAudioTrackIndices.length,
                  settings.audioMergeTracks
                ))) *
          125 *
          plan.selectedDuration *
          SIZE_SAMPLE_SAFETY_MARGIN;
  const showBrowserMemoryWarning = estimatedBrowserOutputBytes >= BROWSER_MEMORY_WARNING_BYTES;
  const showNotice = useCallback((type: Notice["type"], message: string) => {
    setNotice({ type, message });
  }, []);

  const updateEncoderLoadProgress = useCallback(
    (loadProgress: BrowserEncoderLoadProgress, signal?: AbortSignal) => {
      if (!componentMountedRef.current || signal?.aborted) return;
      const panel = progressPanelRef.current;
      if (loadProgress.stage === "starting") {
        panel?.setEncoderLoad(null);
        panel?.setStatus("Starting the local browser encoder…");
        panel?.setEta("Preparing encoder…");
        return;
      }

      const { loadedBytes, totalBytes } = loadProgress;
      const now = Date.now();
      if (!encoderLoadSampleRef.current || loadedBytes < encoderLoadSampleRef.current.bytes) {
        encoderLoadSampleRef.current = { bytes: loadedBytes, startedAt: now, updatedAt: 0 };
      }
      const sample = encoderLoadSampleRef.current;
      if (now - sample.updatedAt < 100 && loadedBytes !== totalBytes) return;
      sample.updatedAt = now;
      const percent =
        totalBytes && totalBytes > 0
          ? Math.max(0, Math.min(100, (loadedBytes / totalBytes) * 100))
          : null;
      panel?.setEncoderLoad(percent);
      panel?.setStatus(
        totalBytes && totalBytes > 0
          ? `Downloading encoder · ${formatFileSize(loadedBytes)} of ${formatFileSize(totalBytes)}`
          : `Downloading encoder · ${formatFileSize(loadedBytes)}`
      );
      panel?.setEta(
        totalBytes && totalBytes > 0
          ? formatDownloadEta(loadedBytes, totalBytes, sample.bytes, now - sample.startedAt)
          : "ETA: estimating…"
      );
    },
    []
  );

  const resetExportFeedback = useCallback((clearQueue = true) => {
    setLastExport(null);
    if (clearQueue) setQueueStatuses({});
    exportProgressRef.current = 0;
    exportUiUpdatedAtRef.current = 0;
    exportUiStatusRef.current = null;
    exportSegmentRef.current = null;
    progressPanelRef.current?.reset();
  }, []);

  const readCachedMetadata = useCallback(
    async (file: File, signal?: AbortSignal): Promise<BrowserVideoMetadata> => {
      signal?.throwIfAborted();
      const cached = metadataCacheRef.current.get(file);
      if (cached) return cached;

      const nextMetadata = await readVideoMetadata(file, signal);
      signal?.throwIfAborted();
      metadataCacheRef.current.set(file, nextMetadata);
      return nextMetadata;
    },
    []
  );

  useEffect(() => {
    settingsRef.current = settings;
    const timeout = window.setTimeout(() => saveBrowserSettings(settings), 250);
    return () => window.clearTimeout(timeout);
  }, [settings]);

  useEffect(() => {
    setAudioTrackSelection(null);
  }, [activeFile]);

  useEffect(() => {
    applyPreviewAudioTrackSelection(videoRef.current, previewAudioTrackIndices);
  }, [previewAudioTrackIndices]);

  useEffect(() => {
    if (!notice) return;
    const timeout = window.setTimeout(() => setNotice(null), 7000);
    return () => window.clearTimeout(timeout);
  }, [notice]);

  useEffect(() => {
    if (!isExporting) return;

    const updateEta = () => {
      const segment = exportSegmentRef.current;
      if (segment === null) return;
      progressPanelRef.current?.setEta(
        formatPassEta({
          passPercent: exportProgressRef.current,
          fileProgress: exportFileProgressRef.current,
          elapsedMs: Date.now() - segment.startedAt,
        })
      );
    };

    updateEta();
    const interval = window.setInterval(updateEta, 500);
    return () => window.clearInterval(interval);
  }, [isExporting]);

  useEffect(() => {
    componentMountedRef.current = true;
    return () => {
      componentMountedRef.current = false;
      exportCancelledRef.current = true;
      exportControllerRef.current?.abort();
      engineRef.current?.dispose();
    };
  }, []);

  useEffect(() => {
    const file = activeFile;
    const generation = ++loadGenerationRef.current;
    if (!file) {
      setPreviewUrl(null);
      setPreviewFrameReady(false);
      pendingPreviewSeekRef.current = null;
      if (pausedFrameRef.current) pausedFrameRef.current.hidden = true;
      setPreviewError(null);
      setMetadata(null);
      setMetadataLoading(false);
      setStartTime(0);
      setEndTime(0);
      setPreviewPlaying(false);
      return;
    }

    const url = getPreviewUrl(file);
    const controller = new AbortController();
    setPreviewUrl(url);
    setPreviewFrameReady(false);
    pendingPreviewSeekRef.current = null;
    if (pausedFrameRef.current) pausedFrameRef.current.hidden = true;
    setPreviewError(null);
    setMetadata(null);
    setMetadataLoading(true);
    setPreviewPlaying(false);
    void readCachedMetadata(file, controller.signal)
      .then((nextMetadata) => {
        if (generation !== loadGenerationRef.current) return;
        setMetadata(nextMetadata);
        setStartTime(0);
        setEndTime(nextMetadata.duration);
      })
      .catch((error: unknown) => {
        if (generation === loadGenerationRef.current) {
          const message = error instanceof Error ? error.message : String(error);
          setPreviewError(message);
          setEndTime(0);
        }
      })
      .finally(() => {
        if (generation === loadGenerationRef.current) setMetadataLoading(false);
      });

    return () => {
      loadGenerationRef.current += 1;
      controller.abort();
      URL.revokeObjectURL(url);
    };
  }, [activeFile, readCachedMetadata]);

  useEffect(() => {
    if (
      !activeFile ||
      !isBrowserFileSizeSupported(activeFile) ||
      !metadata ||
      metadataLoading ||
      encoderWarmupStartedRef.current
    ) {
      return;
    }

    const existingEngine = engineRef.current;
    if (existingEngine?.isLoaded) {
      encoderWarmupStartedRef.current = true;
      return;
    }

    encoderWarmupStartedRef.current = true;
    setEncoderPreloading(true);
    progressPanelRef.current?.setEncoderLoad(null);

    void loadBrowserExportModule()
      .then(({ BrowserFfmpegEngine }) => {
        if (!componentMountedRef.current) return null;
        const engine = engineRef.current ?? new BrowserFfmpegEngine();
        engineRef.current = engine;
        return engine.load().then(() => engine);
      })
      .then((engine) => {
        if (!engine || !componentMountedRef.current) return;
        setEncoderPreloading(false);
      })
      .catch(() => {
        if (!componentMountedRef.current) return;
        setEncoderPreloading(false);
        encoderWarmupStartedRef.current = false;
      });
  }, [activeFile, batchMode, metadata, metadataLoading]);

  const patchSettings = useCallback(
    (patch: Partial<BrowserSettings>) => {
      const next = { ...settingsRef.current, ...patch };
      settingsRef.current = next;
      setSettings(next);
      resetExportFeedback();
    },
    [resetExportFeedback]
  );

  const setBrowserRemoveAudio = useCallback(
    (removeAudio: boolean) => {
      patchSettings({
        removeAudio,
      });
    },
    [patchSettings]
  );

  const setBrowserAudioNormalize = useCallback(
    (audioNormalize: boolean) => {
      patchSettings({ audioNormalize });
    },
    [patchSettings]
  );

  useEffect(() => {
    if (!batchMode && settings.mode === "lossless") return;
    if (settings.crop !== "off" && !cropOptions.some((option) => option.value === settings.crop)) {
      patchSettings({ crop: "off" });
    }
  }, [batchMode, cropOptions, patchSettings, settings.crop, settings.mode]);

  useEffect(() => {
    const generation = ++keyframeProbeGenerationRef.current;
    const canProbe = settings.mode === "lossless" && !batchMode && activeFile && duration > 0;

    if (!canProbe) {
      setLosslessKeyframes([]);
      setLosslessKeyframesLoading(false);
      setLosslessKeyframeError(null);
      setWasmLoading(false);
      return;
    }

    const cached = keyframeCacheRef.current.get(activeFile);
    if (cached) {
      setLosslessKeyframes(cached);
      setLosslessKeyframesLoading(false);
      setLosslessKeyframeError(null);
      setWasmLoading(false);
      return;
    }

    const file = activeFile;
    const discoveredKeyframes: number[] = [];
    let engine: BrowserFfmpegEngine | null = null;
    let probeRunning = true;
    let probeLimitError: string | null = null;
    setLosslessKeyframes([]);
    setLosslessKeyframesLoading(true);
    setLosslessKeyframeError(null);
    setWasmLoading(true);
    progressPanelRef.current?.setEncoderLoad(null);
    progressPanelRef.current?.setStatus("Preparing Lossless Trim…");
    progressPanelRef.current?.setEta("Finding keyframes…");

    void loadBrowserExportModule()
      .then(({ BrowserFfmpegEngine }) => {
        if (generation !== keyframeProbeGenerationRef.current) return null;
        const nextEngine = engineRef.current ?? new BrowserFfmpegEngine();
        engine = nextEngine;
        engineRef.current = nextEngine;
        return nextEngine.run(
          file,
          buildKeyframeProbeArgs,
          undefined,
          (message) => {
            discoveredKeyframes.push(...parseKeyframeTimes(message, duration));
            if (discoveredKeyframes.length > MAX_BROWSER_KEYFRAMES) {
              probeLimitError =
                "This video has too many keyframes for browser Lossless Trim. Use the desktop app.";
              nextEngine.cancel();
            }
          },
          KEYFRAME_PROBE_TIMEOUT_MS
        );
      })
      .then((result) => {
        if (result === null) return;
        if (generation !== keyframeProbeGenerationRef.current) return;
        const keyframes = normalizeLosslessKeyframes(discoveredKeyframes, duration);
        if (keyframes.length === 0) {
          throw new Error("The browser could not find any source keyframes.");
        }
        keyframeCacheRef.current.set(file, keyframes);
        setLosslessKeyframes(keyframes);
        setLosslessKeyframesLoading(false);
        setLosslessKeyframeError(null);
      })
      .catch((error: unknown) => {
        if (generation !== keyframeProbeGenerationRef.current) return;
        const diagnostic = String(error);
        const message =
          probeLimitError ??
          (isAv1DecodeError(diagnostic)
            ? "The browser could not read the AV1 keyframes. Use Lossless Trim in the desktop app."
            : diagnostic);
        setLosslessKeyframes([]);
        setLosslessKeyframesLoading(false);
        setLosslessKeyframeError(message);
        showNotice("error", `Lossless Trim unavailable: ${message}`);
      })
      .finally(() => {
        probeRunning = false;
        if (generation === keyframeProbeGenerationRef.current) {
          setWasmLoading(false);
          progressPanelRef.current?.setStatus("Ready");
          progressPanelRef.current?.setEta("Ready");
        }
      });

    return () => {
      if (generation === keyframeProbeGenerationRef.current) {
        keyframeProbeGenerationRef.current += 1;
        if (probeRunning) engine?.cancel();
      }
    };
  }, [activeFile, batchMode, duration, settings.mode, showNotice]);

  const selectMode = useCallback(
    (mode: BrowserMode) => {
      if (batchMode) return;
      patchSettings(
        mode === "compress" &&
          !standardFpsOptions.some((option) => option.value === settingsRef.current.fps)
          ? { mode, fps: "off" }
          : { mode }
      );
    },
    [batchMode, patchSettings, standardFpsOptions]
  );

  const acceptFiles = useCallback(
    (candidateFiles: readonly File[]) => {
      const videoCandidates = candidateFiles.filter(isVideoFile);
      const supportedVideoCandidates = videoCandidates.filter(isBrowserFileSizeSupported);
      const nextFiles = supportedVideoCandidates.slice(0, MAX_BROWSER_BATCH_FILES);
      if (nextFiles.length === 0) {
        showNotice(
          "warning",
          videoCandidates.some((file) => !isBrowserFileSizeSupported(file))
            ? `Browser exports support video files up to ${MAX_BROWSER_INPUT_LABEL}.`
            : "Choose a video file that the browser can read."
        );
        return;
      }
      const skippedReasons: string[] = [];
      if (videoCandidates.some((file) => !isBrowserFileSizeSupported(file))) {
        skippedReasons.push(
          `some files exceed the ${MAX_BROWSER_INPUT_LABEL} browser export limit`
        );
      }
      if (candidateFiles.some((file) => !isVideoFile(file))) {
        skippedReasons.push("some selections are not video files");
      }
      if (supportedVideoCandidates.length > nextFiles.length) {
        skippedReasons.push(`only the first ${MAX_BROWSER_BATCH_FILES} videos can be queued`);
      }
      if (skippedReasons.length > 0) {
        showNotice("warning", `Some selections were skipped because ${skippedReasons.join("; ")}.`);
      }
      setQueueItems(nextFiles.map((file, id) => ({ id, file })));
      setActiveFileIndex(0);
      resetExportFeedback();
    },
    [resetExportFeedback, showNotice]
  );

  useEffect(() => {
    if (!pendingDrop) return;
    acceptFiles(pendingDrop.files);
    onPendingDropHandled(pendingDrop.id);
  }, [acceptFiles, onPendingDropHandled, pendingDrop]);

  const handleFileInput = useCallback(
    (event: ChangeEvent<HTMLInputElement>) => {
      const input = event.currentTarget;
      const selectedFiles = Array.from(input.files ?? []);
      input.value = "";
      acceptFiles(selectedFiles);
    },
    [acceptFiles]
  );

  const handleDrop = useCallback(
    (event: DragEvent<HTMLElement>) => {
      event.preventDefault();
      event.stopPropagation();
      setDragging(false);
      if (isExporting) return;
      acceptFiles(Array.from(event.dataTransfer.files));
    },
    [acceptFiles, isExporting]
  );

  const handlePageDrop = useCallback(
    (files: readonly File[]) => {
      setDragging(false);
      if (isExporting) return;
      acceptFiles(files);
    },
    [acceptFiles, isExporting]
  );

  useEffect(() => {
    dropHandlerRef.current = handlePageDrop;
    return () => {
      if (dropHandlerRef.current === handlePageDrop) {
        dropHandlerRef.current = null;
      }
    };
  }, [dropHandlerRef, handlePageDrop]);

  const removeQueuedFile = useCallback(
    (fileIndex: number) => {
      if (isExporting || fileIndex < 0 || fileIndex >= queueItems.length) return;
      const nextItems = queueItems.filter((_, index) => index !== fileIndex);
      setQueueItems(nextItems);
      setActiveFileIndex((currentIndex) => {
        if (nextItems.length === 0) return 0;
        if (fileIndex < currentIndex) return currentIndex - 1;
        if (fileIndex === currentIndex) return Math.min(currentIndex, nextItems.length - 1);
        return currentIndex;
      });
      resetExportFeedback(false);
    },
    [isExporting, queueItems, resetExportFeedback]
  );

  const updateQueueOrder = useCallback(
    (nextItems: BrowserBatchQueueItem[]) => {
      const activeItem = queueItems[activeFileIndex];
      setQueueItems(nextItems);
      if (activeItem) {
        const nextActiveIndex = nextItems.findIndex((item) => item.id === activeItem.id);
        if (nextActiveIndex >= 0) setActiveFileIndex(nextActiveIndex);
      }
    },
    [activeFileIndex, queueItems]
  );

  const moveQueuedFile = useCallback(
    (itemId: number, direction: "up" | "down") => {
      if (isExporting) return;
      const nextItems = moveQueueItem(queueItems, itemId, direction);
      if (nextItems.every((item, index) => item.id === queueItems[index]?.id)) return;
      updateQueueOrder(nextItems);
    },
    [isExporting, queueItems, updateQueueOrder]
  );

  const reorderQueuedFile = useCallback(
    (draggedItemId: number, targetItemId: number) => {
      if (isExporting) return;
      const nextItems = reorderQueueItem(queueItems, draggedItemId, targetItemId);
      if (nextItems.every((item, index) => item.id === queueItems[index]?.id)) return;
      updateQueueOrder(nextItems);
    },
    [isExporting, queueItems, updateQueueOrder]
  );

  const clearQueueDragState = useCallback(() => {
    setDraggedQueueItemId(null);
    setDragOverQueueItemId(null);
  }, []);

  const seekTo = useCallback(
    (time: number) => {
      const next = Math.max(0, Math.min(time, duration));
      if (previewUrl) {
        pendingPreviewSeekRef.current = { source: previewUrl, time: next };
      }
      setPreviewFrameReady(false);
      const video = videoRef.current;
      if (
        video &&
        previewUrl &&
        video.readyState >= 1 &&
        (video.currentSrc === previewUrl || video.src === previewUrl)
      ) {
        try {
          if (Math.abs(video.currentTime - next) <= 0.001) {
            pendingPreviewSeekRef.current = null;
            setPreviewFrameReady(
              (video.currentSrc || video.src) === previewUrl &&
                !video.seeking &&
                video.readyState >= 2 &&
                video.videoWidth > 0 &&
                video.videoHeight > 0
            );
          } else {
            if (pausedFrameRef.current) pausedFrameRef.current.hidden = true;
            video.currentTime = next;
          }
        } catch {
          // Keep the target until this preview element's metadata is ready.
        }
      }
    },
    [duration, previewUrl]
  );

  const applyPendingPreviewSeek = useCallback(
    (video: HTMLVideoElement) => {
      const pending = pendingPreviewSeekRef.current;
      if (!pending || pending.source !== previewUrl || video.readyState < 1) return;
      if (video.src !== pending.source && video.currentSrc !== pending.source) return;
      const target =
        Number.isFinite(video.duration) && video.duration >= 0
          ? Math.min(pending.time, video.duration)
          : pending.time;
      if (target !== pending.time) pendingPreviewSeekRef.current = { ...pending, time: target };
      if (Math.abs(video.currentTime - target) <= 0.001) {
        pendingPreviewSeekRef.current = null;
        return;
      }
      try {
        video.currentTime = target;
      } catch {
        // Retry from loadeddata/canplay if the WebView still rejects the seek.
      }
    },
    [previewUrl]
  );

  const syncPreviewFrameReady = useCallback(
    (video: HTMLVideoElement) => {
      const pending = pendingPreviewSeekRef.current;
      const pendingReached =
        !pending ||
        pending.source !== previewUrl ||
        Math.abs(video.currentTime - pending.time) <= 0.001;
      if (pendingReached && pending?.source === previewUrl) pendingPreviewSeekRef.current = null;
      const source = video.currentSrc || video.src;
      setPreviewFrameReady(
        Boolean(
          previewUrl &&
          source === previewUrl &&
          pendingReached &&
          !video.seeking &&
          video.readyState >= 2 &&
          video.videoWidth > 0 &&
          video.videoHeight > 0
        )
      );
    },
    [previewUrl]
  );

  useEffect(() => {
    const video = videoRef.current;
    if (!video) return;
    applyPendingPreviewSeek(video);
    syncPreviewFrameReady(video);
  }, [applyPendingPreviewSeek, previewUrl, syncPreviewFrameReady]);

  const capturePausedPreviewFrame = useCallback(() => {
    const video = videoRef.current;
    if (!video || video.currentSrc !== previewUrl) return;
    if (pausedFrameRef.current) drawPausedFrame(video, pausedFrameRef.current);
  }, [previewUrl]);

  const snapTrimRange = useCallback(
    (requestedStart: number, requestedEnd: number) => {
      if (settings.mode !== "lossless" || losslessKeyframes.length === 0) {
        return { start: requestedStart, end: requestedEnd };
      }
      return (
        snapLosslessTrimRange(requestedStart, requestedEnd, duration, losslessKeyframes) ?? {
          start: requestedStart,
          end: requestedEnd,
        }
      );
    },
    [duration, losslessKeyframes, settings.mode]
  );

  const applyTrimRange = useCallback(
    (requestedStart: number, requestedEnd: number, playheadTime?: number) => {
      const safeDuration = Math.max(duration, 0);
      const safeStart = Math.max(0, Math.min(requestedStart, safeDuration));
      const safeEnd = Math.max(safeStart, Math.min(requestedEnd, safeDuration));
      const nextRange = snapTrimRange(safeStart, safeEnd);
      resetExportFeedback();
      if (
        (Math.abs(nextRange.start - startTime) > 0.001 ||
          Math.abs(nextRange.end - endTime) > 0.001) &&
        videoRef.current &&
        !videoRef.current.paused
      ) {
        videoRef.current.pause();
        setPreviewPlaying(false);
      }
      setStartTime(nextRange.start);
      setEndTime(nextRange.end);

      if (typeof playheadTime === "number") {
        const requestedPlayhead = Math.max(0, Math.min(playheadTime, safeDuration));
        const playheadAtStart = Math.abs(requestedPlayhead - safeStart) <= 0.001;
        const playheadAtEnd = Math.abs(requestedPlayhead - safeEnd) <= 0.001;
        seekTo(
          playheadAtStart ? nextRange.start : playheadAtEnd ? nextRange.end : requestedPlayhead
        );
      }
    },
    [duration, endTime, resetExportFeedback, seekTo, snapTrimRange, startTime]
  );

  useEffect(() => {
    if (settings.mode !== "lossless" || losslessKeyframes.length === 0 || duration <= 0) return;

    const requestedEnd = endTime || duration;
    const snapped = snapLosslessTrimRange(startTime, requestedEnd, duration, losslessKeyframes);
    if (!snapped) return;
    if (
      Math.abs(snapped.start - startTime) <= 0.0005 &&
      Math.abs(snapped.end - requestedEnd) <= 0.0005
    ) {
      return;
    }
    setStartTime(snapped.start);
    setEndTime(snapped.end);
    seekTo(snapped.start);
  }, [duration, endTime, losslessKeyframes, seekTo, settings.mode, startTime]);

  const handleSnapshot = useCallback(async () => {
    const video = videoRef.current;
    if (!video || !activeFile) return;
    try {
      const crop = settings.mode === "lossless" ? "off" : settings.crop;
      const blob = await blobFromCanvas(video, crop);
      const name = `${fileStem(activeFile.name)}-snapshot.png`;
      downloadBlob(blob, name);
      showNotice("success", `${name} downloaded.`);
    } catch (error: unknown) {
      showNotice("error", String(error));
    }
  }, [activeFile, settings.crop, settings.mode, showNotice]);

  const togglePreviewPlayback = useCallback(() => {
    const video = videoRef.current;
    if (!video || !metadata) return;

    const selectedEnd = endTime || duration;
    if (selectedEnd <= startTime) return;

    if (!video.paused) {
      video.pause();
      setPreviewPlaying(false);
      return;
    }

    if (video.currentTime < startTime || video.currentTime >= selectedEnd - 0.05) {
      if (previewUrl) pendingPreviewSeekRef.current = { source: previewUrl, time: startTime };
      try {
        video.currentTime = startTime;
      } catch {
        // The preview element may still be loading its metadata.
      }
    }
    void video
      .play()
      .then(() => setPreviewPlaying(true))
      .catch(() => setPreviewPlaying(false));
  }, [duration, endTime, metadata, previewUrl, startTime]);

  const handleVideoEnded = useCallback(() => {
    const video = videoRef.current;
    if (!video) {
      setPreviewPlaying(false);
      return;
    }
    if (loopPlayback && video && metadata && endTime > startTime) {
      video.currentTime = startTime;
      void video.play().catch(() => setPreviewPlaying(false));
      return;
    }
    capturePausedPreviewFrame();
    setPreviewPlaying(false);
  }, [capturePausedPreviewFrame, endTime, loopPlayback, metadata, startTime]);

  const startExport = useCallback(
    async (retryItemIds?: readonly number[]) => {
      if (files.length === 0 || exportControllerRef.current) return;
      const retryIds = retryItemIds ? new Set(retryItemIds) : null;
      const selectedItems = retryIds
        ? queueItems.filter(
            (item) => retryIds.has(item.id) && isBrowserBatchItemRetryable(queueStatuses[item.id])
          )
        : queueItems;
      if (selectedItems.length === 0) {
        showNotice("info", "There are no failed or cancelled browser batch items to retry.");
        return;
      }
      if (!batchMode && !metadata) {
        showNotice("warning", "Wait for the video details to finish loading.");
        return;
      }
      if (exportMode === "lossless") {
        if (losslessKeyframesLoading) {
          showNotice("info", "Preparing Lossless Trim. Finding keyframes for this video.");
          return;
        }
        if (losslessKeyframes.length === 0) {
          showNotice(
            "error",
            losslessKeyframeError ??
              "Lossless Trim is unavailable because keyframe discovery failed."
          );
          return;
        }
      }

      if (
        showBrowserMemoryWarning &&
        !window.confirm(
          `Output ${formatFileSize(estimatedBrowserOutputBytes)} may use more memory and freeze or fail. Continue?`
        )
      ) {
        return;
      }

      exportCancelledRef.current = false;
      const controller = new AbortController();
      exportControllerRef.current = controller;
      videoRef.current?.pause();
      setIsExporting(true);
      setWasmLoading(true);
      encoderLoadSampleRef.current = null;
      exportProgressRef.current = 0;
      exportUiUpdatedAtRef.current = 0;
      exportUiStatusRef.current = null;
      exportSegmentRef.current = null;
      progressPanelRef.current?.setEncoderLoad(null);
      progressPanelRef.current?.setProgress(0);
      progressPanelRef.current?.setStatus("Loading the local browser encoder…");
      progressPanelRef.current?.setEta("Preparing encoder…");
      progressPanelRef.current?.setMeasured(false);
      progressPanelRef.current?.setDetail("");
      setLastExport(null);
      const exportSettings =
        batchMode && !standardFpsOptions.some((option) => option.value === settings.fps)
          ? { ...settings, fps: "off" }
          : settings;
      setQueueStatuses((current) => {
        if (!retryIds) return {};
        const next = { ...current };
        for (const item of selectedItems) next[item.id] = "queued";
        return next;
      });
      let downloadedCount = 0;
      let copied = false;

      try {
        const { BrowserFfmpegEngine, exportBrowserFile } = await loadBrowserExportModule();
        if (exportCancelledRef.current) throw new Error("Export cancelled.");
        const engine = engineRef.current ?? new BrowserFfmpegEngine();
        engineRef.current = engine;
        await engine.load((loadProgress: BrowserEncoderLoadProgress) =>
          updateEncoderLoadProgress(loadProgress, controller.signal)
        );
        controller.signal.throwIfAborted();
        setWasmLoading(false);
        progressPanelRef.current?.setEncoderLoad(null);
        let completed = 0;
        let failed = 0;
        let av1Failed = 0;
        let oversized = false;
        let normalizationSkipped = false;
        let audioRemovedForCompatibility = false;
        const totalFiles = selectedItems.length;
        for (let index = 0; index < totalFiles; index += 1) {
          if (exportCancelledRef.current) throw new Error("Export cancelled.");
          const item = selectedItems[index];
          const file = item.file;
          setQueueStatuses((current) => ({ ...current, [item.id]: "encoding" }));
          try {
            const fileMetadata =
              activeFile === file && metadata
                ? metadata
                : await readCachedMetadata(file, controller.signal);
            controller.signal.throwIfAborted();
            const fileStart = batchMode ? 0 : startTime;
            const fileEnd = batchMode ? fileMetadata.duration : endTime;
            progressPanelRef.current?.setStatus(
              totalFiles > 1
                ? `Encoding ${index + 1} of ${totalFiles} · ${file.name}`
                : `Encoding ${file.name}`
            );
            // A finished earlier file must not leave its ETA label behind.
            progressPanelRef.current?.setEta("ETA: estimating…");
            progressPanelRef.current?.setDetail("");
            progressPanelRef.current?.setMeasured(false);
            exportSegmentRef.current = null;
            const result = await exportBrowserFile({
              engine,
              file,
              metadata: fileMetadata,
              settings: exportSettings,
              audioTrackSelection: batchMode ? null : selectedAudioTrackIndices,
              mode: exportMode,
              startTime: fileStart,
              endTime: fileEnd,
              fileIndex: index,
              onProgress: (value, status, segment) => {
                if (controller.signal.aborted) return;
                const fileProgress = Number.isFinite(value) ? Math.max(0, Math.min(1, value)) : 0;
                // The bar tracks the whole export, while ETA follows the
                // current operation segment such as one encoding pass.
                const segmentStart = segment && Number.isFinite(segment.start) ? segment.start : 0;
                const segmentEnd =
                  segment && Number.isFinite(segment.end) && segment.end > segmentStart
                    ? segment.end
                    : 1;
                const passProgress = progressInSegment(fileProgress, segmentStart, segmentEnd);
                const now = Date.now();
                // Segment identity is compared field by field so events
                // inside the throttle window below build no strings at all.
                const currentSegment = exportSegmentRef.current;
                if (
                  currentSegment?.itemId !== item.id ||
                  currentSegment?.status !== status ||
                  currentSegment?.start !== segmentStart ||
                  currentSegment?.end !== segmentEnd
                ) {
                  exportSegmentRef.current = {
                    itemId: item.id,
                    status,
                    start: segmentStart,
                    end: segmentEnd,
                    startedAt: now,
                  };
                }
                const passPercent = passProgress * 100;
                // Reserve the last 5% of each file's share for output checks
                // and browser delivery. This keeps a completed encode pass
                // from showing 100% while the export is still running.
                const exportPercent = ((index + fileProgress * 0.95) / totalFiles) * 100;
                exportProgressRef.current = passPercent;
                exportFileProgressRef.current = fileProgress;
                const statusChanged =
                  exportUiStatusRef.current?.status !== status ||
                  exportUiStatusRef.current?.index !== index;
                if (
                  statusChanged ||
                  segment?.firstSpeed ||
                  now - exportUiUpdatedAtRef.current >= 100 ||
                  passProgress >= 1
                ) {
                  exportUiUpdatedAtRef.current = now;
                  exportUiStatusRef.current = { status, index };
                  const nextStatus =
                    totalFiles > 1 ? `${status} · ${index + 1}/${totalFiles}` : status;
                  const panel = progressPanelRef.current;
                  panel?.setProgress((previous) => Math.max(previous, exportPercent));
                  panel?.setMeasured(segment?.measured ?? false);
                  panel?.setDetail(segment?.detail ?? "");
                  panel?.setStatus(nextStatus);
                  panel?.setEta(
                    formatPassEta({
                      passPercent,
                      fileProgress,
                      elapsedMs: now - (exportSegmentRef.current?.startedAt ?? now),
                    })
                  );
                }
              },
            });
            if (exportCancelledRef.current) throw new Error("Export cancelled.");
            downloadBlob(result.blob, result.fileName);
            downloadedCount += 1;
            if (shouldCopyBrowserExport(exportMode, batchMode)) {
              copied = await tryCopyBlobToClipboard(result.blob);
            }
            if (exportCancelledRef.current) throw new Error("Export cancelled.");
            setLastExport({ name: result.fileName, bytes: result.bytes });
            oversized = oversized || result.wasOversized;
            normalizationSkipped = normalizationSkipped || result.normalizationSkipped;
            audioRemovedForCompatibility =
              audioRemovedForCompatibility || result.audioRemovedForCompatibility;
            completed += 1;
            setQueueStatuses((current) => ({
              ...current,
              [item.id]: result.wasOversized ? "above-target" : "downloaded",
            }));
          } catch (error: unknown) {
            if (controller.signal.aborted || !batchMode) throw error;
            failed += 1;
            if (error instanceof BrowserAv1ExportError) av1Failed += 1;
            setQueueStatuses((current) => ({ ...current, [item.id]: "failed" }));
          }
          // Each completed file advances the batch bar after its browser
          // download has been handed off.
          progressPanelRef.current?.setProgress(((index + 1) / totalFiles) * 100);
        }
        exportProgressRef.current = 100;
        progressPanelRef.current?.setProgress(100);
        progressPanelRef.current?.setEta("Complete");
        progressPanelRef.current?.setStatus(
          failed > 0
            ? `${completed} downloaded · ${failed} failed`
            : oversized
              ? "Downloaded · target could not be reached"
              : audioRemovedForCompatibility
                ? "Downloaded · audio removed for compatibility"
                : normalizationSkipped
                  ? "Downloaded · audio normalization skipped"
                  : copied
                    ? "Downloaded and copied to clipboard"
                    : "Downloaded successfully"
        );
        const warnings = [
          av1Failed > 0 &&
            `${av1Failed} AV1 ${av1Failed === 1 ? "file requires" : "files require"} the desktop app for compression.`,
          failed > av1Failed &&
            `${failed - av1Failed} could not be exported. Retry the failed items or try them in the desktop app.`,
          oversized && "Some outputs are still above the selected size target.",
          audioRemovedForCompatibility &&
            "Audio was removed from exports whose source audio could not be encoded in the browser.",
          normalizationSkipped &&
            "Audio normalization was skipped where the source audio filter was unavailable.",
        ]
          .filter(Boolean)
          .join(" ");
        showNotice(
          completed === 0 ? "error" : warnings ? "warning" : "success",
          `${completed} ${completed === 1 ? "file" : "files"} downloaded. ${warnings || "Processing stayed on this device."}`
        );
      } catch (error: unknown) {
        if (exportCancelledRef.current) {
          progressPanelRef.current?.setStatus("Cancelled");
          setQueueStatuses((current) => {
            const next = { ...current };
            for (const item of selectedItems) {
              const status = next[item.id];
              if (!status || status === "queued" || status === "encoding") {
                next[item.id] = "cancelled";
              }
            }
            return next;
          });
          progressPanelRef.current?.setEta("Cancelled");
          showNotice(
            "info",
            downloadedCount > 0
              ? `Export cancelled. ${downloadedCount} ${downloadedCount === 1 ? "file was" : "files were"} downloaded before cancellation.`
              : "Export cancelled. No files were downloaded."
          );
        } else {
          progressPanelRef.current?.setStatus("Export failed");
          progressPanelRef.current?.setEta("Unavailable");
          showNotice("error", error instanceof Error ? error.message : String(error));
        }
      } finally {
        exportControllerRef.current = null;
        setIsExporting(false);
        setWasmLoading(false);
        progressPanelRef.current?.setEncoderLoad(null);
      }
    },
    [
      activeFile,
      batchMode,
      endTime,
      exportMode,
      files,
      losslessKeyframeError,
      losslessKeyframes,
      losslessKeyframesLoading,
      estimatedBrowserOutputBytes,
      metadata,
      selectedAudioTrackIndices,
      queueItems,
      queueStatuses,
      readCachedMetadata,
      settings,
      showNotice,
      showBrowserMemoryWarning,
      standardFpsOptions,
      startTime,
      updateEncoderLoadProgress,
    ]
  );

  const retryBrowserBatchItem = useCallback(
    (itemId: number) => {
      if (isExporting) return;
      const item = queueItems.find((candidate) => candidate.id === itemId);
      if (!item || !isBrowserBatchItemRetryable(queueStatuses[item.id])) return;
      void startExport([itemId]);
    },
    [isExporting, queueItems, queueStatuses, startExport]
  );

  const retryFailedBrowserBatchItems = useCallback(() => {
    if (isExporting) return;
    const retryableIds = queueItems
      .filter((item) => isBrowserBatchItemRetryable(queueStatuses[item.id]))
      .map((item) => item.id);
    if (retryableIds.length > 0) void startExport(retryableIds);
  }, [isExporting, queueItems, queueStatuses, startExport]);

  const cancelExport = useCallback(() => {
    if (!isExporting) return;
    exportCancelledRef.current = true;
    exportControllerRef.current?.abort(new Error("Export cancelled."));
    progressPanelRef.current?.setStatus("Cancelling…");
    engineRef.current?.cancel();
  }, [isExporting]);

  const checkSelectionEnd = useCallback(
    (video: HTMLVideoElement) => {
      const stop = endTime || duration;
      if (video.paused || video.seeking || stop <= startTime || video.currentTime < stop) return;
      if (loopPlayback) video.currentTime = startTime;
      else {
        video.pause();
        video.currentTime = stop;
        setPreviewPlaying(false);
      }
    },
    [duration, endTime, startTime, loopPlayback]
  );

  // timeupdate alone can arrive a quarter second after a trim boundary.
  useEffect(() => {
    if (!previewPlaying || !endTime || endTime >= duration) return;
    let id = 0;
    const tick = () => {
      const video = videoRef.current;
      if (!video || video.paused) return;
      checkSelectionEnd(video);
      id = requestAnimationFrame(tick);
    };
    id = requestAnimationFrame(tick);
    return () => cancelAnimationFrame(id);
  }, [previewPlaying, endTime, duration, checkSelectionEnd]);

  const handleVideoTimeUpdate = useCallback(
    (event: SyntheticEvent<HTMLVideoElement>) => {
      const video = event.currentTarget;
      syncPreviewFrameReady(video);
      const playbackTimeText = playbackTimeRef.current?.firstChild;
      if (playbackTimeText) {
        const currentTime = Number.isFinite(video.currentTime) ? video.currentTime : 0;
        playbackTimeText.nodeValue = `${currentTime.toFixed(1)}s / ${duration.toFixed(1)}s`;
      }
      checkSelectionEnd(video);
    },
    [duration, checkSelectionEnd, syncPreviewFrameReady]
  );

  const standardFps = standardFpsOptions.some((option) => option.value === settings.fps)
    ? settings.fps
    : "off";
  const retryableBatchCount = batchMode
    ? queueItems.filter((item) => isBrowserBatchItemRetryable(queueStatuses[item.id])).length
    : 0;
  const actionLabel = batchMode
    ? `Export ${files.length} videos`
    : activeMode === "gif"
      ? `Create ${gifOutputFormatLabel(settings.gifOutputFormat)}`
      : activeMode === "lossless"
        ? "Trim without re-encoding"
        : plan?.targetSizeMb
          ? `Compress to ${plan.targetSizeMb} MB`
          : "Export video";
  const outputSummary = batchMode
    ? `${files.length} videos · ${selectedQuality.label}`
    : plan
      ? plan.summary
      : "Choose a video to preview the export";
  return (
    <>
      <section className="web-hero web-demo-section" aria-labelledby="web-demo-title">
        <div className="web-hero-copy">
          <h2 id="web-demo-title">Compress a file quickly in your browser.</h2>
          <p className="web-hero-lede">
            Try the no-install demo when you only need a quick export. Your file stays on this
            device while FFmpeg WebAssembly creates a browser download.
          </p>
          <div className="web-hero-actions">
            <a className="button button-compact" href="#desktop-app">
              <span className="portfolio-ui__button-face">See the full desktop workflow</span>
            </a>
          </div>
          <details
            className="web-input-compatibility"
            onToggle={(event) => {
              if (event.currentTarget.open) {
                event.currentTarget
                  .querySelector(".web-input-compatibility-panel")
                  ?.scrollIntoView({ block: "nearest", behavior: "instant" });
              }
            }}
            onKeyDown={(event) => {
              if (event.key !== "Escape" || !event.currentTarget.open) return;
              event.currentTarget.open = false;
              event.currentTarget.querySelector("summary")?.focus();
            }}
          >
            <summary>Input codec compatibility</summary>
            <div className="web-input-compatibility-panel">
              <strong>Browser export support</strong>
              <p>
                Supported means this browser reports playback support and vidcord can convert the
                listed profile to H.264 video or AAC audio. Use the desktop app to re-encode AV1.
              </p>
              <dl>
                {inputCompatibility.map(({ label, status }) => (
                  <div key={label}>
                    <dt>{label}</dt>
                    <dd>{status}</dd>
                  </div>
                ))}
              </dl>
            </div>
          </details>
        </div>

        <div
          className="web-editor-column"
          onFocusCapture={(event) => {
            const field = event.target;
            if (
              field instanceof HTMLInputElement &&
              (field.type === "number" || ["numeric", "decimal"].includes(field.inputMode))
            )
              field.select();
          }}
        >
          <section
            className={`web-import-bar${dragging ? " dragging" : ""}${activeFile ? " has-file" : ""}`}
            onDragEnter={(event) => {
              event.preventDefault();
              setDragging(true);
            }}
            onDragLeave={(event) => {
              if (event.currentTarget === event.target) setDragging(false);
            }}
            onDrop={handleDrop}
          >
            <input
              ref={fileInputRef}
              className="web-hidden-input"
              type="file"
              accept={VIDEO_FILE_ACCEPT}
              multiple
              disabled={isExporting}
              onChange={handleFileInput}
            />
            {activeFile ? (
              <button
                type="button"
                className="web-file-row"
                onClick={() => fileInputRef.current?.click()}
                disabled={isExporting}
                aria-label={`Change selected video, ${activeFile.name}`}
              >
                <span className="web-file-icon">
                  <Icon name="video" size={20} />
                </span>
                <div className="web-file-copy">
                  <strong title={activeFile.name}>
                    {batchMode ? `${files.length} videos selected` : activeFile.name}
                  </strong>
                  <span>
                    {batchMode
                      ? "Batch mode · one profile for every full-duration video"
                      : metadata
                        ? formatMetadata(metadata)
                        : metadataLoading
                          ? "Reading video…"
                          : "Video details unavailable"}
                  </span>
                </div>
                <span className="web-link-button" aria-hidden="true">
                  Change…
                </span>
              </button>
            ) : (
              <button
                type="button"
                className="web-drop-button"
                onClick={() => fileInputRef.current?.click()}
              >
                <span className="web-drop-label">Drag a video here or click Browse</span>
                <span className="web-browse-button" aria-hidden="true">
                  Browse File
                </span>
              </button>
            )}
          </section>

          <div className="web-workspace">
            <section className="web-controls-panel" aria-label="Export controls">
              <div className="web-mode-tabs" role="group" aria-label="Export mode">
                {(["compress", "advanced", "lossless", "gif"] as BrowserMode[]).map((mode) => (
                  <button
                    type="button"
                    aria-pressed={activeMode === mode}
                    className={activeMode === mode ? "active" : ""}
                    disabled={batchMode || isExporting}
                    key={mode}
                    onClick={() => selectMode(mode)}
                  >
                    {mode === "lossless" ? (
                      <>
                        <span className="web-mode-tab-full">{browserModeLabel(mode)}</span>
                        <span className="web-mode-tab-compact">Lossless</span>
                      </>
                    ) : (
                      browserModeLabel(mode)
                    )}
                  </button>
                ))}
                <button
                  type="button"
                  className={batchMode ? "active batch-tab" : "batch-tab"}
                  aria-pressed={batchMode}
                  disabled={!batchMode || isExporting}
                >
                  Batch
                </button>
              </div>

              {(activeMode === "compress" || activeMode === "batch") && (
                <div className="web-settings-grid web-standard-grid">
                  <label className="web-field">
                    <span>Discord target</span>
                    <select
                      value={settings.qualityIndex}
                      disabled={isExporting}
                      onChange={(event) =>
                        patchSettings({ qualityIndex: Number(event.target.value) })
                      }
                    >
                      {QUALITY_PRESETS.map((preset, index) => (
                        <option value={index} key={preset.label}>
                          {preset.label}
                        </option>
                      ))}
                    </select>
                  </label>
                  <label className="web-field">
                    <span>Crop</span>
                    <select
                      value={settings.crop}
                      disabled={isExporting}
                      onChange={(event) => patchSettings({ crop: event.target.value })}
                    >
                      {cropOptions.map((option) => (
                        <option value={option.value} key={option.value}>
                          {option.label}
                        </option>
                      ))}
                    </select>
                  </label>
                  <label className="web-field">
                    <span>FPS</span>
                    <select
                      value={standardFps}
                      disabled={isExporting}
                      onChange={(event) => patchSettings({ fps: event.target.value })}
                    >
                      {standardFpsOptions.map((option) => (
                        <option value={option.value} key={option.value}>
                          {option.label}
                        </option>
                      ))}
                    </select>
                  </label>
                  <WebAudioActions
                    removeAudio={settings.removeAudio}
                    audioNormalize={settings.audioNormalize}
                    audioAvailable={batchMode ? undefined : metadata?.hasAudio}
                    disabled={isExporting}
                    onRemoveAudioChange={setBrowserRemoveAudio}
                    onAudioNormalizeChange={setBrowserAudioNormalize}
                  />
                </div>
              )}

              {activeMode === "advanced" && (
                <div className="web-settings-grid web-advanced-grid">
                  <label className="web-field">
                    <span>Size (MB)</span>
                    <input
                      type="number"
                      min="0.1"
                      step="0.1"
                      inputMode="decimal"
                      value={settings.advancedTargetSize}
                      placeholder="Source"
                      disabled={isExporting}
                      onChange={(event) =>
                        patchSettings({ advancedTargetSize: event.target.value })
                      }
                    />
                  </label>
                  <label className="web-field">
                    <span>Resolution</span>
                    <select
                      value={settings.resolution}
                      disabled={isExporting}
                      onChange={(event) => patchSettings({ resolution: event.target.value })}
                    >
                      {RESOLUTION_OPTIONS.map((option) => (
                        <option value={option} key={option}>
                          {option}
                        </option>
                      ))}
                    </select>
                  </label>
                  <label className="web-field">
                    <span>Crop</span>
                    <select
                      value={settings.crop}
                      disabled={isExporting}
                      onChange={(event) => patchSettings({ crop: event.target.value })}
                    >
                      {cropOptions.map((option) => (
                        <option value={option.value} key={option.value}>
                          {option.label}
                        </option>
                      ))}
                    </select>
                  </label>
                  <label className="web-field">
                    <span>FPS</span>
                    <input
                      type="number"
                      min="0.1"
                      max="240"
                      step="1"
                      inputMode="decimal"
                      value={settings.fps === "off" ? "" : settings.fps}
                      placeholder="Off"
                      disabled={isExporting}
                      onChange={(event) => patchSettings({ fps: event.target.value })}
                      onBlur={() =>
                        patchSettings({ fps: normalizeBrowserFps(settingsRef.current.fps) })
                      }
                    />
                  </label>
                  <button
                    type="button"
                    className="web-audio-button mixer-trigger"
                    title="Audio mixer"
                    aria-label="Audio mixer"
                    aria-haspopup="dialog"
                    disabled={isExporting}
                    onClick={() => setMixerOpen(true)}
                  >
                    <svg
                      width="21"
                      height="21"
                      viewBox="0 0 24 24"
                      fill="none"
                      stroke="currentColor"
                      strokeWidth="2"
                      strokeLinecap="round"
                      aria-hidden="true"
                    >
                      <path d="M3 6h18M3 12h18M3 18h18" />
                      <g fill="currentColor">
                        <circle cx="9" cy="6" r="1.8" />
                        <circle cx="15" cy="12" r="1.8" />
                        <circle cx="8" cy="18" r="1.8" />
                      </g>
                    </svg>
                  </button>
                </div>
              )}
              {activeMode === "advanced" && mixerOpen && (
                <EditorPopup title="Audio mixer" onClose={() => setMixerOpen(false)}>
                  <EditorSwitch
                    label="Mute audio"
                    checked={settings.removeAudio}
                    onChange={setBrowserRemoveAudio}
                  />
                  {!metadata ? (
                    <p>Open a video to choose and mix its audio tracks.</p>
                  ) : !metadata.hasAudio ? (
                    <p>This video has no audio tracks.</p>
                  ) : (
                    <fieldset className="editor-mix" disabled={settings.removeAudio || isExporting}>
                      <EditorSwitch
                        label="Normalize volume"
                        checked={settings.audioNormalize}
                        onChange={setBrowserAudioNormalize}
                      />
                      {browserAudioTracks.length > 1 && (
                        <EditorSwitch
                          label="Mix selected tracks into one"
                          checked={settings.audioMergeTracks}
                          disabled={selectedAudioTrackIndices.length < 2}
                          onChange={(audioMergeTracks) => patchSettings({ audioMergeTracks })}
                        />
                      )}
                      <strong>Audio tracks</strong>
                      <p>
                        {settings.removeAudio
                          ? "Muted in Compress and Advanced. Your selection is saved."
                          : browserAudioTracks.length > 1 &&
                              typeof HTMLMediaElement !== "undefined" &&
                              !("audioTracks" in HTMLMediaElement.prototype)
                            ? "Preview uses the browser’s default track. Export uses your selection."
                            : "Preview plays the first selected track."}
                      </p>
                      {browserAudioTracks.map((track) => (
                        <EditorSwitch
                          key={track.index}
                          label={track.label}
                          detail={
                            track.sizeBytes && duration
                              ? Math.round((track.sizeBytes * 8) / duration / 1000) + " kbps"
                              : track.language || undefined
                          }
                          checked={selectedAudioTrackIndices.includes(track.index)}
                          onChange={(checked) => {
                            const selection = browserAudioTracks
                              .map((t) => t.index)
                              .filter((index) =>
                                index === track.index
                                  ? checked
                                  : selectedAudioTrackIndices.includes(index)
                              );
                            if (!selection.length) {
                              setBrowserRemoveAudio(true);
                              return;
                            }
                            setAudioTrackSelection(selection);
                            resetExportFeedback();
                          }}
                        />
                      ))}
                    </fieldset>
                  )}
                </EditorPopup>
              )}

              {activeMode === "gif" && (
                <div className="web-settings-grid web-gif-grid">
                  <label className="web-field">
                    <span>Output format</span>
                    <select
                      value={settings.gifOutputFormat}
                      disabled={isExporting}
                      onChange={(event) =>
                        patchSettings({
                          gifOutputFormat: event.target.value === "webp" ? "webp" : "gif",
                        })
                      }
                    >
                      {GIF_OUTPUT_FORMATS.map((format) => (
                        <option value={format.value} key={format.value}>
                          {format.label} (.{format.extension})
                        </option>
                      ))}
                    </select>
                  </label>
                  <label className="web-field">
                    <span>Target size</span>
                    <select
                      value={settings.gifTargetMb}
                      disabled={isExporting}
                      onChange={(event) =>
                        patchSettings({
                          gifTargetMb: Number(event.target.value) as BrowserSettings["gifTargetMb"],
                        })
                      }
                    >
                      {GIF_PRESETS.map((preset) => (
                        <option value={preset.sizeMb} key={preset.label}>
                          {preset.label}
                        </option>
                      ))}
                    </select>
                  </label>
                  <label className="web-field">
                    <span>FPS</span>
                    <select
                      value={settings.gifFps}
                      disabled={isExporting}
                      onChange={(event) => patchSettings({ gifFps: Number(event.target.value) })}
                    >
                      {[15, 30, 50].map((fps) => (
                        <option value={fps} key={fps}>
                          {fps}
                        </option>
                      ))}
                    </select>
                  </label>
                  <label className="web-field">
                    <span>Crop</span>
                    <select
                      value={settings.crop}
                      disabled={isExporting}
                      onChange={(event) => patchSettings({ crop: event.target.value })}
                    >
                      {cropOptions.map((option) => (
                        <option value={option.value} key={option.value}>
                          {option.label}
                        </option>
                      ))}
                    </select>
                  </label>
                </div>
              )}

              {activeMode === "lossless" && (
                <div className="web-lossless-note">
                  <span className="web-lossless-settings-hint">
                    Copies the original video at keyframes; audio removal does not re-encode.
                  </span>
                  <button
                    type="button"
                    className={`web-lossless-audio-toggle${settings.removeAudio && metadata?.hasAudio !== false ? " active" : ""}`}
                    title={
                      metadata?.hasAudio === false
                        ? "No audio track detected"
                        : settings.removeAudio
                          ? "Keep audio"
                          : "Remove audio tracks"
                    }
                    aria-label={
                      metadata?.hasAudio === false
                        ? "No audio track detected"
                        : settings.removeAudio
                          ? "Keep audio"
                          : "Remove audio tracks"
                    }
                    aria-pressed={settings.removeAudio && metadata?.hasAudio !== false}
                    disabled={isExporting || metadata?.hasAudio === false}
                    onClick={() => setBrowserRemoveAudio(!settings.removeAudio)}
                  >
                    <AudioIcon
                      type="mute"
                      active={settings.removeAudio && metadata?.hasAudio !== false}
                    />
                    <span>
                      {metadata?.hasAudio === false
                        ? "No audio track"
                        : settings.removeAudio
                          ? "Audio removed"
                          : "Keep audio"}
                    </span>
                  </button>
                </div>
              )}

              {batchMode ? (
                <section className="web-queue-panel" aria-labelledby="web-queue-title">
                  <div className="web-section-heading">
                    <div>
                      <span className="web-section-label">Batch queue</span>
                      <strong id="web-queue-title">{files.length} videos</strong>
                    </div>
                    <div className="web-queue-heading-actions">
                      <span className="web-queue-note">Same profile · full duration</span>
                      {retryableBatchCount > 0 && (
                        <button
                          type="button"
                          className="web-queue-retry-all"
                          onClick={retryFailedBrowserBatchItems}
                          disabled={isExporting}
                          aria-label={`Retry ${retryableBatchCount} unsuccessful browser batch item${retryableBatchCount === 1 ? "" : "s"}`}
                        >
                          Retry{" "}
                          {retryableBatchCount === 1 ? "item" : `${retryableBatchCount} items`}
                        </button>
                      )}
                    </div>
                  </div>
                  <ol className="web-queue-list" aria-label="Browser batch queue">
                    {queueItems.map((item, index) => {
                      const file = item.file;
                      const status = queueStatuses[item.id];
                      const retryable = isBrowserBatchItemRetryable(status);
                      return (
                        <li
                          key={item.id}
                          className={`${index === activeFileIndex ? "active" : ""}${
                            draggedQueueItemId === item.id ? " dragging" : ""
                          }${dragOverQueueItemId === item.id ? " drag-over" : ""}`}
                          draggable={!isExporting}
                          onDragStart={(event) => {
                            if (isExporting) return;
                            setDraggedQueueItemId(item.id);
                            if (event.dataTransfer) {
                              event.dataTransfer.effectAllowed = "move";
                              event.dataTransfer.setData(QUEUE_ITEM_DRAG_TYPE, String(item.id));
                            }
                          }}
                          onDragOver={(event) => {
                            if (isExporting) return;
                            // Only internal queue drags are reorder
                            // targets; foreign drags (files, text) fall
                            // through to the page-level import handler.
                            if (!isQueueItemDrag(event.dataTransfer?.types)) return;
                            event.preventDefault();
                            if (event.dataTransfer) event.dataTransfer.dropEffect = "move";
                            if (draggedQueueItemId !== item.id) setDragOverQueueItemId(item.id);
                          }}
                          onDrop={(event) => {
                            if (isExporting) return;
                            const sourceId = queueItemDragId(
                              event.dataTransfer,
                              draggedQueueItemId
                            );
                            if (sourceId === null) return;
                            event.preventDefault();
                            event.stopPropagation();
                            if (sourceId !== item.id) {
                              reorderQueuedFile(sourceId, item.id);
                            }
                            clearQueueDragState();
                          }}
                          onDragEnd={clearQueueDragState}
                        >
                          <button
                            type="button"
                            className="web-queue-item"
                            disabled={isExporting}
                            onClick={() => {
                              setActiveFileIndex(index);
                            }}
                          >
                            <span className="web-queue-index">{index + 1}</span>
                            <span
                              className="web-queue-drag-handle"
                              aria-hidden="true"
                              title="Drag to reorder"
                            >
                              ⋮⋮
                            </span>
                            <span className="web-queue-name" title={file.name}>
                              {file.name}
                            </span>
                            <span className="web-queue-size">
                              {status ? browserBatchStatusLabel(status) : formatFileSize(file.size)}
                            </span>
                          </button>
                          <span className="web-queue-controls">
                            <button
                              type="button"
                              className="web-queue-move"
                              onClick={() => moveQueuedFile(item.id, "up")}
                              disabled={isExporting || index === 0}
                              aria-label={`Move ${file.name} up in queue`}
                              title="Move up"
                            >
                              ↑
                            </button>
                            <button
                              type="button"
                              className="web-queue-move"
                              onClick={() => moveQueuedFile(item.id, "down")}
                              disabled={isExporting || index === queueItems.length - 1}
                              aria-label={`Move ${file.name} down in queue`}
                              title="Move down"
                            >
                              ↓
                            </button>
                            {retryable && (
                              <button
                                type="button"
                                className="web-queue-retry"
                                onClick={() => retryBrowserBatchItem(item.id)}
                                disabled={isExporting}
                                aria-label={`Retry ${file.name}`}
                                title="Retry this item"
                              >
                                Retry
                              </button>
                            )}
                            <button
                              type="button"
                              className="web-queue-remove"
                              onClick={() => removeQueuedFile(index)}
                              disabled={isExporting}
                              aria-label={`Remove ${file.name} from queue`}
                              title="Remove from queue"
                            >
                              ×
                            </button>
                          </span>
                        </li>
                      );
                    })}
                  </ol>
                </section>
              ) : (
                <section className="web-preview-panel" aria-label="Video preview">
                  <div className="web-preview-frame">
                    {previewUrl && !previewError ? (
                      <>
                        <PreviewCrop crop={settings.mode === "lossless" ? "off" : settings.crop}>
                          <video
                            ref={videoRef}
                            src={previewUrl}
                            loop={loopPlayback && startTime === 0 && endTime >= duration}
                            muted={settings.removeAudio || previewAudioTrackIndices.length === 0}
                            playsInline
                            preload="metadata"
                            onTimeUpdate={handleVideoTimeUpdate}
                            onSeeking={() => setPreviewFrameReady(false)}
                            onSeeked={(event) => {
                              handleVideoTimeUpdate(event);
                              if (!previewPlaying) capturePausedPreviewFrame();
                            }}
                            onLoadedData={(event) => {
                              applyPendingPreviewSeek(event.currentTarget);
                              applyPreviewAudioTrackSelection(
                                event.currentTarget,
                                previewAudioTrackIndices
                              );
                              syncPreviewFrameReady(event.currentTarget);
                              if (!previewPlaying) capturePausedPreviewFrame();
                            }}
                            onCanPlay={(event) => {
                              applyPendingPreviewSeek(event.currentTarget);
                              applyPreviewAudioTrackSelection(
                                event.currentTarget,
                                previewAudioTrackIndices
                              );
                              syncPreviewFrameReady(event.currentTarget);
                            }}
                            onEmptied={() => setPreviewFrameReady(false)}
                            onPlay={() => {
                              if (pausedFrameRef.current) pausedFrameRef.current.hidden = true;
                              setPreviewPlaying(true);
                            }}
                            onPause={() => {
                              capturePausedPreviewFrame();
                              setPreviewPlaying(false);
                            }}
                            onEnded={handleVideoEnded}
                            onError={(event) => {
                              const message = describeInputPlaybackError(
                                activeFile ?? { type: "" },
                                event.currentTarget.error?.code
                              );
                              setPreviewFrameReady(false);
                              setPreviewError((previous) => previous ?? message);
                            }}
                            onLoadedMetadata={(event) => {
                              applyPendingPreviewSeek(event.currentTarget);
                              applyPreviewAudioTrackSelection(
                                event.currentTarget,
                                previewAudioTrackIndices
                              );
                              if (!metadata && Number.isFinite(event.currentTarget.duration)) {
                                setEndTime(event.currentTarget.duration);
                              }
                            }}
                          />
                          <canvas
                            ref={pausedFrameRef}
                            hidden
                            className="web-preview-paused-frame"
                            aria-hidden="true"
                          />
                        </PreviewCrop>
                        {metadata && (
                          <button
                            className="web-preview-play-button"
                            type="button"
                            aria-label={previewPlaying ? "Stop preview" : "Play trim segment"}
                            title={previewPlaying ? "Stop preview" : "Play trim segment"}
                            onClick={togglePreviewPlayback}
                            disabled={isExporting}
                          >
                            <Icon name={previewPlaying ? "stop" : "play"} size={20} />
                          </button>
                        )}
                        <button
                          className="web-snapshot-button"
                          type="button"
                          aria-label="Download a PNG snapshot of the current frame"
                          title="Download frame snapshot"
                          onClick={() => void handleSnapshot()}
                          disabled={!previewFrameReady}
                        >
                          <Icon name="snapshot" size={18} />
                        </button>
                      </>
                    ) : (
                      <span className="web-preview-placeholder" role="status" aria-live="polite">
                        {!activeFile && (
                          <svg
                            className="web-preview-placeholder-icon"
                            width="28"
                            height="28"
                            viewBox="0 0 28 28"
                            fill="none"
                            aria-hidden="true"
                          >
                            <rect
                              x="4.5"
                              y="5.5"
                              width="19"
                              height="17"
                              rx="2.5"
                              stroke="currentColor"
                            />
                            <path
                              d="M8 5.5v17M20 5.5v17M4.5 10h3.5M4.5 18h3.5M20 10h3.5M20 18h3.5"
                              stroke="currentColor"
                              strokeLinecap="round"
                            />
                            <path
                              d="m11.5 10.5 6 3.5-6 3.5v-7Z"
                              stroke="currentColor"
                              strokeLinejoin="round"
                            />
                          </svg>
                        )}
                        <span>
                          {activeFile
                            ? metadataLoading
                              ? "Reading video…"
                              : previewError
                                ? "Preview unavailable"
                                : "Preview"
                            : "No file selected"}
                        </span>
                      </span>
                    )}
                    {activeFile && metadata && (
                      <div className="web-preview-time-overlay">
                        <span ref={playbackTimeRef}>{`0.0s / ${duration.toFixed(1)}s`}</span>
                      </div>
                    )}
                  </div>
                </section>
              )}

              {batchMode ? (
                <div className="web-batch-note">
                  <strong>Batch export</strong>
                  <span>
                    Each selected file uses the same target, crop, frame-rate, and audio settings.
                    Trimming is disabled for batch exports.
                  </span>
                </div>
              ) : (
                <WebTrimTimeline
                  duration={duration}
                  startTime={startTime}
                  endTime={endTime || duration}
                  videoRef={videoRef}
                  disabled={!metadata || isExporting}
                  editableTimes={activeMode === "advanced" || activeMode === "lossless"}
                  losslessTrim={activeMode === "lossless"}
                  losslessInfoLoading={losslessKeyframesLoading}
                  losslessInfoError={losslessKeyframeError}
                  historyKey={`${loadGenerationRef.current}\0${activeMode}`}
                  loopPlayback={loopPlayback}
                  onLoopPlaybackChange={setLoopPlayback}
                  onRangeChange={applyTrimRange}
                  onSeek={seekTo}
                  keysReady={losslessKeyframes.length > 0}
                  frameRate={metadata?.frameRate ?? 30}
                  frameTimes={metadata?.frameTimes}
                  previewSound={activeMode === "gif" ? undefined : previewSound}
                  onPreviewSoundChange={setPreviewSound}
                  onSnapshot={handleSnapshot}
                  onTogglePlayback={togglePreviewPlayback}
                />
              )}

              <div className="web-export-summary" aria-live="polite">
                {outputSummary}
              </div>
              {previewError && !metadataLoading && (
                <div className="web-input-warning" role="status">
                  <strong>
                    {metadata ? "Preview unavailable" : "Video unavailable for browser export"}
                  </strong>
                  <p>{previewError}</p>
                  {metadata ? (
                    <p>The local encoder can still try exporting this file.</p>
                  ) : (
                    <p>Try a format supported on this device or use the desktop app.</p>
                  )}
                </div>
              )}
              {showBrowserMemoryWarning && (
                <div className="web-memory-warning" aria-live="polite">
                  <p role="note">
                    Estimated output: <strong>{formatFileSize(estimatedBrowserOutputBytes)}</strong>
                    . Memory use can be several times higher and may freeze or fail. Shorten the
                    clip, lower the target, or use desktop.
                  </p>
                </div>
              )}

              <button
                className={`web-export-button${isExporting ? " cancel" : ""}`}
                type="button"
                disabled={
                  !isExporting &&
                  ((!batchMode && !metadata) ||
                    metadataLoading ||
                    wasmLoading ||
                    encoderPreloading ||
                    (activeMode === "lossless" &&
                      (losslessKeyframesLoading ||
                        losslessKeyframes.length === 0 ||
                        Boolean(losslessKeyframeError))))
                }
                onClick={isExporting ? cancelExport : () => void startExport()}
              >
                {isExporting
                  ? "Cancel export"
                  : wasmLoading || encoderPreloading
                    ? activeMode === "lossless"
                      ? "Preparing Lossless Trim…"
                      : "Preparing encoder…"
                    : actionLabel}
              </button>

              <WebExportProgress
                ref={progressPanelRef}
                exporting={isExporting}
                loading={wasmLoading}
                preloading={encoderPreloading}
                lastExport={lastExport}
              />
            </section>
          </div>
        </div>
      </section>
      {notice && (
        <div
          className={`web-notice ${notice.type}`}
          role={notice.type === "error" ? "alert" : "status"}
        >
          {notice.message}
        </div>
      )}
    </>
  );
}
