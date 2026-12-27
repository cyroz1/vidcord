import {
  useEffect,
  useCallback,
  useState,
  useMemo,
  useRef,
  lazy,
  memo,
  Suspense,
  type ReactNode,
} from "react";
import { listen } from "@tauri-apps/api/event";
import { open as openDialog, save as saveDialog } from "@tauri-apps/plugin-dialog";
import "./App.css";
import Toast from "./components/Toast";
import ExportSection from "./components/ExportSection";
import PreviewPane, { type PreviewHandle } from "./components/PreviewPane";
import TrimTimeline, { type SnapMode } from "./components/TrimTimeline";
import BatchQueue from "./components/BatchQueue";
import AudioTrackPicker from "./components/AudioTrackPicker";
import { useToasts } from "./hooks/useToasts";
import { useSettings, type CompletionAction, type OutputDestination } from "./hooks/useSettings";
import { useEncoders, type Encoder } from "./hooks/useEncoders";
import { useDesktopWindowSizing } from "./hooks/useDesktopWindowSizing";
import { createImportScanId } from "./importScanId";
import { summarizeImportResults } from "./importSummary";
import {
  FFMPEG_MISSING_LOAD_MESSAGE,
  FFMPEG_MISSING_TOAST_MESSAGE,
  isFfmpegMissingError,
} from "./ffmpegErrors";
import {
  useCompression,
  resolveVideoBitrate,
  resolveSourceBitrateCeiling,
  resolutionToShortSide,
  computeTargetDimensions,
  type BatchProgressPayload,
  type ProbeData,
} from "./hooks/useCompression";
import {
  cancelLosslessTrimProbe,
  checkForUpdates,
  compressBatch,
  compressVideo,
  copyFileToClipboard,
  copyFilesToClipboard,
  discardStagedOutput,
  downloadAndOpenUpdateInstaller,
  exitApp,
  expandImportPaths,
  findLatestRecording,
  frontendReady,
  getLosslessTrimInfo,
  getOs,
  getVaapiDevice,
  installFfmpegDependency,
  isTauriRuntime,
  listFfmpegVideoEncoders,
  probeBatch as probeBatchVideos,
  probe as probeVideo,
  publishBatchStagedOutputs,
  publishStagedOutput,
  readClipboardFilePaths,
  resolveOutputPath,
  resolveBatchOutputPaths,
  resolveStagingOutputPath,
  saveSnapshotImage,
  showFilesInFileExplorer,
  stageClipboardVideo,
  releaseStagedClipboardVideo,
  showInFileExplorer,
  type ExpandedImportPaths,
  type ImportScanProgress,
  type OutputExtension,
  type FfmpegInstallResult,
  type BatchCompressItem,
  type UpdatePackageManager,
} from "./ipc";
import { managedUpdateChannel, updateChannelLabel } from "./updateChannel";
import {
  clipboardVideoExtension,
  firstSupportedVideoPath,
  MAX_CLIPBOARD_VIDEO_BYTES,
  pickClipboardVideoFile,
  readClipboardVideo,
} from "./clipboardIntake";
import {
  batchClipDuration,
  classifyBatchResult,
  detectVideoPathPlatform,
  formatBatchVideoDetails,
  formatBatchCompletionSummary,
  groupOutputPathsByFolder,
  isBatchItemRetryable,
  moveBatchQueueItem,
  normalizeBatchTrimRange,
  normalizeVideoPaths,
  reorderBatchQueueItem,
  validSourceFrameRate,
  type BatchQueueItem,
  type BatchQueueMoveDirection,
  type VideoPathPlatform,
} from "./batchProcessing";
import {
  getSelectionCenter,
  getTimelineViewBounds,
  timeToTimelineValue,
  TIMELINE_ZOOM_MAX,
} from "./timelineZoom";
import {
  losslessTrimFitsTarget,
  normalizeLosslessKeyframes,
  snapLosslessTrimRange,
  snapLosslessTrimSliderRange,
  type LosslessTrimInfo,
} from "./losslessTrim";
import {
  formatVideoDetailsSummary,
  getAvailableCropOptions,
  getCroppedDimensions,
} from "./videoMetadata";
import { MAX_SETTINGS_PRESETS, type SettingsPreset } from "./settingsPresets";
import {
  audioTrackOrdinals,
  defaultAudioTrackIndices,
  effectiveAudioTrackCount,
  normalizeAudioTrackIndices,
} from "./audioTracks";
import { GIF_PRESETS } from "./gifPresets";
import { GIF_OUTPUT_FORMATS, gifOutputFormatLabel } from "./gifOutputFormat";
import pkg from "../package.json";
import { GITHUB_SPONSORS_URL } from "./donate";

// EncodersDialog and FeedbackDialog are only shown after an explicit user
// click; lazy-loading them keeps the initial JS bundle smaller and they are
// rendered under <Suspense> boundaries below.
const EncodersDialog = lazy(() => import("./components/EncodersDialog"));
const SettingsPresets = lazy(() => import("./components/SettingsPresets"));
const FeedbackDialog = lazy(() => import("./components/FeedbackDialog"));

const CURRENT_VERSION = pkg.version;
const DISPLAY_VERSION = (() => {
  const [major = "0", minor = "0", patch] = String(CURRENT_VERSION).split(".");
  return patch ? `v${major}.${minor}.${patch}` : `v${major}.${minor}`;
})();

// Mirror of the backend install floor: never hand the installer command a
// tag that is not strictly newer than the running version, so a stale or
// manipulated offer cannot roll the app back to an older signed release.
// The Rust command enforces the same comparison authoritatively.
function releaseTagIsNewerThan(tag: string, current: string): boolean {
  const parse = (value: string): [number, number, number] => {
    const parts = value
      .trim()
      .replace(/^v/i, "")
      .split(".")
      .map((part) => Number.parseInt(part, 10));
    return [parts[0] || 0, parts[1] || 0, parts[2] || 0];
  };
  const target = parse(tag);
  const installed = parse(current);
  for (let index = 0; index < 3; index += 1) {
    if (target[index] !== installed[index]) return target[index] > installed[index];
  }
  return false;
}

const FooterMeta = memo(function FooterMeta({
  onFeedbackClick,
  updateChannel,
}: {
  onFeedbackClick: () => void;
  updateChannel: UpdatePackageManager | null;
}) {
  return (
    <div className="footer-meta">
      <span className="version">{DISPLAY_VERSION}</span>
      {updateChannel && (
        <span className="update-channel" title="This install is updated outside the app">
          {updateChannelLabel(updateChannel)}
        </span>
      )}
      <button
        type="button"
        onClick={onFeedbackClick}
        className="gh-link feedback-button"
        aria-label="Report a bug"
        title="Report a bug"
      >
        <svg
          viewBox="0 0 16 16"
          width="16"
          height="16"
          fill="none"
          stroke="currentColor"
          strokeWidth="1.4"
          aria-hidden="true"
        >
          <rect x="1.5" y="3.5" width="13" height="9" rx="1.5" />
          <path d="m2.5 5 5.5 4 5.5-4" />
        </svg>
      </button>
      <a
        href="https://vidcord.app/"
        onClick={(e) => {
          e.preventDefault();
          void openExternalUrl("https://vidcord.app/").catch(() => {});
        }}
        className="gh-link"
        aria-label="Website"
        title="Website"
      >
        <svg viewBox="0 0 16 16" width="16" height="16" fill="none" aria-hidden="true">
          <circle cx="8" cy="8" r="6.5" stroke="currentColor" strokeWidth="1.4" />
          <path
            d="M1.75 8h12.5M8 1.5c1.7 1.74 2.55 3.9 2.55 6.5S9.7 12.76 8 14.5C6.3 12.76 5.45 10.6 5.45 8S6.3 3.24 8 1.5Z"
            stroke="currentColor"
            strokeLinecap="round"
            strokeLinejoin="round"
            strokeWidth="1.4"
          />
        </svg>
      </a>
      <a
        href="https://github.com/cyroz1/vidcord"
        onClick={(e) => {
          e.preventDefault();
          void openExternalUrl("https://github.com/cyroz1/vidcord").catch(() => {});
        }}
        className="gh-link"
        aria-label="GitHub"
        title="GitHub"
      >
        <svg viewBox="0 0 16 16" width="16" height="16" fill="currentColor" aria-hidden="true">
          <path d="M8 0C3.58 0 0 3.58 0 8c0 3.54 2.29 6.53 5.47 7.59.4.07.55-.17.55-.38 0-.19-.01-.82-.01-1.49-2.01.37-2.53-.49-2.69-.94-.09-.23-.48-.94-.82-1.13-.28-.15-.68-.52-.01-.53.63-.01 1.08.58 1.23.82.72 1.21 1.87.87 2.33.66.07-.52.28-.87.5-1.07-1.78-.2-3.64-.89-3.64-3.95 0-.87.31-1.59.82-2.15-.08-.2-.36-1.02.08-2.12 0 0 .67-.21 2.2.82a7.65 7.65 0 0 1 4 0c1.53-1.04 2.2-.82 2.2-.82.44 1.1.16 1.92.08 2.12.51.56.82 1.27.82 2.15 0 3.07-1.87 3.75-3.65 3.95.29.25.54.73.54 1.48 0 1.07-.01 1.93-.01 2.2 0 .21.15.46.55.38A8.01 8.01 0 0 0 16 8c0-4.42-3.58-8-8-8Z" />
        </svg>
      </a>
      <a
        href={GITHUB_SPONSORS_URL}
        onClick={(e) => {
          e.preventDefault();
          void openExternalUrl(GITHUB_SPONSORS_URL).catch(() => {});
        }}
        className="gh-link donate-link"
        aria-label="Donate"
        title="Donate"
      >
        <svg viewBox="0 0 16 16" width="16" height="16" fill="currentColor" aria-hidden="true">
          <path d="M8 14C4 10.5 2 8 2 5.8 2 3.8 3.6 2.4 5.4 2.4c1.2 0 2.2.7 2.6 1.8.4-1.1 1.4-1.8 2.6-1.8 1.8 0 3.4 1.4 3.4 3.4 0 2.2-2 4.7-6 8.2Z" />
        </svg>
      </a>
    </div>
  );
});

const QUALITY_PRESETS = [
  { index: 0, label: "20MB, 480p", size_mb: 20, target_h: 480 },
  { index: 2, label: "50MB, 720p", size_mb: 50, target_h: 720 },
  { index: 3, label: "100MB, 1080p", size_mb: 100, target_h: 1080 },
  { index: 4, label: "500MB, native res", size_mb: 500, target_h: null },
  { index: 5, label: "1GB, native res", size_mb: 1024, target_h: null },
] as const;

// Keep persisted quality indices for the unaffected targets stable. The removed
// legacy slot (index 1) now resolves to the 20 MB target for existing settings.
const QUALITY_PRESETS_BY_INDEX = [
  QUALITY_PRESETS[0],
  QUALITY_PRESETS[0],
  QUALITY_PRESETS[1],
  QUALITY_PRESETS[2],
  QUALITY_PRESETS[3],
  QUALITY_PRESETS[4],
] as const;

const GIF_FPS_OPTIONS = [15, 30, 50] as const;
const ENCODER_OPTIONS_PER_PAGE = 5;

const RESOLUTION_OPTIONS = ["Native", "4K", "1440p", "1080p", "720p", "480p"];
const FPS_OPTIONS = [
  { label: "Source", value: "off", fps: null },
  { label: "24", value: "24", fps: 24 },
  { label: "30", value: "30", fps: 30 },
  { label: "60", value: "60", fps: 60 },
] as const;

const H265_WARNING_MESSAGE =
  "H.265 compresses more efficiently (better quality at the same target size), but isn't supported on all devices, browsers, or older Discord clients - recipients may see a black screen or audio-only playback.";

const SLIDER_MAX = 10000;
const MIN_TRIM_GAP = 1;
const UNDO_LIMIT = 200;
const FRAME_STEP_SECONDS = 1 / 30;
const UPDATE_CHECK_DELAY_MS = 8000;
const SUPPORTED_VIDEO_EXTENSION = /\.(mp4|avi|mov|mkv|flv|wmv|webm)$/i;
const EDITABLE_TARGET_SELECTOR =
  "input, textarea, select, [contenteditable]:not([contenteditable='false'])";
const NATIVE_CONTEXT_MENU_SELECTOR = `${EDITABLE_TARGET_SELECTOR}, pre, code`;
const INTERACTIVE_TARGET_SELECTOR = [
  EDITABLE_TARGET_SELECTOR,
  "button",
  "a[href]",
  "summary",
  "audio[controls]",
  "video[controls]",
  "[role='button']",
  "[role='link']",
  "[role='checkbox']",
  "[role='radio']",
  "[role='switch']",
  "[role='menuitem']",
  "[role='option']",
  "[role='slider']",
  "[tabindex]:not([tabindex='-1'])",
].join(", ");

function targetMatches(target: EventTarget | null, selector: string): boolean {
  return target instanceof Element && target.closest(selector) !== null;
}

function isEditableTarget(target: EventTarget | null): boolean {
  return targetMatches(target, EDITABLE_TARGET_SELECTOR);
}

function isInteractiveTarget(target: EventTarget | null): boolean {
  return targetMatches(target, INTERACTIVE_TARGET_SELECTOR);
}

function preservesNativeContextMenu(target: EventTarget | null): boolean {
  return targetMatches(target, NATIVE_CONTEXT_MENU_SELECTOR);
}

function outputExtensionForPath(path: string, fallback: OutputExtension): OutputExtension {
  const extension = path
    .split(/[./\\]/)
    .pop()
    ?.toLowerCase();
  if (
    extension === "mp4" ||
    extension === "mov" ||
    extension === "mkv" ||
    extension === "webm" ||
    extension === "avi" ||
    extension === "flv" ||
    extension === "wmv" ||
    extension === "gif" ||
    extension === "webp" ||
    extension === "png"
  ) {
    return extension;
  }
  return fallback;
}

async function openExternalUrl(url: string): Promise<void> {
  const { openUrl } = await import("@tauri-apps/plugin-opener");
  await openUrl(url);
}

function isH265Encoder(name: string): boolean {
  return name === "libx265" || name.startsWith("hevc_");
}

function parseListedEncoderNames(text: string): string[] {
  const names = new Set<string>();
  for (const line of text.split(/\r?\n/)) {
    const name = line.trim().split(/\s+/)[0] ?? "";
    if (/^[A-Za-z0-9_]+$/.test(name)) names.add(name);
  }
  return Array.from(names);
}

function buildScaleFilter(
  ow: number,
  oh: number,
  targetH: number | null,
  targetShort: number | null,
  encoder: string
): string | null {
  const dims = computeTargetDimensions(ow, oh, targetH, targetShort);
  if (encoder.endsWith("_vaapi")) {
    return dims ? `${dims[0]}:${dims[1]}` : null;
  }
  if (dims) return `scale=${dims[0]}:${dims[1]}`;
  return ow > 0 && oh > 0 && ow % 2 === 0 && oh % 2 === 0
    ? null
    : "scale=trunc(iw/2)*2:trunc(ih/2)*2";
}

type MemoizedSubtreeProps = {
  dependencies: readonly unknown[];
  render: () => ReactNode;
};

type BatchLiveSummary = {
  completed: number;
  failed: number;
  cancelled: number;
};

const EMPTY_BATCH_LIVE_SUMMARY: BatchLiveSummary = {
  completed: 0,
  failed: 0,
  cancelled: 0,
};

type WorkflowMode = "compress" | "advanced" | "lossless" | "gif" | "batch";

type WorkflowModeSelectorProps = {
  mode: WorkflowMode;
  batchMode: boolean;
  onModeChange: (mode: WorkflowMode) => void;
};

const VIDEO_FILE_ICON = (
  <svg viewBox="0 0 24 24" width="20" height="20" fill="none" aria-hidden="true">
    <rect x="3" y="4" width="18" height="16" rx="3" stroke="currentColor" strokeWidth="1.6" />
    <path d="m10 9 5 3-5 3V9Z" fill="currentColor" />
  </svg>
);

const FOLDER_ICON = (
  <svg viewBox="0 0 24 24" width="19" height="19" fill="none" aria-hidden="true">
    <path
      d="M3.5 6.5h6l2 2H20a1.5 1.5 0 0 1 1.5 1.5v7A1.5 1.5 0 0 1 20 18.5H4A1.5 1.5 0 0 1 2.5 17V8A1.5 1.5 0 0 1 4 6.5Z"
      stroke="currentColor"
      strokeWidth="1.6"
      strokeLinejoin="round"
    />
  </svg>
);

const WorkflowModeSelector = memo(function WorkflowModeSelector({
  mode,
  batchMode,
  onModeChange,
}: WorkflowModeSelectorProps) {
  return (
    <div className="workflow-mode-selector" role="group" aria-label="Export mode">
      <button
        type="button"
        className={mode === "compress" ? "active" : ""}
        aria-pressed={mode === "compress"}
        onClick={() => onModeChange("compress")}
        disabled={batchMode}
      >
        Compress
      </button>
      <button
        type="button"
        className={mode === "advanced" ? "active" : ""}
        aria-pressed={mode === "advanced"}
        onClick={() => onModeChange("advanced")}
        disabled={batchMode}
      >
        Advanced
      </button>
      <button
        type="button"
        className={mode === "lossless" ? "active" : ""}
        aria-pressed={mode === "lossless"}
        onClick={() => onModeChange("lossless")}
        disabled={batchMode}
      >
        Lossless Trim
      </button>
      <button
        type="button"
        className={mode === "gif" ? "active" : ""}
        aria-pressed={mode === "gif"}
        onClick={() => onModeChange("gif")}
        disabled={batchMode}
      >
        GIF
      </button>
      <button
        type="button"
        className={mode === "batch" ? "active" : ""}
        aria-pressed={mode === "batch"}
        onClick={() => onModeChange("batch")}
        disabled={!batchMode}
      >
        Batch
      </button>
    </div>
  );
});

const MemoizedSubtree = memo(
  function MemoizedSubtree({ render }: MemoizedSubtreeProps) {
    return render();
  },
  (previous, next) =>
    previous.dependencies.length === next.dependencies.length &&
    previous.dependencies.every((value, index) => Object.is(value, next.dependencies[index]))
);

export default function App() {
  // --- Hooks ---
  const { toasts, addToast, removeToast } = useToasts();
  const {
    settingsRef,
    settingsLoaded,
    savedEncoderLabel,
    savedEncoderIndex,
    cachedEncoders,
    qualityIdx,
    setQualityIdx,
    gifMode,
    setGifMode,
    gifOutputFormat,
    setGifOutputFormat,
    gifQualityIdx,
    setGifQualityIdx,
    gifFps,
    setGifFps,
    advancedMode,
    setAdvancedMode,
    losslessMode,
    setLosslessMode,
    advSize,
    setAdvSize,
    advResolution,
    setAdvResolution,
    fpsOption,
    setFpsOption,
    advFps,
    setAdvFps,
    advEncoder,
    setAdvEncoder,
    removeAudio,
    setRemoveAudio,
    audioNormalize,
    setAudioNormalize,
    audioMergeTracks,
    setAudioMergeTracks,
    cropAspectRatio,
    setCropAspectRatio,
    batchTrimStartSeconds,
    setBatchTrimStartSeconds,
    batchTrimEndSeconds,
    setBatchTrimEndSeconds,
    outputDestination,
    setOutputDestination,
    customOutputDirectory,
    setCustomOutputDirectory,
    completionAction,
    setCompletionAction,
    closeAppAfterExport,
    setCloseAppAfterExport,
    presets,
    getSettingsSnapshot,
    restoreSettings,
    savePreset,
    deletePreset,
    saveSettings,
    flushSettings,
  } = useSettings();
  const closeProgram = useCallback(async () => {
    await flushSettings().catch(() => {});
    try {
      await exitApp();
    } catch (error) {
      addToast("error", "Could Not Close App", String(error));
    }
  }, [addToast, flushSettings]);
  const persistDetectedEncoders = useCallback(
    (detected: Encoder[]) => {
      saveSettings({ encoder_capabilities: detected });
    },
    [saveSettings]
  );
  const handleRemoveAudioChange = useCallback(
    (next: boolean) => {
      setRemoveAudio(next);
      saveSettings({ remove_audio: next });
    },
    [saveSettings, setRemoveAudio]
  );
  const handleAudioNormalizeChange = useCallback(
    (next: boolean) => {
      setAudioNormalize(next);
      saveSettings({ audio_normalize: next });
    },
    [saveSettings, setAudioNormalize]
  );
  const handleAudioMergeChange = useCallback(
    (next: boolean) => {
      setAudioMergeTracks(next);
      saveSettings({ audio_merge_tracks: next });
    },
    [saveSettings, setAudioMergeTracks]
  );

  // File state is declared before encoder discovery so the startup refresh can
  // yield to a cold Open With / drag-drop probe instead of competing for FFmpeg.
  const [filePath, setFilePath] = useState<string | null>(null);
  const [feedbackOpen, setFeedbackOpen] = useState(false);
  const [batchPaths, setBatchPaths] = useState<string[]>([]);
  const stagedClipboardPathsRef = useRef(new Set<string>());
  const intakeRevisionRef = useRef(0);
  const clipboardPasteInFlightRef = useRef(false);
  const [clipboardPasteRevision, setClipboardPasteRevision] = useState(0);
  const [batchQueue, setBatchQueue] = useState<BatchQueueItem[]>([]);
  const [batchSelectionKey, setBatchSelectionKey] = useState(0);
  const [activeBatchProgress, setActiveBatchProgress] = useState<BatchProgressPayload | null>(null);
  const [batchLiveSummary, setBatchLiveSummary] =
    useState<BatchLiveSummary>(EMPTY_BATCH_LIVE_SUMMARY);
  const [pathPlatform, setPathPlatform] = useState<VideoPathPlatform>(() =>
    detectVideoPathPlatform(typeof navigator === "undefined" ? "" : navigator.userAgent)
  );
  const batchProbeDataRef = useRef<Map<number, ProbeData>>(new Map());
  const batchProgressByIdRef = useRef(
    new Map<number, Pick<BatchProgressPayload, "item_id" | "item_percent" | "phase" | "status">>()
  );
  const settingsLoadedRef = useRef(settingsLoaded);
  const pendingSelectionRef = useRef<readonly string[] | null>(null);
  const importScanGenerationRef = useRef<string | null>(null);
  const openFileListenerReadyRef = useRef(false);
  const frontendReadySentRef = useRef(false);
  const [fileLoadGeneration, setFileLoadGeneration] = useState(0);
  const [fileName, setFileName] = useState("Drop videos or a folder, or click Browse");
  const [probeData, setProbeData] = useState<ProbeData | null>(null);
  const [audioTrackSelection, setAudioTrackSelection] = useState<number[] | null>(null);
  const [loadingVideo, setLoadingVideo] = useState(false);
  const [selectionScanning, setSelectionScanning] = useState(false);
  const [selectionScanProgress, setSelectionScanProgress] = useState<ImportScanProgress | null>(
    null
  );
  const [losslessInfo, setLosslessInfo] = useState<LosslessTrimInfo | null>(null);
  const [losslessInfoLoading, setLosslessInfoLoading] = useState(false);
  const [losslessInfoError, setLosslessInfoError] = useState<string | null>(null);
  const [losslessOfferMode, setLosslessOfferMode] = useState(false);
  const [losslessOfferTargetSize, setLosslessOfferTargetSize] = useState<number | null>(null);
  const skipLosslessOfferRef = useRef(false);
  const startCompressRef = useRef<() => Promise<void>>(async () => {});
  const startBatchRef = useRef<(retryItemIds?: readonly number[]) => Promise<void>>(async () => {});
  // Synchronous guard against a second export start while one is
  // running (a stale persistent toast action, a double click): the
  // backend rejects the second start, and its rejection handler would
  // reset the progress state of the job that is still running.
  const exportInFlightRef = useRef(false);
  const losslessOfferToastIdsRef = useRef<Set<number>>(new Set());
  const dismissLosslessOfferToasts = useCallback(() => {
    for (const id of losslessOfferToastIdsRef.current) removeToast(id);
    losslessOfferToastIdsRef.current.clear();
  }, [removeToast]);
  const batchCancelledRef = useRef(false);
  const singleModeBeforeBatchRef = useRef<{
    gifMode: boolean;
    advancedMode: boolean;
    losslessMode: boolean;
  } | null>(null);
  const [startVal, setStartVal] = useState(0);
  const [endVal, setEndVal] = useState(SLIDER_MAX);

  const handleFeedbackOpen = useCallback(() => setFeedbackOpen(true), []);
  const handleFeedbackClose = useCallback(() => setFeedbackOpen(false), []);
  const handleFfmpegMissingToast = useCallback(
    () => addToast("error", "FFmpeg Not Found", FFMPEG_MISSING_TOAST_MESSAGE),
    [addToast]
  );
  const { encoders, encoderIdx, setEncoderIdx, ffmpegMissing, refreshEncoders, markFfmpegMissing } =
    useEncoders({
      settingsLoaded,
      startupBusy: loadingVideo || selectionScanning,
      savedEncoderLabel,
      savedEncoderIndex,
      cachedEncoders,
      onEncodersDetected: persistDetectedEncoders,
      onFfmpegMissing: handleFfmpegMissingToast,
    });
  const currentEncoderLabel = encoders[encoderIdx]?.label ?? savedEncoderLabel ?? "";
  const currentPresetSettings = useMemo(
    () => getSettingsSnapshot(encoderIdx, currentEncoderLabel),
    [currentEncoderLabel, encoderIdx, getSettingsSnapshot]
  );
  // Keep high-frequency progress separate from the full queue. The virtualized
  // list overlays it on the active row without copying every queue item.
  const handleBatchProgress = useCallback((payload: BatchProgressPayload) => {
    const previousPhase = batchProgressByIdRef.current.get(payload.item_id)?.phase;
    batchProgressByIdRef.current.set(payload.item_id, {
      item_id: payload.item_id,
      item_percent: payload.item_percent,
      phase: payload.phase,
      status: payload.status,
    });
    if (previousPhase !== payload.phase) {
      setBatchLiveSummary((summary) => ({
        completed:
          summary.completed +
          Number(payload.phase === "completed") -
          Number(previousPhase === "completed"),
        failed:
          summary.failed + Number(payload.phase === "failed") - Number(previousPhase === "failed"),
        cancelled:
          summary.cancelled +
          Number(payload.phase === "cancelled") -
          Number(previousPhase === "cancelled"),
      }));
    }
    setActiveBatchProgress(payload);
  }, []);
  const {
    compressing,
    setCompressing,
    cancelling,
    progress,
    eta,
    cancelCompress,
    beginPreparation,
    finishPreparation,
    resetProgress,
  } = useCompression({ onBatchProgress: handleBatchProgress });

  const previewRef = useRef<PreviewHandle>(null);
  const trimWrapRef = useRef<HTMLDivElement>(null);
  const trimPlayheadElementRef = useRef<HTMLDivElement>(null);
  const playheadTimeRef = useRef<number | null>(null);
  const activeHandleRef = useRef<"start" | "end">("start");
  const startValRef = useRef(0);
  const endValRef = useRef(SLIDER_MAX);
  const trimStateRafRef = useRef<number | null>(null);
  const pendingTrimStateRef = useRef<{ start: number; end: number } | null>(null);
  const scrubPreviewRafRef = useRef<number | null>(null);
  const pendingScrubPreviewRef = useRef<{ time: number | null; active: boolean } | null>(null);
  const previewFocusTimeRef = useRef<number | null>(null);
  const playheadSeekRafRef = useRef<number | null>(null);
  const pendingPlayheadClientXRef = useRef<number | null>(null);
  const suppressNextTimelineClickRef = useRef(false);
  const loadGenerationRef = useRef(0);
  const selectedFilePathRef = useRef<string | null>(null);
  const probeDataRef = useRef<ProbeData | null>(null);
  const losslessInfoRef = useRef<LosslessTrimInfo | null>(null);
  const losslessInfoRequestRef = useRef(0);
  const losslessInfoCacheRef = useRef<{ key: string; info: LosslessTrimInfo } | null>(null);
  const snapshotInFlightRef = useRef(false);
  const appRef = useRef<HTMLDivElement>(null);
  const appContentRef = useRef<HTMLDivElement>(null);
  useDesktopWindowSizing(appRef);
  const updateModalRef = useRef<HTMLDivElement>(null);
  const updatePrimaryActionRef = useRef<HTMLButtonElement>(null);
  const updatePreviousFocusRef = useRef<HTMLElement | null>(null);
  const installingUpdateRef = useRef(false);
  const pointerHistoryStartRef = useRef<{ start: number; end: number } | null>(null);
  const pointerGestureCleanupRef = useRef<(() => void) | null>(null);
  const dragListenersCleanupRef = useRef<(() => void) | null>(null);
  const encoderInputBlurTimeoutRef = useRef<ReturnType<typeof setTimeout> | null>(null);
  const undoStackRef = useRef<Array<{ start: number; end: number }>>([]);
  const redoStackRef = useRef<Array<{ start: number; end: number }>>([]);
  const [trimHistorySize, setTrimHistorySize] = useState({ undo: 0, redo: 0 });
  const [canSetInPoint, setCanSetInPoint] = useState(false);
  const [canSetOutPoint, setCanSetOutPoint] = useState(false);
  const [loopPlayback, setLoopPlayback] = useState(false);
  const [snapMode, setSnapMode] = useState<SnapMode>("off");
  const [timelineZoom, setTimelineZoom] = useState(1);
  const [timelineCenterVal, setTimelineCenterVal] = useState(SLIDER_MAX / 2);

  useEffect(() => {
    let active = true;
    getOs()
      .then((os) => {
        if (active && (os === "windows" || os === "macos" || os === "linux" || os === "unknown")) {
          setPathPlatform(os);
        }
      })
      .catch(() => {});
    return () => {
      active = false;
    };
  }, []);

  // --- UI state ---
  const [updateInfo, setUpdateInfo] = useState<{
    version: string;
    url: string;
    installerAvailable: boolean;
    installerName?: string;
  } | null>(null);
  const [updateChannel, setUpdateChannel] = useState<UpdatePackageManager | null>(null);
  const [encodersDialogText, setEncodersDialogText] = useState<string | null>(null);
  const [listedEncoderNames, setListedEncoderNames] = useState<string[]>([]);
  const [installingFfmpeg, setInstallingFfmpeg] = useState(false);
  const [installingUpdate, setInstallingUpdate] = useState(false);
  const [finalizingOutput, setFinalizingOutput] = useState(false);
  const [encoderInputFocused, setEncoderInputFocused] = useState(false);
  const [activeEncoderOption, setActiveEncoderOption] = useState(0);
  const showUpdateModal = updateInfo !== null && encodersDialogText === null;
  const modalOpen = updateInfo !== null || encodersDialogText !== null;

  const isBatchMode = batchPaths.length > 1;
  const duration = probeData?.duration ?? 0;
  const probedAudioTracks = probeData?.audio_tracks;
  const audioTracks = useMemo(() => probedAudioTracks ?? [], [probedAudioTracks]);
  const defaultAudioTracks = useMemo(() => defaultAudioTrackIndices(audioTracks), [audioTracks]);
  const activeAudioTrackIndices = useMemo(
    () => normalizeAudioTrackIndices(audioTrackSelection, audioTracks),
    [audioTrackSelection, audioTracks]
  );
  const previewAudioTrackIndices = useMemo(
    () =>
      audioTrackOrdinals(advancedMode ? activeAudioTrackIndices : defaultAudioTracks, audioTracks),
    [activeAudioTrackIndices, advancedMode, audioTracks, defaultAudioTracks]
  );
  const sourceFrameRate = probeData ? validSourceFrameRate(probeData) : null;
  const standardFpsOptions = useMemo(
    () =>
      FPS_OPTIONS.filter(
        (option) => option.fps === null || sourceFrameRate === null || option.fps < sourceFrameRate
      ),
    [sourceFrameRate]
  );
  const standardFpsValue = standardFpsOptions.some((option) => option.value === fpsOption)
    ? fpsOption
    : "off";
  const clearLosslessOfferMode = useCallback(() => {
    setLosslessOfferMode(false);
    setLosslessOfferTargetSize(null);
  }, []);
  const enterBatchMode = useCallback(() => {
    if (!singleModeBeforeBatchRef.current) {
      singleModeBeforeBatchRef.current = { gifMode, advancedMode, losslessMode };
    }
    clearLosslessOfferMode();
    setGifMode(false);
    setAdvancedMode(false);
    setLosslessMode(false);
  }, [
    advancedMode,
    clearLosslessOfferMode,
    gifMode,
    losslessMode,
    setAdvancedMode,
    setGifMode,
    setLosslessMode,
  ]);
  const leaveBatchMode = useCallback(() => {
    setBatchPaths([]);
    setBatchQueue([]);
    batchProbeDataRef.current.clear();
    batchProgressByIdRef.current.clear();
    setBatchLiveSummary(EMPTY_BATCH_LIVE_SUMMARY);
    setActiveBatchProgress(null);
    const previous = singleModeBeforeBatchRef.current;
    singleModeBeforeBatchRef.current = null;
    if (!previous) return;
    setGifMode(previous.gifMode);
    setAdvancedMode(previous.advancedMode);
    setLosslessMode(previous.losslessMode);
  }, [setAdvancedMode, setBatchPaths, setGifMode, setLosslessMode]);
  const losslessTrim = !isBatchMode && !gifMode && (losslessMode || losslessOfferMode);
  const workflowMode: WorkflowMode = isBatchMode
    ? "batch"
    : gifMode
      ? "gif"
      : losslessTrim
        ? "lossless"
        : advancedMode
          ? "advanced"
          : "compress";
  const selectWorkflowMode = useCallback(
    (mode: WorkflowMode) => {
      if (isBatchMode) return;
      clearLosslessOfferMode();
      if (mode === "gif") {
        setGifMode(true);
        setLosslessMode(false);
        setAdvancedMode(false);
        saveSettings({
          gif_mode: true,
          lossless_mode: false,
          advanced_mode: false,
        });
        return;
      }
      if (mode === "lossless") {
        setGifMode(false);
        setLosslessMode(true);
        setAdvancedMode(false);
        saveSettings({
          gif_mode: false,
          lossless_mode: true,
          advanced_mode: false,
        });
        return;
      }
      if (mode === "advanced") {
        setGifMode(false);
        setLosslessMode(false);
        setAdvancedMode(true);
        saveSettings({
          gif_mode: false,
          lossless_mode: false,
          advanced_mode: true,
        });
        return;
      }
      setGifMode(false);
      setLosslessMode(false);
      setAdvancedMode(false);
      saveSettings({
        gif_mode: false,
        lossless_mode: false,
        advanced_mode: false,
      });
    },
    [
      clearLosslessOfferMode,
      isBatchMode,
      saveSettings,
      setAdvancedMode,
      setGifMode,
      setLosslessMode,
    ]
  );
  const importDetails = useMemo(() => {
    if (!probeData) return null;
    return formatVideoDetailsSummary(probeData);
  }, [probeData]);

  const displayW = probeData ? probeData.display_width || probeData.width : undefined;
  const displayH = probeData ? probeData.display_height || probeData.height : undefined;

  const cropOptions = useMemo(
    () => getAvailableCropOptions(displayW, displayH),
    [displayW, displayH]
  );
  const selectedQualityPreset = QUALITY_PRESETS_BY_INDEX[qualityIdx] ?? QUALITY_PRESETS_BY_INDEX[0];
  const selectedGifPreset = GIF_PRESETS[gifQualityIdx] ?? GIF_PRESETS[0];
  const advancedTargetSize = Number(advSize.trim());
  const hasAdvancedTargetSize = Number.isFinite(advancedTargetSize) && advancedTargetSize > 0;
  const cropSummary = cropAspectRatio === "off" ? "No crop" : cropAspectRatio;
  const exportSummary = isBatchMode
    ? `${batchPaths.length} videos · Up to ${selectedQualityPreset.size_mb} MB each · ${cropSummary} · ${
        standardFpsValue === "off" ? "Keep source FPS" : `${standardFpsValue} fps`
      }`
    : gifMode
      ? `${gifOutputFormatLabel(gifOutputFormat)} · up to ${selectedGifPreset.sizeMb} MB · ${cropSummary} · ${gifFps} fps`
      : losslessTrim
        ? "Original quality · keyframe-aligned trim"
        : advancedMode
          ? `${hasAdvancedTargetSize ? `Up to ${advancedTargetSize} MB` : "Source bitrate"} · ${advResolution} · ${cropSummary} · ${
              advFps.trim() ? `${advFps.trim()} fps` : "Keep source FPS"
            }`
          : `Up to ${selectedQualityPreset.size_mb} MB · ${
              selectedQualityPreset.target_h
                ? `${selectedQualityPreset.target_h}p`
                : "Native resolution"
            } · ${cropSummary} · ${
              standardFpsValue === "off" ? "Keep source FPS" : `${standardFpsValue} fps`
            }`;
  const readyActionLabel = isBatchMode
    ? `Compress ${batchPaths.length} videos`
    : gifMode
      ? `Create ${selectedGifPreset.sizeMb} MB ${gifOutputFormatLabel(gifOutputFormat)}`
      : losslessTrim
        ? "Trim Without Re-encoding"
        : advancedMode && hasAdvancedTargetSize
          ? `Compress to ${advancedTargetSize} MB`
          : !advancedMode
            ? `Compress to ${selectedQualityPreset.size_mb} MB`
            : "Compress Video";
  const showProgress = compressing || cancelling || finalizingOutput || eta !== "Ready";

  useEffect(() => {
    if (cropAspectRatio !== "off" && !cropOptions.some((o) => o.value === cropAspectRatio)) {
      setCropAspectRatio("off");
      saveSettings({ crop_aspect_ratio: "off" });
    }
  }, [cropAspectRatio, cropOptions, setCropAspectRatio, saveSettings]);

  const clampPreviewFocusTime = useCallback(
    (time: number | null) => {
      if (time === null || !Number.isFinite(time)) return null;
      return duration > 0 ? Math.max(0, Math.min(time, duration)) : Math.max(0, time);
    },
    [duration]
  );

  const sliderValueToTime = useCallback(
    (value: number) => {
      if (duration <= 0) return 0;
      return (Math.max(0, Math.min(value, SLIDER_MAX)) / SLIDER_MAX) * duration;
    },
    [duration]
  );

  const flushScrubPreviewState = useCallback(() => {
    scrubPreviewRafRef.current = null;
    const pending = pendingScrubPreviewRef.current;
    pendingScrubPreviewRef.current = null;
    if (!pending) return;
    previewFocusTimeRef.current = pending.time;
    if (pending.time !== null) {
      previewRef.current?.seekTo(pending.time, pending.active);
    }
  }, []);

  const schedulePreviewFocus = useCallback(
    (time: number | null, active: boolean) => {
      pendingScrubPreviewRef.current = {
        time: clampPreviewFocusTime(time),
        active,
      };
      if (scrubPreviewRafRef.current !== null) return;
      scrubPreviewRafRef.current = window.requestAnimationFrame(flushScrubPreviewState);
    },
    [clampPreviewFocusTime, flushScrubPreviewState]
  );

  const setPreviewFocusNow = useCallback(
    (time: number | null, active: boolean) => {
      if (scrubPreviewRafRef.current !== null) {
        window.cancelAnimationFrame(scrubPreviewRafRef.current);
        scrubPreviewRafRef.current = null;
      }
      pendingScrubPreviewRef.current = null;
      const nextTime = clampPreviewFocusTime(time);
      previewFocusTimeRef.current = nextTime;
      if (nextTime !== null) {
        previewRef.current?.seekTo(nextTime, active);
      }
    },
    [clampPreviewFocusTime]
  );

  const finishPreviewScrub = useCallback(
    (time?: number | null) => {
      setPreviewFocusNow(time === undefined ? previewFocusTimeRef.current : time, false);
    },
    [setPreviewFocusNow]
  );

  const pushUndoSnapshot = useCallback((snapshot: { start: number; end: number }) => {
    undoStackRef.current.push(snapshot);
    if (undoStackRef.current.length > UNDO_LIMIT) {
      undoStackRef.current.shift();
    }
  }, []);

  const syncTrimHistorySize = useCallback(() => {
    const undo = undoStackRef.current.length;
    const redo = redoStackRef.current.length;
    setTrimHistorySize((current) =>
      current.undo === undo && current.redo === redo ? current : { undo, redo }
    );
  }, []);

  const snapSliderValue = useCallback(
    (value: number) => {
      if (snapMode === "off" || duration <= 0) return Math.round(value);
      const snapSeconds = Number(snapMode);
      if (!Number.isFinite(snapSeconds) || snapSeconds <= 0) return Math.round(value);
      const snapSliderStep = Math.max(1, (snapSeconds / duration) * SLIDER_MAX);
      return Math.round(value / snapSliderStep) * snapSliderStep;
    },
    [snapMode, duration]
  );

  const normalizeTrim = useCallback(
    (rawStart: number, rawEnd: number, anchor: "start" | "end" = "start") => {
      let nextStart = Math.max(0, Math.min(rawStart, SLIDER_MAX));
      let nextEnd = Math.max(0, Math.min(rawEnd, SLIDER_MAX));
      if (!losslessTrim) {
        nextStart = snapSliderValue(nextStart);
        nextEnd = snapSliderValue(nextEnd);
      }

      const keyframeTimes = losslessInfoRef.current?.keyframe_times ?? [];
      if (losslessTrim && duration > 0 && keyframeTimes.length > 0) {
        const snapped = snapLosslessTrimSliderRange(
          nextStart,
          nextEnd,
          duration,
          keyframeTimes,
          SLIDER_MAX
        );
        if (snapped) {
          nextStart = snapped.start;
          nextEnd = snapped.end;
        }
      }

      if (nextEnd - nextStart < MIN_TRIM_GAP) {
        if (anchor === "start") {
          nextEnd = Math.min(SLIDER_MAX, nextStart + MIN_TRIM_GAP);
          if (nextEnd - nextStart < MIN_TRIM_GAP) nextStart = nextEnd - MIN_TRIM_GAP;
        } else {
          nextStart = Math.max(0, nextEnd - MIN_TRIM_GAP);
          if (nextEnd - nextStart < MIN_TRIM_GAP) nextEnd = nextStart + MIN_TRIM_GAP;
        }
      }

      nextStart = Math.max(0, Math.min(nextStart, SLIDER_MAX - MIN_TRIM_GAP));
      nextEnd = Math.max(MIN_TRIM_GAP, Math.min(nextEnd, SLIDER_MAX));
      return {
        start: Math.round(nextStart),
        end: Math.round(nextEnd),
      };
    },
    [duration, losslessTrim, snapSliderValue]
  );

  const flushTrimState = useCallback(() => {
    trimStateRafRef.current = null;
    const pending = pendingTrimStateRef.current;
    pendingTrimStateRef.current = null;
    if (!pending) return;
    setStartVal(pending.start);
    setEndVal(pending.end);
  }, []);

  const scheduleTrimState = useCallback(
    (next: { start: number; end: number }) => {
      pendingTrimStateRef.current = next;
      if (trimStateRafRef.current !== null) return;
      trimStateRafRef.current = window.requestAnimationFrame(flushTrimState);
    },
    [flushTrimState]
  );

  const flushPendingTrimStateNow = useCallback(() => {
    if (trimStateRafRef.current !== null) {
      window.cancelAnimationFrame(trimStateRafRef.current);
      trimStateRafRef.current = null;
    }
    flushTrimState();
  }, [flushTrimState]);

  const applyTrim = useCallback(
    (rawStart: number, rawEnd: number, opts?: { record?: boolean; anchor?: "start" | "end" }) => {
      const anchor = opts?.anchor ?? "start";
      const record = opts?.record ?? true;
      const prev = { start: startValRef.current, end: endValRef.current };
      const next = normalizeTrim(rawStart, rawEnd, anchor);
      if (next.start === prev.start && next.end === prev.end) return null;
      previewRef.current?.stopPlayback();
      if (record) {
        pushUndoSnapshot(prev);
        redoStackRef.current = [];
        syncTrimHistorySize();
      }
      // Update refs synchronously so any same-frame read (commitPointerTrimChange,
      // rapid undo/redo) sees the new values rather than waiting for useEffect.
      startValRef.current = next.start;
      endValRef.current = next.end;
      scheduleTrimState(next);
      return next;
    },
    [normalizeTrim, pushUndoSnapshot, scheduleTrimState, syncTrimHistorySize]
  );

  const undoTrim = useCallback(() => {
    const target = undoStackRef.current.pop();
    if (!target) return;
    const next = losslessTrim ? normalizeTrim(target.start, target.end, "start") : target;
    const current = { start: startValRef.current, end: endValRef.current };
    if (next.start === current.start && next.end === current.end) {
      syncTrimHistorySize();
      return;
    }
    previewRef.current?.stopPlayback();
    redoStackRef.current.push(current);
    startValRef.current = next.start;
    endValRef.current = next.end;
    pendingTrimStateRef.current = null;
    if (trimStateRafRef.current !== null) {
      window.cancelAnimationFrame(trimStateRafRef.current);
      trimStateRafRef.current = null;
    }
    setStartVal(next.start);
    setEndVal(next.end);
    syncTrimHistorySize();
    setPreviewFocusNow(sliderValueToTime(next.start), false);
  }, [losslessTrim, normalizeTrim, setPreviewFocusNow, sliderValueToTime, syncTrimHistorySize]);

  const handleSnapshot = useCallback(
    async (pngBytes: Uint8Array) => {
      if (!filePath || snapshotInFlightRef.current) return;
      snapshotInFlightRef.current = true;
      try {
        let targetPath: string | null = null;
        if (outputDestination === "ask") {
          const stem = fileName.replace(/\.[^.]+$/, "") || "snapshot";
          const selected = await saveDialog({
            title: "Save Frame Snapshot",
            defaultPath: `${stem}-snapshot.png`,
            filters: [{ name: "PNG Image", extensions: ["png"] }],
          });
          if (!selected) return;
          targetPath = /\.png$/i.test(selected) ? selected : `${selected}.png`;
        } else {
          targetPath = await resolveOutputPath(
            filePath,
            outputDestination === "custom" ? customOutputDirectory : undefined,
            outputDestination === "source",
            "png"
          );
        }

        if (!targetPath) return;

        const savedPath = await saveSnapshotImage(
          targetPath,
          pngBytes,
          outputDestination === "ask"
        );
        const displayFileName = savedPath.split(/[/\\]/).pop() ?? "snapshot.png";

        if (completionAction === "none") {
          addToast("info", "Snapshot Saved", `Saved ${displayFileName}.`, {
            notifySystem: false,
          });
        } else if (completionAction === "copy") {
          try {
            await copyFileToClipboard(savedPath);
            addToast(
              "info",
              "Snapshot Saved & Copied",
              `Saved ${displayFileName} and copied to clipboard.`
            );
          } catch {
            await showInFileExplorer(savedPath).catch(() => {});
            addToast("info", "Snapshot Saved", `Saved ${displayFileName}.`);
          }
        } else {
          await showInFileExplorer(savedPath).catch(() => {});
          addToast("info", "Snapshot Saved", `Saved ${displayFileName}.`);
        }

        if (closeAppAfterExport) await closeProgram();
      } catch (err: unknown) {
        addToast("error", "Snapshot Failed", String(err));
      } finally {
        snapshotInFlightRef.current = false;
      }
    },
    [
      filePath,
      fileName,
      outputDestination,
      customOutputDirectory,
      completionAction,
      closeAppAfterExport,
      addToast,
      closeProgram,
    ]
  );

  useEffect(() => {
    const handleKeyDown = (e: KeyboardEvent) => {
      if ((e.metaKey || e.ctrlKey) && e.shiftKey && (e.key === "S" || e.key === "s")) {
        if (filePath) {
          e.preventDefault();
          void previewRef.current
            ?.captureCurrentFrame()
            .then((pngBytes) => handleSnapshot(pngBytes))
            .catch((err: unknown) => addToast("error", "Snapshot Failed", String(err)));
        }
      }
    };
    window.addEventListener("keydown", handleKeyDown);
    return () => window.removeEventListener("keydown", handleKeyDown);
  }, [filePath, handleSnapshot, addToast]);

  const redoTrim = useCallback(() => {
    const target = redoStackRef.current.pop();
    if (!target) return;
    const next = losslessTrim ? normalizeTrim(target.start, target.end, "start") : target;
    const current = { start: startValRef.current, end: endValRef.current };
    if (next.start === current.start && next.end === current.end) {
      syncTrimHistorySize();
      return;
    }
    previewRef.current?.stopPlayback();
    pushUndoSnapshot(current);
    startValRef.current = next.start;
    endValRef.current = next.end;
    pendingTrimStateRef.current = null;
    if (trimStateRafRef.current !== null) {
      window.cancelAnimationFrame(trimStateRafRef.current);
      trimStateRafRef.current = null;
    }
    setStartVal(next.start);
    setEndVal(next.end);
    syncTrimHistorySize();
    setPreviewFocusNow(sliderValueToTime(next.start), false);
  }, [
    losslessTrim,
    normalizeTrim,
    pushUndoSnapshot,
    setPreviewFocusNow,
    sliderValueToTime,
    syncTrimHistorySize,
  ]);

  const setInPoint = useCallback(() => {
    const pt = playheadTimeRef.current;
    if (pt === null || duration <= 0) return;
    const val = Math.round((pt / duration) * SLIDER_MAX);
    const next = applyTrim(val, endValRef.current, { anchor: "start" });
    setPreviewFocusNow(sliderValueToTime(next?.start ?? startValRef.current), false);
  }, [duration, applyTrim, setPreviewFocusNow, sliderValueToTime]);

  const setOutPoint = useCallback(() => {
    const pt = playheadTimeRef.current;
    if (pt === null || duration <= 0) return;
    const val = Math.round((pt / duration) * SLIDER_MAX);
    const next = applyTrim(startValRef.current, val, { anchor: "end" });
    setPreviewFocusNow(sliderValueToTime(next?.end ?? endValRef.current), false);
  }, [duration, applyTrim, setPreviewFocusNow, sliderValueToTime]);

  useEffect(() => {
    const requestId = losslessInfoRequestRef.current + 1;
    losslessInfoRequestRef.current = requestId;

    if (!losslessTrim || !filePath || !probeData || duration <= 0) {
      losslessInfoRef.current = null;
      setLosslessInfo(null);
      setLosslessInfoLoading(false);
      setLosslessInfoError(null);
      return;
    }

    setLosslessInfoLoading(true);
    setLosslessInfoError(null);
    const cacheKey = `${fileLoadGeneration}\0${filePath}`;
    const applyInfo = (info: LosslessTrimInfo) => {
      const keyframeTimes = info.keyframe_times;
      losslessInfoRef.current = info;
      setLosslessInfo(info);
      setLosslessInfoLoading(false);

      const snapped = snapLosslessTrimRange(
        sliderValueToTime(startValRef.current),
        sliderValueToTime(endValRef.current),
        duration,
        keyframeTimes
      );
      if (snapped) {
        const next = applyTrim(
          timeToTimelineValue(snapped.start, duration, SLIDER_MAX),
          timeToTimelineValue(snapped.end, duration, SLIDER_MAX),
          { anchor: "end" }
        );
        if (next) setPreviewFocusNow(sliderValueToTime(next.start), false);
      }
    };
    const cached = losslessInfoCacheRef.current;
    if (cached?.key === cacheKey) {
      applyInfo(cached.info);
      return;
    }

    getLosslessTrimInfo(filePath, requestId)
      .then((info) => {
        if (
          losslessInfoRequestRef.current !== requestId ||
          selectedFilePathRef.current !== filePath
        ) {
          return;
        }
        const keyframeTimes = normalizeLosslessKeyframes(info.keyframe_times, duration);
        if (keyframeTimes.length === 0) throw new Error("No usable keyframes were found.");
        const nextInfo = { ...info, keyframe_times: keyframeTimes };
        losslessInfoCacheRef.current = { key: cacheKey, info: nextInfo };
        applyInfo(nextInfo);
      })
      .catch((error: unknown) => {
        if (
          losslessInfoRequestRef.current !== requestId ||
          selectedFilePathRef.current !== filePath
        ) {
          return;
        }
        if (isFfmpegMissingError(error)) markFfmpegMissing();
        losslessInfoRef.current = null;
        setLosslessInfo(null);
        setLosslessInfoLoading(false);
        setLosslessInfoError(String(error));
      });

    return () => {
      if (losslessInfoRequestRef.current === requestId) {
        losslessInfoRequestRef.current += 1;
        void cancelLosslessTrimProbe(requestId).catch(() => {});
      }
    };
  }, [
    applyTrim,
    duration,
    filePath,
    fileLoadGeneration,
    losslessTrim,
    markFfmpegMissing,
    probeData,
    setPreviewFocusNow,
    sliderValueToTime,
  ]);

  // --- File loading ---
  const loadVideo = useCallback(
    async (path: string) => {
      if (compressing || cancelling || finalizingOutput) {
        addToast(
          "info",
          "Compression In Progress",
          "Cancel the current export before choosing another video."
        );
        return;
      }
      if (isBatchMode) leaveBatchMode();
      if (!SUPPORTED_VIDEO_EXTENSION.test(path)) {
        addToast(
          "warning",
          "Unsupported Video",
          "Choose an MP4, AVI, MOV, MKV, FLV, WMV, or WebM file."
        );
        return;
      }
      previewRef.current?.stopPlayback();
      const loadGeneration = loadGenerationRef.current + 1;
      loadGenerationRef.current = loadGeneration;
      selectedFilePathRef.current = path;
      losslessInfoCacheRef.current = null;
      setFileLoadGeneration(loadGeneration);
      setFilePath(path);
      setFileName(path.split(/[\\/]/).pop() ?? path);
      setAudioTrackSelection(null);
      probeDataRef.current = null;
      setProbeData(null);
      losslessInfoRef.current = null;
      setLosslessInfo(null);
      setLosslessInfoLoading(false);
      setLosslessInfoError(null);
      setLosslessOfferMode(false);
      setLosslessOfferTargetSize(null);
      setLoadingVideo(true);
      pointerGestureCleanupRef.current?.();
      pointerGestureCleanupRef.current = null;
      pointerHistoryStartRef.current = null;
      pendingTrimStateRef.current = null;
      if (trimStateRafRef.current !== null) {
        window.cancelAnimationFrame(trimStateRafRef.current);
        trimStateRafRef.current = null;
      }
      if (scrubPreviewRafRef.current !== null) {
        window.cancelAnimationFrame(scrubPreviewRafRef.current);
        scrubPreviewRafRef.current = null;
      }
      pendingScrubPreviewRef.current = null;
      previewFocusTimeRef.current = null;
      startValRef.current = 0;
      endValRef.current = SLIDER_MAX;
      playheadTimeRef.current = null;
      if (trimPlayheadElementRef.current) {
        trimPlayheadElementRef.current.hidden = true;
      }
      setCanSetInPoint(false);
      setCanSetOutPoint(false);
      setStartVal(0);
      setEndVal(SLIDER_MAX);
      setTimelineCenterVal(SLIDER_MAX / 2);
      setTimelineZoom(1);
      undoStackRef.current = [];
      redoStackRef.current = [];
      syncTrimHistorySize();
      resetProgress();
      setActiveBatchProgress(null);
      try {
        const data = await probeVideo(path);
        if (loadGenerationRef.current !== loadGeneration) return;
        probeDataRef.current = data;
        setProbeData(data);
      } catch (e) {
        if (loadGenerationRef.current !== loadGeneration) return;
        if (isFfmpegMissingError(e)) {
          markFfmpegMissing();
          setFileName(FFMPEG_MISSING_LOAD_MESSAGE);
        } else {
          // The path is retained separately for diagnostics, but the preview
          // must not enter its selected-media state when probing failed.
          setFilePath(null);
          setFileName(`Error loading video: ${e}`);
        }
        probeDataRef.current = null;
        setProbeData(null);
      } finally {
        if (loadGenerationRef.current === loadGeneration) {
          setLoadingVideo(false);
        }
      }
    },
    [
      addToast,
      cancelling,
      compressing,
      finalizingOutput,
      isBatchMode,
      leaveBatchMode,
      markFfmpegMissing,
      resetProgress,
      syncTrimHistorySize,
    ]
  );

  const loadBatch = useCallback(
    async (paths: readonly string[]) => {
      if (compressing || cancelling || finalizingOutput) {
        addToast(
          "info",
          "Compression In Progress",
          "Cancel the current export before choosing another video."
        );
        return;
      }
      const normalizedPaths = normalizeVideoPaths(paths, SUPPORTED_VIDEO_EXTENSION, pathPlatform);
      if (normalizedPaths.length === 0) {
        addToast(
          "warning",
          "Unsupported Video",
          "Choose MP4, AVI, MOV, MKV, FLV, WMV, or WebM files."
        );
        return;
      }
      if (normalizedPaths.length === 1) {
        await loadVideo(normalizedPaths[0]);
        return;
      }

      enterBatchMode();
      previewRef.current?.stopPlayback();
      selectedFilePathRef.current = null;
      setFilePath(null);
      setFileName(`${normalizedPaths.length} videos selected`);
      setProbeData(null);
      probeDataRef.current = null;
      setAudioTrackSelection(null);
      const loadGeneration = loadGenerationRef.current + 1;
      loadGenerationRef.current = loadGeneration;
      losslessInfoCacheRef.current = null;
      setFileLoadGeneration(loadGeneration);
      setLoadingVideo(true);
      setLosslessInfo(null);
      losslessInfoRef.current = null;
      setLosslessInfoLoading(false);
      setLosslessInfoError(null);
      clearLosslessOfferMode();
      batchCancelledRef.current = false;
      batchProbeDataRef.current.clear();
      batchProgressByIdRef.current.clear();
      setBatchLiveSummary(EMPTY_BATCH_LIVE_SUMMARY);
      setActiveBatchProgress(null);
      setBatchPaths(normalizedPaths);
      const nextQueue: BatchQueueItem[] = normalizedPaths.map((inputPath, id) => ({
        id,
        inputPath,
        status: "probing",
        progress: 0,
        message: "Reading details…",
      }));
      setBatchQueue([...nextQueue]);
      resetProgress();

      try {
        const probeGroupSize = 128;
        for (let offset = 0; offset < normalizedPaths.length; offset += probeGroupSize) {
          if (loadGenerationRef.current !== loadGeneration) return;
          const pathsToProbe = normalizedPaths.slice(offset, offset + probeGroupSize);

          let results: Awaited<ReturnType<typeof probeBatchVideos>>;
          try {
            results = await probeBatchVideos(pathsToProbe);
          } catch (error: unknown) {
            if (loadGenerationRef.current !== loadGeneration) return;
            if (isFfmpegMissingError(error)) markFfmpegMissing();
            const message = String(error);
            for (let index = 0; index < pathsToProbe.length; index += 1) {
              nextQueue[offset + index] = {
                ...nextQueue[offset + index],
                status: "failed",
                message,
              };
            }
            continue;
          }

          if (loadGenerationRef.current !== loadGeneration) return;
          results.forEach((result, resultIndex) => {
            if (result.data) batchProbeDataRef.current.set(offset + resultIndex, result.data);
            if (result.error && isFfmpegMissingError(result.error)) markFfmpegMissing();
            const id = offset + resultIndex;
            if (result.data) {
              nextQueue[id] = {
                ...nextQueue[id],
                status: "queued",
                details: formatBatchVideoDetails(result.data),
                message: "Ready",
              };
            } else {
              nextQueue[id] = {
                ...nextQueue[id],
                status: "failed",
                message: result.error ?? "FFprobe could not read this video.",
              };
            }
          });
        }
        if (loadGenerationRef.current === loadGeneration) setBatchQueue(nextQueue);
      } finally {
        if (loadGenerationRef.current === loadGeneration) setLoadingVideo(false);
      }
    },
    [
      addToast,
      cancelling,
      clearLosslessOfferMode,
      compressing,
      enterBatchMode,
      finalizingOutput,
      loadVideo,
      markFfmpegMissing,
      pathPlatform,
      resetProgress,
    ]
  );

  const loadSelection = useCallback(
    async (paths: readonly string[], preserveBatchPage = false) => {
      intakeRevisionRef.current += 1;
      if (!settingsLoadedRef.current) {
        pendingSelectionRef.current = [...paths];
        return;
      }

      if (compressing || cancelling || finalizingOutput) {
        addToast(
          "info",
          "Compression In Progress",
          "Cancel the current export before choosing another video."
        );
        return;
      }

      const scanGeneration = createImportScanId();
      importScanGenerationRef.current = scanGeneration;
      setSelectionScanning(true);
      setSelectionScanProgress({
        scanId: scanGeneration,
        itemsDiscovered: paths.length,
        videosFound: 0,
        foldersScanned: 0,
      });
      let expanded: ExpandedImportPaths;
      let unlisten: (() => void) | undefined;
      try {
        try {
          let lastShownScanProgress: ImportScanProgress | null = null;
          let scanProgressRaf: number | null = null;
          let scanProgressTimeout: ReturnType<typeof setTimeout> | null = null;
          let pendingScanProgress: ImportScanProgress | null = null;
          const flushScanProgress = () => {
            if (scanProgressRaf !== null) window.cancelAnimationFrame(scanProgressRaf);
            scanProgressRaf = null;
            if (scanProgressTimeout !== null) clearTimeout(scanProgressTimeout);
            scanProgressTimeout = null;
            const pending = pendingScanProgress;
            pendingScanProgress = null;
            if (!pending || scanGeneration !== importScanGenerationRef.current) return;
            // Only the displayed counters matter; skip flushes that would
            // re-render App and ExportSection with identical numbers.
            if (
              lastShownScanProgress &&
              lastShownScanProgress.itemsDiscovered === pending.itemsDiscovered &&
              lastShownScanProgress.videosFound === pending.videosFound &&
              lastShownScanProgress.foldersScanned === pending.foldersScanned
            ) {
              return;
            }
            lastShownScanProgress = pending;
            setSelectionScanProgress(pending);
          };
          unlisten = await listen<ImportScanProgress>("import-scan-progress", ({ payload }) => {
            if (
              payload.scanId !== scanGeneration ||
              scanGeneration !== importScanGenerationRef.current
            ) {
              return;
            }
            pendingScanProgress = payload;
            if (scanProgressRaf !== null || scanProgressTimeout !== null) return;
            // RAF pauses while the window is hidden/minimized, so fall back
            // to a ~250 ms timeout flush then (and race it against RAF so a
            // window hidden after scheduling still updates its counters).
            if (typeof document !== "undefined" && document.hidden) {
              scanProgressTimeout = setTimeout(flushScanProgress, 250);
            } else {
              scanProgressRaf = window.requestAnimationFrame(flushScanProgress);
              scanProgressTimeout = setTimeout(flushScanProgress, 250);
            }
          });
          const cancelScanProgressFlush = () => {
            if (scanProgressRaf !== null) window.cancelAnimationFrame(scanProgressRaf);
            scanProgressRaf = null;
            if (scanProgressTimeout !== null) clearTimeout(scanProgressTimeout);
            scanProgressTimeout = null;
            pendingScanProgress = null;
          };
          // Wrap unlisten so the finally block also cancels a pending flush.
          const rawUnlisten = unlisten;
          unlisten = () => {
            cancelScanProgressFlush();
            rawUnlisten();
          };
        } catch {
          // Importing still works when progress events are unavailable.
        }
        // Listener registration is asynchronous. A newer selection can start
        // while this call is waiting, so do not let the stale request claim a
        // newer backend scan generation after its listener finally resolves.
        if (scanGeneration !== importScanGenerationRef.current) return;
        expanded = await expandImportPaths([...paths], scanGeneration);
      } catch (error) {
        if (scanGeneration === importScanGenerationRef.current) {
          setSelectionScanning(false);
          setSelectionScanProgress(null);
          addToast("error", "Could Not Import Selection", String(error));
        }
        return;
      } finally {
        unlisten?.();
      }
      if (scanGeneration !== importScanGenerationRef.current) return;

      const normalizedPaths = normalizeVideoPaths(
        expanded.videoPaths,
        SUPPORTED_VIDEO_EXTENSION,
        pathPlatform
      );
      const importSummary = summarizeImportResults(expanded, normalizedPaths.length);
      if (importSummary.shouldReport) {
        addToast(importSummary.tone, importSummary.title, importSummary.message);
      }

      setSelectionScanning(false);
      setSelectionScanProgress(null);
      if (expanded.superseded) return;
      if (normalizedPaths.length > 1) {
        if (!preserveBatchPage) setBatchSelectionKey((key) => key + 1);
        await loadBatch(normalizedPaths);
      } else if (normalizedPaths.length === 1) {
        await loadVideo(normalizedPaths[0]);
      }
    },
    [addToast, cancelling, compressing, finalizingOutput, loadBatch, loadVideo, pathPlatform]
  );

  const markFrontendReady = useCallback(() => {
    if (
      !settingsLoadedRef.current ||
      !openFileListenerReadyRef.current ||
      frontendReadySentRef.current
    ) {
      return;
    }
    frontendReadySentRef.current = true;
    frontendReady().catch(() => {});
  }, []);

  useEffect(() => {
    settingsLoadedRef.current = settingsLoaded;
    if (!settingsLoaded) return;
    markFrontendReady();
    const pending = pendingSelectionRef.current;
    pendingSelectionRef.current = null;
    if (pending && pending.length > 0) void loadSelection(pending);
  }, [loadSelection, markFrontendReady, settingsLoaded]);

  const clearBatchQueue = useCallback(() => {
    if (loadingVideo || selectionScanning || compressing || cancelling || finalizingOutput) return;
    intakeRevisionRef.current += 1;
    previewRef.current?.stopPlayback();
    selectedFilePathRef.current = null;
    probeDataRef.current = null;
    losslessInfoRef.current = null;
    losslessInfoCacheRef.current = null;
    setFilePath(null);
    setFileName("Drop videos or a folder, or click Browse");
    setProbeData(null);
    setAudioTrackSelection(null);
    setLosslessInfo(null);
    setLosslessInfoLoading(false);
    setLosslessInfoError(null);
    clearLosslessOfferMode();
    resetProgress();
    leaveBatchMode();
  }, [
    cancelling,
    clearLosslessOfferMode,
    compressing,
    finalizingOutput,
    leaveBatchMode,
    loadingVideo,
    resetProgress,
    selectionScanning,
  ]);

  const removeBatchItem = useCallback(
    async (itemId: number) => {
      if (loadingVideo || compressing || cancelling || finalizingOutput) return;
      if (!batchQueue.some((item) => item.id === itemId)) return;
      await loadSelection(
        batchQueue.filter((item) => item.id !== itemId).map((item) => item.inputPath),
        true
      );
    },
    [batchQueue, cancelling, compressing, finalizingOutput, loadSelection, loadingVideo]
  );

  const updateBatchQueueOrder = useCallback((nextQueue: BatchQueueItem[]) => {
    setBatchQueue(nextQueue);
    setBatchPaths(nextQueue.map((item) => item.inputPath));
  }, []);

  const moveBatchItem = useCallback(
    (itemId: number, direction: BatchQueueMoveDirection) => {
      if (loadingVideo || compressing || cancelling || finalizingOutput) return;
      const nextQueue = moveBatchQueueItem(batchQueue, itemId, direction);
      if (nextQueue.every((item, index) => item.id === batchQueue[index]?.id)) return;
      updateBatchQueueOrder(nextQueue);
    },
    [batchQueue, cancelling, compressing, finalizingOutput, loadingVideo, updateBatchQueueOrder]
  );

  const reorderBatchItem = useCallback(
    (draggedItemId: number, targetItemId: number) => {
      if (loadingVideo || compressing || cancelling || finalizingOutput) return;
      const nextQueue = reorderBatchQueueItem(batchQueue, draggedItemId, targetItemId);
      if (nextQueue.every((item, index) => item.id === batchQueue[index]?.id)) return;
      updateBatchQueueOrder(nextQueue);
    },
    [batchQueue, cancelling, compressing, finalizingOutput, loadingVideo, updateBatchQueueOrder]
  );

  useEffect(() => {
    if (pendingTrimStateRef.current) return;
    startValRef.current = startVal;
    endValRef.current = endVal;
  }, [startVal, endVal]);

  useEffect(
    () => () => {
      if (trimStateRafRef.current !== null) {
        window.cancelAnimationFrame(trimStateRafRef.current);
      }
      if (scrubPreviewRafRef.current !== null) {
        window.cancelAnimationFrame(scrubPreviewRafRef.current);
      }
      if (playheadSeekRafRef.current !== null) {
        window.cancelAnimationFrame(playheadSeekRafRef.current);
      }
      pointerGestureCleanupRef.current?.();
      pointerGestureCleanupRef.current = null;
      dragListenersCleanupRef.current?.();
      dragListenersCleanupRef.current = null;
      if (encoderInputBlurTimeoutRef.current !== null) {
        clearTimeout(encoderInputBlurTimeoutRef.current);
        encoderInputBlurTimeoutRef.current = null;
      }
    },
    []
  );

  const browseFile = useCallback(async () => {
    try {
      const selected = await openDialog({
        multiple: true,
        filters: [
          { name: "Video", extensions: ["mp4", "avi", "mov", "mkv", "flv", "wmv", "webm"] },
        ],
      });
      if (selected) {
        await loadSelection(typeof selected === "string" ? [selected] : selected);
      }
    } catch (error) {
      addToast("error", "Could Not Open File Picker", String(error));
    }
  }, [addToast, loadSelection]);

  const browseFolder = useCallback(async () => {
    try {
      const selected = await openDialog({
        title: "Choose folders to import",
        directory: true,
        multiple: true,
        recursive: true,
      });
      if (selected) {
        await loadSelection(typeof selected === "string" ? [selected] : selected);
      }
    } catch (error) {
      addToast("error", "Could Not Choose Folder", String(error));
    }
  }, [addToast, loadSelection]);

  // Clipboard intake: native file paths win (no copy is made), then file
  // data from the paste event or the async Clipboard API is staged to a
  // temp file so it enters the same path-based intake as a dropped file.
  const pasteFromClipboard = useCallback(
    async (pastedFiles?: readonly File[]) => {
      if (clipboardPasteInFlightRef.current || compressing || cancelling || finalizingOutput)
        return;
      clipboardPasteInFlightRef.current = true;
      const revision = ++intakeRevisionRef.current;
      const isCurrent = () => revision === intakeRevisionRef.current;
      try {
        const videoPath = firstSupportedVideoPath(await readClipboardFilePaths().catch(() => []));
        if (!isCurrent()) return;
        if (videoPath) {
          await loadSelectionRef.current([videoPath]);
          return;
        }
        const file = pickClipboardVideoFile(pastedFiles ?? []) ?? (await readClipboardVideo());
        if (!isCurrent()) return;
        const extension = file && clipboardVideoExtension(file);
        if (!file || !extension) {
          addToast("info", "Nothing to Paste", "No video was found on the clipboard.");
          return;
        }
        if (file.size > MAX_CLIPBOARD_VIDEO_BYTES) {
          addToast("error", "Could Not Paste Video", "The pasted video exceeds the 512 MB limit.");
          return;
        }
        const path = await stageClipboardVideo(file, extension, isCurrent);
        if (!path) return;
        stagedClipboardPathsRef.current.add(path);
        if (isCurrent()) await loadSelectionRef.current([path]);
      } catch (error) {
        if (isCurrent()) addToast("error", "Could Not Paste Video", String(error));
      } finally {
        clipboardPasteInFlightRef.current = false;
        setClipboardPasteRevision((revision) => revision + 1);
      }
    },
    [addToast, compressing, cancelling, finalizingOutput]
  );

  useEffect(() => {
    if (
      !settingsLoaded ||
      clipboardPasteInFlightRef.current ||
      loadingVideo ||
      selectionScanning ||
      compressing ||
      cancelling ||
      finalizingOutput
    ) {
      return;
    }
    const stagedPaths = stagedClipboardPathsRef.current;
    for (const path of stagedPaths) {
      // A failed probe can clear filePath while the selected path still
      // supports retrying the probe.
      if (path === filePath || path === selectedFilePathRef.current || batchPaths.includes(path)) {
        continue;
      }
      stagedPaths.delete(path);
      void releaseStagedClipboardVideo(path).catch(() => {
        // A WebView or FFmpeg can still have the file open on Windows.
        // Retry after the next selection change, or on application exit.
        stagedPaths.add(path);
      });
    }
  }, [
    batchPaths,
    cancelling,
    clipboardPasteRevision,
    compressing,
    fileLoadGeneration,
    filePath,
    finalizingOutput,
    loadingVideo,
    selectionScanning,
    settingsLoaded,
  ]);

  const loadLatestRecording = useCallback(async () => {
    const revision = ++intakeRevisionRef.current;
    try {
      const path = await findLatestRecording();
      if (revision !== intakeRevisionRef.current) return;
      if (path) {
        await loadSelectionRef.current([path]);
      } else {
        addToast(
          "info",
          "No Recordings Found",
          "No recordings were found in the folders Vidcord checks."
        );
      }
    } catch (error) {
      if (revision === intakeRevisionRef.current)
        addToast("error", "Could Not Find Recordings", String(error));
    }
  }, [addToast]);

  const chooseCustomOutputDirectory = useCallback(async (): Promise<string | null> => {
    try {
      const selected = await openDialog({ directory: true, multiple: false });
      if (selected && typeof selected === "string") {
        setCustomOutputDirectory(selected);
        saveSettings({ custom_output_directory: selected });
        return selected;
      }
    } catch (error) {
      addToast("error", "Could Not Choose Folder", String(error));
    }
    return null;
  }, [addToast, saveSettings, setCustomOutputDirectory]);

  const changeOutputDestination = useCallback(
    async (destination: OutputDestination) => {
      if (destination === "custom" && !customOutputDirectory) {
        const selected = await chooseCustomOutputDirectory();
        if (!selected) return;
      }
      setOutputDestination(destination);
      saveSettings({ output_destination: destination });
    },
    [chooseCustomOutputDirectory, customOutputDirectory, saveSettings, setOutputDestination]
  );

  const changeCompletionAction = useCallback(
    (action: CompletionAction) => {
      setCompletionAction(action);
      saveSettings({ completion_action: action });
    },
    [saveSettings, setCompletionAction]
  );

  const changeCloseAppAfterExport = useCallback(
    (close: boolean) => {
      setCloseAppAfterExport(close);
      saveSettings({ close_app_after_export: close });
    },
    [saveSettings, setCloseAppAfterExport]
  );

  const restoreSettingsPreset = useCallback(
    (preset: SettingsPreset) => {
      if (isBatchMode) return;
      clearLosslessOfferMode();
      const restored = restoreSettings(preset.settings);
      const matchingEncoderIndex = restored.encoder_label
        ? encoders.findIndex((encoder) => encoder.label === restored.encoder_label)
        : -1;
      const nextEncoderIndex =
        matchingEncoderIndex >= 0
          ? matchingEncoderIndex
          : Math.max(0, Math.min(restored.encoder_index, Math.max(encoders.length - 1, 0)));
      setEncoderIdx(nextEncoderIndex);
      saveSettings(restored);
      addToast("success", "Preset Restored", `Loaded “${preset.name}”.`);
    },
    [
      addToast,
      clearLosslessOfferMode,
      encoders,
      isBatchMode,
      restoreSettings,
      saveSettings,
      setEncoderIdx,
    ]
  );

  const saveSettingsPreset = useCallback(
    (name: string) => {
      const currentEncoderLabel =
        encoders[encoderIdx]?.label ??
        (settingsRef.current.encoder_label as string | undefined) ??
        "";
      const preset = savePreset(name, getSettingsSnapshot(encoderIdx, currentEncoderLabel));
      if (preset) {
        addToast("success", "Preset Saved", `Saved “${preset.name}”.`);
      } else {
        addToast(
          "error",
          "Could Not Save Preset",
          `You can save up to ${MAX_SETTINGS_PRESETS} presets.`
        );
      }
      return preset;
    },
    [addToast, encoders, encoderIdx, getSettingsSnapshot, savePreset, settingsRef]
  );

  const deleteSettingsPreset = useCallback(
    (preset: SettingsPreset) => {
      const deleted = deletePreset(preset.id);
      if (deleted) {
        addToast("success", "Preset Deleted", `Removed “${deleted.name}”.`);
      }
    },
    [addToast, deletePreset]
  );

  const completeOutput = useCallback(
    async (outputPath: string) => {
      if (completionAction === "copy") {
        try {
          await copyFileToClipboard(outputPath);
          addToast(
            "success",
            "Compression Complete",
            "The output file was copied to the clipboard."
          );
        } catch (clipboardError) {
          try {
            await showInFileExplorer(outputPath);
            addToast(
              "warning",
              "Clipboard Unavailable",
              "The output file was saved and revealed instead."
            );
          } catch (revealError) {
            addToast("success", "Compression Complete", "The output file was saved.");
            addToast(
              "error",
              "Complete Action Failed",
              `${String(clipboardError)} Reveal also failed: ${String(revealError)}`
            );
          }
        }
      } else if (completionAction === "reveal") {
        try {
          await showInFileExplorer(outputPath);
          addToast("success", "Compression Complete", "The output file was revealed.");
        } catch (error) {
          addToast("success", "Compression Complete", "The output file was saved.");
          addToast("error", "Complete Action Failed", String(error));
        }
      } else {
        addToast("success", "Compression Complete", "The output file was saved.", {
          notifySystem: false,
        });
      }

      if (closeAppAfterExport) await closeProgram();
    },
    [addToast, closeAppAfterExport, closeProgram, completionAction]
  );

  const completeBatchOutputs = useCallback(
    async (outputPaths: readonly string[]) => {
      if (outputPaths.length === 0) return;
      if (completionAction === "none") return;

      if (completionAction === "copy") {
        try {
          await copyFilesToClipboard([...outputPaths]);
          addToast("success", "Batch Complete", `${outputPaths.length} output files were copied.`);
          return;
        } catch (clipboardError) {
          const revealErrors: string[] = [];
          for (const pathsInFolder of groupOutputPathsByFolder(outputPaths)) {
            try {
              await showFilesInFileExplorer(pathsInFolder);
            } catch (error) {
              revealErrors.push(String(error));
            }
          }
          if (revealErrors.length === 0) {
            addToast(
              "warning",
              "Clipboard Unavailable",
              "The batch outputs were saved and revealed instead."
            );
          } else {
            addToast("success", "Batch Complete", "The batch outputs were saved.");
            addToast(
              "error",
              "Complete Action Failed",
              `${String(clipboardError)} Reveal also failed: ${revealErrors.join("; ")}`
            );
          }
          return;
        }
      }

      const errors: string[] = [];
      for (const pathsInFolder of groupOutputPathsByFolder(outputPaths)) {
        try {
          await showFilesInFileExplorer(pathsInFolder);
        } catch (error) {
          errors.push(String(error));
        }
      }
      if (errors.length === 0) {
        addToast("success", "Batch Complete", "All output files were revealed and selected.");
      } else {
        addToast("success", "Batch Complete", "The batch outputs were saved.");
        addToast("error", "Complete Action Failed", errors.join("; "));
      }
    },
    [addToast, completionAction]
  );

  // --- OS file-open integrations ---
  // Route listener callbacks through a ref so we subscribe exactly once per
  // mount while always invoking the latest selection handler. Previously the empty
  // dep array + eslint-disable meant a stale loadVideo closure would be
  // retained if its identity ever changed.
  const loadSelectionRef = useRef(loadSelection);
  useEffect(() => {
    loadSelectionRef.current = loadSelection;
  }, [loadSelection]);

  useEffect(() => {
    let disposed = false;
    if (!isTauriRuntime()) return;
    const unsub = listen<string | string[]>("open-file", (e) => {
      const paths = Array.isArray(e.payload) ? e.payload : [e.payload];
      void loadSelectionRef.current(paths);
    });
    unsub
      .then(() => {
        if (disposed) return;
        openFileListenerReadyRef.current = true;
        markFrontendReady();
      })
      .catch(() => {});
    return () => {
      disposed = true;
      openFileListenerReadyRef.current = false;
      unsub.then((fn) => fn()).catch(() => {});
    };
  }, [markFrontendReady]);

  useEffect(() => {
    if (!isTauriRuntime()) return;
    const unlisten = listen<{ paths: string[] }>("tauri://drag-drop", (e) => {
      if (e.payload.paths.length > 0) void loadSelectionRef.current(e.payload.paths);
    });
    return () => {
      unlisten.then((fn: () => void) => fn()).catch(() => {});
    };
  }, []);

  // Ctrl+V / Cmd+V arrives as a paste event. Editable fields keep the
  // native paste; anywhere else the paste means "load the clipboard's
  // video", mirroring drag and drop. The event's File list is captured
  // synchronously because clipboardData is only readable during dispatch.
  const pasteFromClipboardRef = useRef(pasteFromClipboard);
  useEffect(() => {
    pasteFromClipboardRef.current = pasteFromClipboard;
  }, [pasteFromClipboard]);

  useEffect(() => {
    if (!isTauriRuntime() || modalOpen) return;
    const onPaste = (event: ClipboardEvent) => {
      if (isEditableTarget(event.target)) return;
      event.preventDefault();
      void pasteFromClipboardRef.current(
        event.clipboardData ? Array.from(event.clipboardData.files) : undefined
      );
    };
    window.addEventListener("paste", onPaste);
    return () => {
      window.removeEventListener("paste", onPaste);
    };
  }, [modalOpen]);

  useEffect(() => {
    const suppressContextMenu = (event: MouseEvent) => {
      if (preservesNativeContextMenu(event.target)) return;
      event.preventDefault();
    };
    window.addEventListener("contextmenu", suppressContextMenu);
    return () => {
      window.removeEventListener("contextmenu", suppressContextMenu);
    };
  }, []);

  // Keyboard shortcuts (only when a file is loaded and focus is outside native controls)
  useEffect(() => {
    if (!filePath || modalOpen) return;

    const onKeyDown = (e: KeyboardEvent) => {
      const undoShortcut = (e.metaKey || e.ctrlKey) && (e.key === "z" || e.key === "Z");
      const trimRangeFocused = targetMatches(e.target, "input[type='range']");
      if (undoShortcut && (!isEditableTarget(e.target) || trimRangeFocused)) {
        e.preventDefault();
        if (e.shiftKey) {
          redoTrim();
        } else {
          undoTrim();
        }
        return;
      }

      if (isEditableTarget(e.target)) return;

      if (e.key === " ") {
        if (isInteractiveTarget(e.target)) return;
        e.preventDefault();
        if (previewRef.current?.isPlaying()) {
          previewRef.current.stopPlayback();
        } else {
          previewRef.current?.startPlayback();
        }
        return;
      }

      const dur = probeData?.duration ?? 0;
      if (!dur) return;
      const coarseStep = Math.max(1, Math.round((SLIDER_MAX * 0.1) / dur));
      const fineStep = Math.max(1, Math.round((SLIDER_MAX * 0.02) / dur));

      if (e.key === ",") {
        e.preventDefault();
        const nextTime = Math.max(
          0,
          (previewRef.current?.getCurrentTime() ?? playheadTimeRef.current ?? 0) -
            FRAME_STEP_SECONDS
        );
        setPreviewFocusNow(nextTime, false);
      } else if (e.key === ".") {
        e.preventDefault();
        const nextTime = Math.min(
          duration,
          (previewRef.current?.getCurrentTime() ?? playheadTimeRef.current ?? 0) +
            FRAME_STEP_SECONDS
        );
        setPreviewFocusNow(nextTime, false);
      } else if (e.key === "j" || e.key === "J") {
        e.preventDefault();
        const nextTime = (startValRef.current / SLIDER_MAX) * duration;
        setPreviewFocusNow(nextTime, false);
      } else if (e.key === "k" || e.key === "K") {
        e.preventDefault();
        const nextTime = (endValRef.current / SLIDER_MAX) * duration;
        setPreviewFocusNow(nextTime, false);
      } else if (e.key === "[") {
        e.preventDefault();
        const next = applyTrim(startValRef.current - coarseStep, endValRef.current, {
          anchor: "start",
        });
        setPreviewFocusNow(sliderValueToTime(next?.start ?? startValRef.current), false);
      } else if (e.key === "]") {
        e.preventDefault();
        const next = applyTrim(startValRef.current, endValRef.current + coarseStep, {
          anchor: "end",
        });
        setPreviewFocusNow(sliderValueToTime(next?.end ?? endValRef.current), false);
      } else if (e.key === "r" || e.key === "R" || e.key === "u" || e.key === "U") {
        e.preventDefault();
        const next = applyTrim(0, SLIDER_MAX, { anchor: "end" });
        setPreviewFocusNow(sliderValueToTime(next?.start ?? startValRef.current), false);
      } else if (e.key === "i" || e.key === "I") {
        e.preventDefault();
        const pt = playheadTimeRef.current;
        if (pt === null) return;
        const currentVal = Math.max(0, Math.min(SLIDER_MAX, Math.round((pt / dur) * SLIDER_MAX)));
        const next = applyTrim(currentVal, endValRef.current, { anchor: "start" });
        setPreviewFocusNow(sliderValueToTime(next?.start ?? startValRef.current), false);
      } else if (e.key === "o" || e.key === "O") {
        e.preventDefault();
        const pt = playheadTimeRef.current;
        if (pt === null) return;
        const currentVal = Math.max(0, Math.min(SLIDER_MAX, Math.round((pt / dur) * SLIDER_MAX)));
        const next = applyTrim(startValRef.current, currentVal, { anchor: "end" });
        setPreviewFocusNow(sliderValueToTime(next?.end ?? endValRef.current), false);
      } else if (e.shiftKey && e.key === "ArrowLeft") {
        e.preventDefault();
        if (activeHandleRef.current === "start") {
          const next = applyTrim(startValRef.current - fineStep, endValRef.current, {
            anchor: "start",
          });
          setPreviewFocusNow(sliderValueToTime(next?.start ?? startValRef.current), false);
        } else {
          const next = applyTrim(startValRef.current, endValRef.current - fineStep, {
            anchor: "end",
          });
          setPreviewFocusNow(sliderValueToTime(next?.end ?? endValRef.current), false);
        }
      } else if (e.shiftKey && e.key === "ArrowRight") {
        e.preventDefault();
        if (activeHandleRef.current === "start") {
          const next = applyTrim(startValRef.current + fineStep, endValRef.current, {
            anchor: "start",
          });
          setPreviewFocusNow(sliderValueToTime(next?.start ?? startValRef.current), false);
        } else {
          const next = applyTrim(startValRef.current, endValRef.current + fineStep, {
            anchor: "end",
          });
          setPreviewFocusNow(sliderValueToTime(next?.end ?? endValRef.current), false);
        }
      }
    };

    window.addEventListener("keydown", onKeyDown);
    return () => window.removeEventListener("keydown", onKeyDown);
  }, [
    filePath,
    probeData,
    redoTrim,
    undoTrim,
    duration,
    applyTrim,
    setPreviewFocusNow,
    sliderValueToTime,
    modalOpen,
  ]);

  // --- Update check ---
  useEffect(() => {
    if (!settingsLoaded) return;
    const lastCheck = (settingsRef.current.update_last_check as number) ?? 0;
    if (Date.now() / 1000 - lastCheck < 6 * 3600) return;
    let cancelled = false;
    const timer = window.setTimeout(() => {
      checkForUpdates(CURRENT_VERSION)
        .then((r) => {
          if (cancelled) return;
          const channel = managedUpdateChannel(r);
          if (channel) {
            // Managed installs never see the update modal (the backend
            // reports no update for them); the footer names the channel
            // that delivers their updates instead.
            setUpdateChannel(channel);
          }
          if (r.update_available && r.latest_version && r.release_url) {
            const dismissed = settingsRef.current.update_dismissed_version as string | undefined;
            if (dismissed !== r.latest_version) {
              setUpdateInfo({
                version: r.latest_version,
                url: r.release_url,
                installerAvailable: r.installer_available === true,
                installerName: r.installer_name,
              });
            }
          }
        })
        .catch(() => {})
        // Advance the throttle timestamp on both success and failure so a
        // transient network error doesn't cause every subsequent app launch to
        // re-fire the request immediately.
        .finally(() => {
          if (!cancelled) saveSettings({ update_last_check: Date.now() / 1000 });
        });
    }, UPDATE_CHECK_DELAY_MS);

    return () => {
      cancelled = true;
      window.clearTimeout(timer);
    };
  }, [saveSettings, settingsLoaded]); // eslint-disable-line react-hooks/exhaustive-deps

  // --- Compression ---
  const startBatchImpl = useCallback(
    async (retryItemIds?: readonly number[]) => {
      const retryIds = retryItemIds ? new Set(retryItemIds) : null;
      const selectedItems = retryIds
        ? batchQueue.filter((item) => {
            const status = batchProgressByIdRef.current.get(item.id)?.phase ?? item.status;
            return retryIds.has(item.id) && isBatchItemRetryable(status);
          })
        : [...batchQueue];
      if (selectedItems.length === 0) {
        addToast(
          "info",
          retryIds ? "Nothing to Retry" : "Batch Not Ready",
          retryIds
            ? "There are no failed or cancelled items to retry."
            : "Select at least two videos."
        );
        return;
      }

      resetProgress();
      const previousProgress = new Map(batchProgressByIdRef.current);
      batchProgressByIdRef.current.clear();
      if (previousProgress.size > 0) {
        setBatchQueue((items) =>
          items.map((item) => {
            const progress = previousProgress.get(item.id);
            return progress
              ? {
                  ...item,
                  status: progress.phase,
                  progress: progress.item_percent,
                  message: progress.status,
                }
              : item;
          })
        );
      }
      setBatchLiveSummary(EMPTY_BATCH_LIVE_SUMMARY);
      setActiveBatchProgress(null);
      setCompressing(true);
      setLoadingVideo(true);
      batchCancelledRef.current = false;
      const probeFailures = new Map<number, string>();
      const stagedOutputPaths: string[] = [];
      let publicationCancelled = false;
      let publicationFailureMessage: string | undefined;
      const prepared: Array<{
        id: number;
        inputPath: string;
        probe: ProbeData;
        clipDuration: number;
        startTime: number;
        endTime: number;
        targetSize: number;
        encoderName: string;
        outputFps: number | null;
        audioTrackIndices: number[];
        removeAudio: boolean;
        scaleFilter: string | null;
      }> = [];
      const selectedIds = new Set(selectedItems.map((item) => item.id));
      const preparationQueueUpdates = new Map<number, Partial<BatchQueueItem>>();

      try {
        if (ffmpegMissing) {
          addToast("warning", "FFmpeg Not Found", FFMPEG_MISSING_TOAST_MESSAGE);
          return;
        }

        setBatchQueue((items) =>
          items.map((item) =>
            selectedIds.has(item.id)
              ? {
                  ...item,
                  status: "queued",
                  progress: 0,
                  message: "Preparing…",
                  outputPath: undefined,
                }
              : item
          )
        );

        const preset = QUALITY_PRESETS_BY_INDEX[qualityIdx] ?? QUALITY_PRESETS_BY_INDEX[0];
        const encoderName = encoders[encoderIdx]?.name ?? "libx264";
        const requestedFps = FPS_OPTIONS.find((option) => option.value === fpsOption)?.fps ?? null;

        for (const selectedItem of selectedItems) {
          if (batchCancelledRef.current) break;
          const id = selectedItem.id;
          const inputPath = selectedItem.inputPath;
          let data = batchProbeDataRef.current.get(id);
          if (!data) {
            try {
              data = await probeVideo(inputPath);
              batchProbeDataRef.current.set(id, data);
            } catch (error: unknown) {
              if (isFfmpegMissingError(error)) markFfmpegMissing();
              const message = String(error);
              probeFailures.set(id, message);
              preparationQueueUpdates.set(id, { status: "failed", progress: 100, message });
              continue;
            }
          }

          if (!data) {
            const message = "FFprobe could not read this video.";
            probeFailures.set(id, message);
            preparationQueueUpdates.set(id, { status: "failed", progress: 100, message });
            continue;
          }

          const trim = normalizeBatchTrimRange(
            data.duration,
            batchTrimStartSeconds,
            batchTrimEndSeconds
          );
          const clipDuration = batchClipDuration(data.duration, trim);
          if (clipDuration <= 0) {
            const message = "The selected trim leaves no usable video.";
            probeFailures.set(id, message);
            preparationQueueUpdates.set(id, { status: "failed", progress: 100, message });
            continue;
          }

          const sourceRate = validSourceFrameRate(data);
          const outputFps =
            requestedFps !== null && (sourceRate === null || requestedFps <= sourceRate)
              ? requestedFps
              : null;
          const audioTrackIndices = defaultAudioTrackIndices(data.audio_tracks);
          const effectiveRemoveAudio = removeAudio || audioTrackIndices.length === 0;
          const videoBitrate = resolveVideoBitrate(
            preset.size_mb,
            clipDuration,
            effectiveRemoveAudio,
            data.bitrate,
            effectiveAudioTrackCount(audioTrackIndices.length, audioMergeTracks)
          );
          if (videoBitrate === null) {
            const message = "Source bitrate is unavailable for this video.";
            probeFailures.set(id, message);
            preparationQueueUpdates.set(id, { status: "failed", progress: 100, message });
            continue;
          }

          const [cropWidth, cropHeight] = getCroppedDimensions(
            data.width,
            data.height,
            cropAspectRatio
          );
          prepared.push({
            id,
            inputPath,
            probe: data,
            clipDuration,
            startTime: trim.start,
            endTime: data.duration - trim.end,
            targetSize: preset.size_mb,
            encoderName,
            outputFps,
            audioTrackIndices,
            removeAudio: effectiveRemoveAudio,
            scaleFilter: buildScaleFilter(
              cropWidth,
              cropHeight,
              preset.target_h,
              null,
              encoderName
            ),
          });
          preparationQueueUpdates.set(id, {
            status: "queued",
            progress: 0,
            details: formatBatchVideoDetails(data),
            message: "Ready",
          });
        }

        if (batchCancelledRef.current) {
          for (const selectedItem of selectedItems) {
            if (probeFailures.has(selectedItem.id)) continue;
            preparationQueueUpdates.set(selectedItem.id, {
              status: "cancelled",
              progress: 0,
              message: "Batch preparation was cancelled.",
            });
          }
        }
        setBatchQueue((items) =>
          items.map((item) => {
            const update = preparationQueueUpdates.get(item.id);
            return update ? { ...item, ...update } : item;
          })
        );
        if (batchCancelledRef.current) return;
        if (prepared.length === 0) {
          addToast(
            "error",
            "Batch Could Not Start",
            "None of the selected videos could be probed."
          );
          return;
        }

        const outputPaths = await resolveBatchOutputPaths(
          prepared.map((item) => item.inputPath),
          outputDestination === "custom" ? customOutputDirectory : undefined,
          outputDestination === "source",
          outputDestination === "ask"
        );
        if (outputDestination === "ask") stagedOutputPaths.push(...outputPaths);
        const vaapiDevice = prepared[0].encoderName.endsWith("_vaapi")
          ? await getVaapiDevice().catch(() => null)
          : null;
        if (batchCancelledRef.current) {
          if (outputDestination === "ask") {
            await Promise.all(outputPaths.map((path) => discardStagedOutput(path).catch(() => {})));
          }
          return;
        }

        const items: BatchCompressItem[] = prepared.map((item, index) => ({
          id: item.id,
          opts: {
            input_path: item.inputPath,
            output_path: outputPaths[index],
            encoder: item.encoderName,
            video_bitrate_k:
              resolveVideoBitrate(
                item.targetSize,
                item.clipDuration,
                item.removeAudio,
                item.probe.bitrate,
                effectiveAudioTrackCount(item.audioTrackIndices.length, audioMergeTracks)
              ) ?? 100,
            source_video_bitrate_k: resolveSourceBitrateCeiling(item.probe.bitrate),
            target_size_mb: item.targetSize,
            start_time: item.startTime,
            end_time: item.endTime,
            remove_audio: item.removeAudio,
            audio_track_indices: item.audioTrackIndices,
            audio_normalize: audioNormalize,
            audio_merge_tracks: audioMergeTracks,
            crop_aspect_ratio: cropAspectRatio,
            output_fps: item.outputFps,
            source_fps: item.probe.frame_rate,
            scale_filter: item.scaleFilter,
            source_width: item.probe.width,
            source_height: item.probe.height,
            source_pix_fmt: item.probe.pix_fmt ?? null,
            source_color_transfer: item.probe.color_transfer ?? null,
            vaapi_device: vaapiDevice,
            gif_mode: false,
            lossless_trim: false,
            fallback_output_path: null,
            fallback_target_size_mb: null,
          },
        }));

        const done = await compressBatch(items);
        const finalOutputById = new Map<number, string>();
        const successfulResults = done.results.filter(
          (result) => result.success && typeof result.output_path === "string"
        );

        if (outputDestination === "ask") {
          if (done.cancelled) {
            publicationCancelled = successfulResults.length > 0;
            await Promise.all(
              successfulResults.map((result) =>
                discardStagedOutput(result.output_path!).catch(() => {})
              )
            );
          } else if (successfulResults.length > 0) {
            setFinalizingOutput(true);
            try {
              const selectedFolder = await openDialog({
                title: "Choose a folder for the batch outputs",
                directory: true,
                multiple: false,
              });
              if (typeof selectedFolder !== "string" || !selectedFolder) {
                publicationCancelled = true;
                await Promise.all(
                  successfulResults.map((result) =>
                    discardStagedOutput(result.output_path!).catch(() => {})
                  )
                );
                addToast("warning", "Save Cancelled", "The staged batch outputs were discarded.");
              } else {
                const destinations = await resolveBatchOutputPaths(
                  successfulResults.map((result) => result.input_path),
                  selectedFolder,
                  false,
                  false
                );
                const publication = await publishBatchStagedOutputs(
                  successfulResults.map((result) => result.output_path!),
                  destinations
                );
                publication.published_paths.forEach((published, index) => {
                  finalOutputById.set(successfulResults[index].id, published);
                });
                if (publication.error) {
                  publicationFailureMessage = publication.error;
                  await Promise.all(
                    successfulResults
                      .slice(publication.published_paths.length)
                      .map((result) => discardStagedOutput(result.output_path!).catch(() => {}))
                  );
                  addToast("error", "Could Not Save Batch Output", publication.error);
                }
              }
            } catch (error: unknown) {
              publicationFailureMessage = String(error);
              await Promise.all(
                successfulResults.map((result) =>
                  discardStagedOutput(result.output_path!).catch(() => {})
                )
              );
              addToast("error", "Could Not Save Batch Outputs", String(error));
            } finally {
              setFinalizingOutput(false);
            }
          }
        } else {
          for (const result of successfulResults) {
            finalOutputById.set(result.id, result.output_path!);
          }
        }

        const resultById = new Map(done.results.map((result) => [result.id, result]));
        const outputPathsForCompletion: string[] = [];
        const finalQueueById = new Map<number, BatchQueueItem>();
        const existingQueueById = new Map(batchQueue.map((item) => [item.id, item]));
        let successCount = 0;
        let failedCount = 0;
        let cancelledCount = 0;
        for (const selectedItem of selectedItems) {
          const id = selectedItem.id;
          const inputPath = selectedItem.inputPath;
          const existingItem = existingQueueById.get(id);
          const probedData = batchProbeDataRef.current.get(id);
          const item: BatchQueueItem = {
            id,
            inputPath,
            status: "queued",
            progress: 0,
            details:
              existingItem?.details ??
              (probedData ? formatBatchVideoDetails(probedData) : undefined),
          };
          const result = resultById.get(item.id);
          const probeFailure = probeFailures.get(item.id);
          if (probeFailure) {
            failedCount += 1;
            finalQueueById.set(item.id, {
              ...item,
              status: "failed",
              progress: 100,
              message: probeFailure,
            });
            continue;
          }
          if (!result) {
            if (done.cancelled) {
              cancelledCount += 1;
            } else {
              failedCount += 1;
            }
            finalQueueById.set(item.id, {
              ...item,
              status: done.cancelled ? "cancelled" : "failed",
              progress: 100,
              message: done.cancelled
                ? "Skipped because batch processing was cancelled."
                : "No result returned.",
            });
            continue;
          }
          const outputPath = finalOutputById.get(result.id);
          const outcome = classifyBatchResult(
            result,
            outputPath,
            publicationCancelled,
            publicationFailureMessage
          );
          if (outcome.status === "completed") {
            successCount += 1;
            outputPathsForCompletion.push(outcome.outputPath!);
          } else if (outcome.status === "cancelled") {
            cancelledCount += 1;
          } else {
            failedCount += 1;
          }
          finalQueueById.set(item.id, {
            ...item,
            status: outcome.status,
            progress: 100,
            message: outcome.message,
            ...(outcome.outputPath ? { outputPath: outcome.outputPath } : {}),
          });
        }
        setBatchQueue((queue) => queue.map((item) => finalQueueById.get(item.id) ?? item));
        batchProgressByIdRef.current.clear();
        setBatchLiveSummary(EMPTY_BATCH_LIVE_SUMMARY);
        setActiveBatchProgress(null);

        if (!done.cancelled && outputPathsForCompletion.length > 0) {
          await completeBatchOutputs(outputPathsForCompletion);
        }
        const summary = formatBatchCompletionSummary(
          done.cancelled || publicationCancelled,
          successCount,
          failedCount,
          cancelledCount
        );
        addToast(
          done.cancelled || publicationCancelled || failedCount > 0 ? "warning" : "success",
          "Batch Summary",
          summary,
          { notifySystem: completionAction !== "none" }
        );
        if (
          !done.cancelled &&
          !publicationCancelled &&
          failedCount === 0 &&
          cancelledCount === 0 &&
          outputPathsForCompletion.length > 0 &&
          closeAppAfterExport
        ) {
          await closeProgram();
        }
      } catch (error: unknown) {
        if (stagedOutputPaths.length > 0) {
          await Promise.all(
            stagedOutputPaths.map((path) => discardStagedOutput(path).catch(() => {}))
          );
        }
        if (isFfmpegMissingError(error)) markFfmpegMissing();
        if (!batchCancelledRef.current) {
          addToast("error", "Batch Failed", String(error));
          setBatchQueue((items) =>
            items.map((item) =>
              !selectedIds.has(item.id)
                ? item
                : { ...item, status: "failed", progress: 100, message: String(error) }
            )
          );
          batchProgressByIdRef.current.clear();
          setBatchLiveSummary(EMPTY_BATCH_LIVE_SUMMARY);
          setActiveBatchProgress(null);
        }
      } finally {
        setLoadingVideo(false);
        setCompressing(false);
        if (batchCancelledRef.current) {
          let interruptedCount = 0;
          for (const [id, progress] of batchProgressByIdRef.current) {
            if (progress.phase !== "encoding") continue;
            batchProgressByIdRef.current.set(id, {
              ...progress,
              phase: "cancelled",
              status: "Batch was cancelled before this video finished.",
            });
            interruptedCount += 1;
          }
          if (interruptedCount > 0) {
            setBatchLiveSummary((summary) => ({
              ...summary,
              cancelled: summary.cancelled + interruptedCount,
            }));
          }
        }
        setActiveBatchProgress(null);
      }
    },
    [
      addToast,
      audioMergeTracks,
      audioNormalize,
      batchQueue,
      batchTrimEndSeconds,
      batchTrimStartSeconds,
      completeBatchOutputs,
      closeAppAfterExport,
      closeProgram,
      completionAction,
      cropAspectRatio,
      customOutputDirectory,
      encoderIdx,
      encoders,
      ffmpegMissing,
      fpsOption,
      markFfmpegMissing,
      outputDestination,
      qualityIdx,
      removeAudio,
      resetProgress,
      setCompressing,
    ]
  );

  const retryBatchItem = useCallback(
    (itemId: number) => {
      if (loadingVideo || compressing || cancelling || finalizingOutput) return;
      const item = batchQueue.find((candidate) => candidate.id === itemId);
      const status = item && (batchProgressByIdRef.current.get(item.id)?.phase ?? item.status);
      if (!item || !status || !isBatchItemRetryable(status)) return;
      void startBatchRef.current([itemId]);
    },
    [batchQueue, cancelling, compressing, finalizingOutput, loadingVideo]
  );

  const retryFailedBatchItems = useCallback(() => {
    if (loadingVideo || compressing || cancelling || finalizingOutput) return;
    const retryableIds = batchQueue
      .filter((item) =>
        isBatchItemRetryable(batchProgressByIdRef.current.get(item.id)?.phase ?? item.status)
      )
      .map((item) => item.id);
    if (retryableIds.length > 0) void startBatchRef.current(retryableIds);
  }, [batchQueue, cancelling, compressing, finalizingOutput, loadingVideo]);

  const startBatch = useCallback(
    async (retryItemIds?: readonly number[]) => {
      if (exportInFlightRef.current) return;
      exportInFlightRef.current = true;
      dismissLosslessOfferToasts();
      try {
        await startBatchImpl(retryItemIds);
      } finally {
        exportInFlightRef.current = false;
      }
    },
    [startBatchImpl, dismissLosslessOfferToasts]
  );

  useEffect(() => {
    startBatchRef.current = startBatch;
  }, [startBatch]);

  const startCompressImpl = useCallback(async () => {
    if (selectionScanning) {
      addToast(
        "info",
        "Folder Scan In Progress",
        "Wait for the folder scan to finish before exporting."
      );
      return;
    }
    if (isBatchMode) {
      await startBatchImpl();
      return;
    }
    resetProgress();
    setCompressing(true);
    if (ffmpegMissing) {
      addToast("warning", "FFmpeg Not Found", FFMPEG_MISSING_TOAST_MESSAGE);
      setCompressing(false);
      return;
    }

    if (!filePath || !probeData) {
      addToast("warning", "Warning", "No file selected!");
      setCompressing(false);
      return;
    }
    const duration = probeData.duration;
    if (losslessTrim) {
      if (losslessInfoLoading) {
        addToast("info", "Preparing Lossless Trim", "Finding keyframes for this video.");
        setCompressing(false);
        return;
      }
      if (!losslessInfo) {
        addToast(
          "error",
          "Lossless Trim Unavailable",
          losslessInfoError ?? "Keyframe discovery failed. Choose another quality option."
        );
        setCompressing(false);
        return;
      }
    }
    let startTime = (startValRef.current / SLIDER_MAX) * duration;
    let endTime = (endValRef.current / SLIDER_MAX) * duration;
    let clipDuration = endTime - startTime;
    if (clipDuration <= 0) {
      addToast("warning", "Warning", "Invalid trim range.");
      setCompressing(false);
      return;
    }

    let targetSize: number | null;
    let targetH: number | null = null;
    let targetShort: number | null = null;
    let encoderName: string;
    let outputFps: number | null = null;

    if (gifMode) {
      const preset = GIF_PRESETS[gifQualityIdx] ?? GIF_PRESETS[0];
      targetSize = preset.sizeMb;
      targetH = preset.targetHeight;
      encoderName = gifOutputFormat === "webp" ? "libwebp_anim" : "gif";
      outputFps = gifFps;
    } else if (losslessTrim) {
      targetSize = null;
      encoderName = encoders[encoderIdx]?.name ?? "libx264";
    } else if (advancedMode) {
      const sizeText = advSize.trim();
      const sz = Number(sizeText);
      if (sizeText && (!Number.isFinite(sz) || sz <= 0)) {
        addToast("warning", "Warning", "Enter a valid target size in MB.");
        setCompressing(false);
        return;
      }
      targetSize = sizeText ? sz : null;
      targetShort = resolutionToShortSide(advResolution);
      const fpsText = advFps.trim();
      if (fpsText) {
        const fps = Number(fpsText);
        if (!Number.isFinite(fps) || fps <= 0 || fps > 1000) {
          addToast("warning", "Warning", "Enter a valid FPS value.");
          setCompressing(false);
          return;
        }
        outputFps = fps;
      }
      const customEnc = advEncoder.trim();
      if (customEnc) {
        const mapped = encoders.find((e) => e.label === customEnc || e.name === customEnc);
        encoderName = mapped?.name ?? customEnc;
      } else {
        encoderName = encoders[encoderIdx]?.name ?? "libx264";
      }
    } else {
      const preset = QUALITY_PRESETS_BY_INDEX[qualityIdx] ?? QUALITY_PRESETS_BY_INDEX[0];
      targetSize = preset.size_mb;
      targetH = preset.target_h;
      encoderName = encoders[encoderIdx]?.name ?? "libx264";
      const selectedFps =
        FPS_OPTIONS.find((option) => option.value === standardFpsValue)?.fps ?? null;
      if (selectedFps !== null && (sourceFrameRate === null || selectedFps <= sourceFrameRate)) {
        outputFps = selectedFps;
      }
    }

    const offerTargetSize = targetSize;
    const skipLosslessOffer = skipLosslessOfferRef.current;
    skipLosslessOfferRef.current = false;
    if (
      !losslessTrim &&
      !gifMode &&
      audioTrackSelection === null &&
      !skipLosslessOffer &&
      offerTargetSize !== null &&
      losslessTrimFitsTarget(offerTargetSize, clipDuration, probeData.bitrate)
    ) {
      setCompressing(false);
      const offerToastId = addToast(
        "info",
        "This clip may not need compression",
        `It should already fit under ${offerTargetSize} MB. You can keep the original picture and sound quality, but the cut points may move slightly.`,
        {
          durationMs: null,
          notifySystem: false,
          actions: [
            {
              label: "Keep original quality",
              onClick: () => {
                dismissLosslessOfferToasts();
                setLosslessOfferMode(true);
                setLosslessOfferTargetSize(offerTargetSize);
                setAdvancedMode(false);
                saveSettings({ advanced_mode: false });
                addToast(
                  "info",
                  "Original quality mode is on",
                  "Choose your start and end points again. The saved clip may start or end a little earlier than selected."
                );
              },
            },
            {
              label: "Compress anyway",
              onClick: () => {
                dismissLosslessOfferToasts();
                skipLosslessOfferRef.current = true;
                void startCompressRef.current();
              },
            },
          ],
        }
      );
      losslessOfferToastIdsRef.current.add(offerToastId);
      return;
    }

    const manualAudioTrackIndices =
      advancedMode && !gifMode && !losslessTrim ? activeAudioTrackIndices : null;
    const audioTrackIndicesForExport =
      gifMode || losslessTrim ? null : (manualAudioTrackIndices ?? defaultAudioTracks);
    const audioTrackCount =
      advancedMode && !gifMode && !losslessTrim
        ? activeAudioTrackIndices.length
        : defaultAudioTracks.length;
    const effectiveRemoveAudio =
      gifMode || removeAudio || (manualAudioTrackIndices !== null && audioTrackCount === 0);
    const videoBitrate = resolveVideoBitrate(
      targetSize,
      clipDuration,
      effectiveRemoveAudio,
      gifMode ? 0 : probeData.bitrate,
      effectiveAudioTrackCount(audioTrackCount, audioMergeTracks)
    );
    if (videoBitrate === null) {
      if (!losslessTrim) {
        addToast(
          "warning",
          "Source Bitrate Unavailable",
          "Enter a target size in MB because the source bitrate could not be determined."
        );
        setCompressing(false);
        return;
      }
    }
    const requestedVideoBitrate = videoBitrate ?? 100;

    // Output-path resolution and VAAPI discovery are independent, so keep
    // their IPC work parallel. Ask mode stages privately until encoding ends.
    const outputExtension: OutputExtension = gifMode ? gifOutputFormat : "mp4";
    const fallbackExtension = losslessTrim ? losslessInfo?.source_container_extension : null;
    const isVaapi = !gifMode && !losslessTrim && encoderName.endsWith("_vaapi");
    const preparation = beginPreparation();
    const outputPromise =
      outputDestination === "ask"
        ? resolveStagingOutputPath(filePath, outputExtension)
        : resolveOutputPath(
            filePath,
            outputDestination === "custom" ? customOutputDirectory : undefined,
            outputDestination === "source",
            outputExtension
          );
    const fallbackOutputPromise =
      losslessTrim && fallbackExtension && fallbackExtension !== outputExtension
        ? (outputDestination === "ask"
            ? resolveStagingOutputPath(filePath, fallbackExtension)
            : resolveOutputPath(
                filePath,
                outputDestination === "custom" ? customOutputDirectory : undefined,
                outputDestination === "source",
                fallbackExtension
              )
          ).then(
            (path) => path,
            () => null
          )
        : Promise.resolve<string | null>(null);
    const [outputResult, fallbackOutput, vaapiDevice] = await Promise.all([
      outputPromise.then(
        (path) => ({ path, error: null }),
        (error: unknown) => ({ path: null, error: String(error) })
      ),
      fallbackOutputPromise,
      isVaapi ? getVaapiDevice().catch(() => null) : Promise.resolve(null),
    ]);
    if (!finishPreparation(preparation)) return;
    if (!outputResult.path) {
      addToast("error", "Could Not Choose Output", outputResult.error ?? "Unknown error");
      setCompressing(false);
      return;
    }
    const resolvedOutput = outputResult.path;
    const [cw, ch] = getCroppedDimensions(probeData.width, probeData.height, cropAspectRatio);

    const outputPath = await compressVideo({
      input_path: filePath,
      output_path: resolvedOutput,
      encoder: encoderName,
      video_bitrate_k: requestedVideoBitrate,
      source_video_bitrate_k: gifMode ? null : resolveSourceBitrateCeiling(probeData.bitrate),
      target_size_mb: losslessTrim ? null : targetSize,
      start_time: startTime,
      end_time: endTime,
      remove_audio: effectiveRemoveAudio,
      audio_track_indices: audioTrackIndicesForExport,
      audio_normalize: losslessTrim ? false : audioNormalize,
      audio_merge_tracks: losslessTrim ? false : audioMergeTracks,
      crop_aspect_ratio: losslessTrim ? "off" : cropAspectRatio,
      output_fps: losslessTrim ? null : outputFps,
      source_fps: probeData.frame_rate,
      scale_filter: losslessTrim
        ? null
        : buildScaleFilter(cw, ch, targetH, targetShort, encoderName),
      source_width: probeData.width,
      source_height: probeData.height,
      source_pix_fmt: probeData.pix_fmt ?? null,
      source_color_transfer: probeData.color_transfer ?? null,
      vaapi_device: vaapiDevice,
      gif_mode: gifMode,
      gif_output_format: gifMode ? gifOutputFormat : "gif",
      lossless_trim: losslessTrim,
      fallback_output_path: fallbackOutput,
      fallback_target_size_mb: losslessOfferMode ? losslessOfferTargetSize : null,
    }).catch((e) => {
      if (String(e).includes("Cancelled")) {
        return null;
      } else if (isFfmpegMissingError(e)) {
        markFfmpegMissing();
        addToast("error", "FFmpeg Not Found", FFMPEG_MISSING_TOAST_MESSAGE);
      } else {
        addToast("error", "Error", String(e));
      }
      setCompressing(false);
      return null;
    });

    if (outputPath && outputDestination === "ask") {
      setFinalizingOutput(true);
      try {
        const stem = fileName.replace(/\.[^.]+$/, "") || "video";
        const actualOutputExtension = outputExtensionForPath(outputPath, outputExtension);
        let savedOutput: string | null = null;
        while (!savedOutput) {
          const selected = await saveDialog({
            title:
              actualOutputExtension === "gif"
                ? "Save GIF"
                : actualOutputExtension === "webp"
                  ? "Save WebP"
                  : "Save trimmed video",
            defaultPath: `${stem}-vidcord.${actualOutputExtension}`,
            filters: [
              actualOutputExtension === "gif"
                ? { name: "GIF Image", extensions: ["gif"] }
                : actualOutputExtension === "webp"
                  ? { name: "WebP Image", extensions: ["webp"] }
                  : {
                      name: "Video",
                      extensions: ["mp4", "mov", "mkv", "webm", "avi", "flv", "wmv"],
                    },
            ],
          });
          if (!selected) {
            await discardStagedOutput(outputPath).catch(() => {});
            addToast("warning", "Save Cancelled", "The compressed output was discarded.");
            return;
          }
          const hasExtension = new RegExp(`\\.(${actualOutputExtension})$`, "i").test(selected);
          const destination = hasExtension ? selected : `${selected}.${actualOutputExtension}`;
          savedOutput = await publishStagedOutput(outputPath, destination).catch((error) => {
            addToast("error", "Could Not Save Output", String(error));
            return null;
          });
        }
        await completeOutput(savedOutput);
      } catch (error) {
        await discardStagedOutput(outputPath).catch(() => {});
        addToast("error", "Could Not Save Output", String(error));
      } finally {
        setFinalizingOutput(false);
      }
    } else if (outputPath) {
      await completeOutput(outputPath);
    }
  }, [
    filePath,
    isBatchMode,
    probeData,
    ffmpegMissing,
    gifMode,
    gifQualityIdx,
    gifFps,
    advancedMode,
    losslessTrim,
    losslessOfferMode,
    losslessOfferTargetSize,
    losslessInfo,
    losslessInfoLoading,
    losslessInfoError,
    advSize,
    advResolution,
    advFps,
    advEncoder,
    standardFpsValue,
    sourceFrameRate,
    qualityIdx,
    encoderIdx,
    encoders,
    removeAudio,
    audioNormalize,
    audioMergeTracks,
    gifOutputFormat,
    activeAudioTrackIndices,
    audioTrackSelection,
    defaultAudioTracks,
    cropAspectRatio,
    outputDestination,
    customOutputDirectory,
    fileName,
    completeOutput,
    addToast,
    markFfmpegMissing,
    saveSettings,
    setAdvancedMode,
    setCompressing,
    beginPreparation,
    finishPreparation,
    resetProgress,
    selectionScanning,
    startBatchImpl,
    dismissLosslessOfferToasts,
  ]);

  const startCompress = useCallback(async () => {
    if (exportInFlightRef.current) return;
    exportInFlightRef.current = true;
    dismissLosslessOfferToasts();
    try {
      await startCompressImpl();
    } finally {
      exportInFlightRef.current = false;
    }
  }, [startCompressImpl, dismissLosslessOfferToasts]);

  useEffect(() => {
    startCompressRef.current = startCompress;
  }, [startCompress]);

  const handleCancelCompression = useCallback(() => {
    if (isBatchMode) batchCancelledRef.current = true;
    void cancelCompress();
  }, [cancelCompress, isBatchMode]);

  const loadListedEncoders = useCallback(async () => {
    let fallbackNames: string[] | null = null;
    const text = await listFfmpegVideoEncoders().catch((e) => {
      if (isFfmpegMissingError(e)) {
        markFfmpegMissing();
        fallbackNames = [];
        return FFMPEG_MISSING_TOAST_MESSAGE;
      }
      return `Error: ${e}`;
    });
    setListedEncoderNames(fallbackNames ?? parseListedEncoderNames(text));
    return text;
  }, [markFfmpegMissing]);

  const showEncoders = useCallback(async () => {
    const text = await loadListedEncoders();
    setEncodersDialogText(text);
  }, [loadListedEncoders]);

  const closeEncodersDialog = useCallback(() => {
    setEncodersDialogText(null);
  }, []);

  useEffect(() => {
    if (!settingsLoaded || !advancedMode || listedEncoderNames.length > 0) return;
    loadListedEncoders().catch(() => {});
  }, [advancedMode, listedEncoderNames.length, loadListedEncoders, settingsLoaded]);

  const installUpdate = useCallback(
    async (releaseTag: string) => {
      if (!releaseTagIsNewerThan(releaseTag, CURRENT_VERSION)) {
        addToast(
          "error",
          "Update Failed",
          `${releaseTag} is not newer than the installed version (${DISPLAY_VERSION}).`
        );
        return;
      }
      setInstallingUpdate(true);
      try {
        const result = await downloadAndOpenUpdateInstaller(releaseTag);
        if (pathPlatform === "linux") {
          // Linux AppImages cannot be relaunched in place: the single-instance
          // guard would kill the new copy, so the backend reveals the download
          // instead of opening it.
          addToast(
            "success",
            "Update Downloaded",
            `${result.installer_name} was downloaded. Quit vidcord, replace your old AppImage with it, then relaunch.`
          );
        } else {
          addToast(
            "success",
            "Installer Opened",
            `${result.installer_name} was downloaded and opened.`
          );
        }
        setUpdateInfo(null);
      } catch (e) {
        addToast("error", "Update Failed", String(e));
      } finally {
        setInstallingUpdate(false);
      }
    },
    [addToast, pathPlatform]
  );

  const dismissUpdate = useCallback(() => {
    if (!updateInfo || installingUpdate) return;
    saveSettings({ update_dismissed_version: updateInfo.version });
    setUpdateInfo(null);
  }, [installingUpdate, saveSettings, updateInfo]);

  useEffect(() => {
    installingUpdateRef.current = installingUpdate;
  }, [installingUpdate]);

  useEffect(() => {
    const appContent = appContentRef.current;
    if (!modalOpen || !appContent) return;

    appContent.inert = true;
    return () => {
      appContent.inert = false;
    };
  }, [modalOpen]);

  useEffect(() => {
    if (!showUpdateModal || !updateInfo) return;

    const previouslyFocused =
      document.activeElement instanceof HTMLElement ? document.activeElement : null;
    updatePreviousFocusRef.current = previouslyFocused;

    const focusFrame = window.requestAnimationFrame(() => {
      const primaryAction = updatePrimaryActionRef.current;
      if (primaryAction && !primaryAction.disabled) {
        primaryAction.focus();
        return;
      }
      updateModalRef.current
        ?.querySelector<HTMLElement>(
          "button:not([disabled]), [href], [tabindex]:not([tabindex='-1'])"
        )
        ?.focus();
    });

    const handleModalKeyDown = (event: KeyboardEvent) => {
      const modal = updateModalRef.current;
      if (!modal) return;

      if (event.key === "Escape") {
        event.preventDefault();
        event.stopPropagation();
        if (!installingUpdateRef.current) {
          saveSettings({ update_dismissed_version: updateInfo.version });
          setUpdateInfo(null);
        }
        return;
      }

      if (event.key !== "Tab") return;

      const focusable = Array.from(
        modal.querySelectorAll<HTMLElement>(
          "button:not([disabled]), [href], input:not([disabled]), select:not([disabled]), " +
            "textarea:not([disabled]), [tabindex]:not([tabindex='-1'])"
        )
      ).filter((element) => element.getClientRects().length > 0);

      event.preventDefault();
      event.stopPropagation();
      if (focusable.length === 0) {
        modal.focus();
        return;
      }

      const activeIndex = focusable.indexOf(document.activeElement as HTMLElement);
      const nextIndex = event.shiftKey
        ? activeIndex <= 0
          ? focusable.length - 1
          : activeIndex - 1
        : activeIndex < 0 || activeIndex === focusable.length - 1
          ? 0
          : activeIndex + 1;
      focusable[nextIndex].focus();
    };

    document.addEventListener("keydown", handleModalKeyDown, true);
    return () => {
      window.cancelAnimationFrame(focusFrame);
      document.removeEventListener("keydown", handleModalKeyDown, true);

      const focusTarget = updatePreviousFocusRef.current;
      updatePreviousFocusRef.current = null;
      if (focusTarget?.isConnected) {
        window.requestAnimationFrame(() => focusTarget.focus());
      }
    };
  }, [saveSettings, showUpdateModal, updateInfo]);

  const reprobeSelectedVideo = useCallback(async () => {
    const selectedPath = selectedFilePathRef.current;
    if (!selectedPath || probeDataRef.current) return;
    await loadSelectionRef.current([selectedPath]);
  }, []);

  const retryFfmpegDetection = useCallback(async () => {
    const available = await refreshEncoders().catch(() => false);
    if (available) {
      await reprobeSelectedVideo();
      addToast("success", "FFmpeg Ready", "FFmpeg is now available.");
    } else {
      addToast("warning", "Still Missing", "FFmpeg is still not detected on PATH.");
    }
  }, [addToast, refreshEncoders, reprobeSelectedVideo]);

  // Windows recovery no longer auto-probes shared drive-root folders such
  // as C:\ffmpeg: executing binaries from a location another local account
  // could populate is a trust decision, so the user picks the folder here
  // and it is persisted as the only manual location recovery will probe.
  const chooseFfmpegDirectory = useCallback(async () => {
    try {
      const selected = await openDialog({ directory: true, multiple: false });
      if (selected && typeof selected === "string") {
        saveSettings({ ffmpeg_manual_directory: selected });
        // The backend reads the persisted setting during recovery, so the
        // debounced save must land before the re-probe starts.
        await flushSettings().catch(() => {});
        await retryFfmpegDetection();
      }
    } catch (error) {
      addToast("error", "Could Not Choose Folder", String(error));
    }
  }, [addToast, flushSettings, retryFfmpegDetection, saveSettings]);

  const installFfmpeg = useCallback(async () => {
    setInstallingFfmpeg(true);
    try {
      const os = await getOs().catch(() => "unknown");

      const showInstallResult = (result: FfmpegInstallResult) => {
        if (result.status === "installed" || result.status === "already_available") {
          addToast("success", "FFmpeg Setup", result.message);
        } else if (result.status === "needs_manual_download") {
          addToast("info", "Manual Download Needed", result.message);
        } else if (result.status === "requires_privileged") {
          addToast("info", "Admin Permission Needed", result.message);
        } else if (result.status === "unsupported") {
          addToast("info", "Manual Step Needed", result.message);
        } else {
          addToast("error", "Install Failed", result.message);
        }
        if (result.hint_command) {
          addToast("info", "Install Command", result.hint_command);
        }
        if (result.guide_url) {
          openExternalUrl(result.guide_url).catch(() => {});
        }
      };

      let result = await installFfmpegDependency(false).catch((e) => ({
        status: "failed" as const,
        message: String(e),
        hint_command: null,
        guide_url: null,
      }));

      if (result.status === "requires_privileged" && os === "linux") {
        const approved = window.confirm(
          "Installing FFmpeg on Linux needs elevated privileges. Run the installer command now? On Arch Linux, this also performs a full system upgrade to avoid an unsupported partial upgrade."
        );
        if (approved) {
          result = await installFfmpegDependency(true).catch((e) => ({
            status: "failed" as const,
            message: String(e),
            hint_command: null,
            guide_url: null,
          }));
        }
      }

      const available = await refreshEncoders().catch(() => false);
      if (available) {
        await reprobeSelectedVideo();
      }
      showInstallResult(result);
    } finally {
      setInstallingFfmpeg(false);
    }
  }, [addToast, refreshEncoders, reprobeSelectedVideo]);

  // --- Derived values ---
  // Memoized because these drive the trim slider overlay and time labels
  // on every pointermove during scrub — recomputing on unrelated re-renders
  // wastes cycles.
  const startTime = useMemo(() => (startVal / SLIDER_MAX) * duration, [startVal, duration]);
  const endTime = useMemo(() => (endVal / SLIDER_MAX) * duration, [endVal, duration]);
  const selectedDuration = useMemo(() => Math.max(0, endTime - startTime), [startTime, endTime]);
  const selectedDurationPct = useMemo(() => {
    if (duration <= 0) return 0;
    return Math.max(0, Math.min(100, (selectedDuration / duration) * 100));
  }, [duration, selectedDuration]);

  const { start: viewStartVal, end: viewEndVal } = useMemo(
    () => getTimelineViewBounds(timelineCenterVal, timelineZoom, SLIDER_MAX, MIN_TRIM_GAP),
    [timelineCenterVal, timelineZoom]
  );

  const toViewPct = useCallback(
    (value: number) => {
      if (viewEndVal <= viewStartVal) return 0;
      return Math.max(
        0,
        Math.min(100, ((value - viewStartVal) / (viewEndVal - viewStartVal)) * 100)
      );
    },
    [viewStartVal, viewEndVal]
  );

  const startPct = useMemo(() => toViewPct(startVal), [startVal, toViewPct]);
  const endPct = useMemo(() => toViewPct(endVal), [endVal, toViewPct]);

  const trimReady = Boolean(filePath && probeData && duration > 0);

  // Single memo computes the predicted encoder name. The prior
  // implementation built a parallel array of { ...e, lowerName } on every
  // `encoders` change (new object identity per entry), which defeated
  // referential memoization for downstream consumers.
  const predictedEncoder = useMemo(() => {
    if (!advEncoder) return undefined;
    const lower = advEncoder.toLowerCase();
    for (const enc of encoders) {
      if (enc.name.toLowerCase().startsWith(lower)) return enc.name;
    }
    for (const name of listedEncoderNames) {
      if (name.toLowerCase().startsWith(lower)) return name;
    }
    return undefined;
  }, [advEncoder, encoders, listedEncoderNames]);

  const showPrediction = predictedEncoder !== undefined && predictedEncoder !== advEncoder;

  const encoderAutocompleteOptions = useMemo(
    () => Array.from(new Set([...encoders.map((enc) => enc.name), ...listedEncoderNames])),
    [encoders, listedEncoderNames]
  );

  const filteredEncoderOptions = useMemo(() => {
    const query = advEncoder.trim().toLowerCase();
    if (!query) return encoderAutocompleteOptions.slice(0, 10);
    const starts = encoderAutocompleteOptions.filter((option) =>
      option.toLowerCase().startsWith(query)
    );
    const contains = encoderAutocompleteOptions.filter((option) => {
      const lower = option.toLowerCase();
      return !lower.startsWith(query) && lower.includes(query);
    });
    return [...starts, ...contains].slice(0, 10);
  }, [advEncoder, encoderAutocompleteOptions]);

  useEffect(() => {
    setActiveEncoderOption(0);
  }, [advEncoder, filteredEncoderOptions.length]);

  const showEncoderOptions =
    !losslessTrim && encoderInputFocused && filteredEncoderOptions.length > 0;

  const acceptEncoderOption = useCallback(
    (option: string) => {
      setAdvEncoder(option);
      saveSettings({ advanced_encoder: option });
      setEncoderInputFocused(false);
    },
    [saveSettings, setAdvEncoder]
  );

  // Playback time is transient: update the compositor-owned playhead element
  // directly instead of re-rendering the entire App and trim subtree for every
  // native `timeupdate` event. Only the two derived button-enabled booleans
  // enter React state, and React bails out while they remain unchanged.
  // Stable identity: PreviewPane is memoized, so an inline arrow here would
  // re-render it on every App render (e.g. every trim-slider move).
  const handlePreviewPlaybackError = useCallback(
    (message: string) => addToast("error", "Preview failed", message),
    [addToast]
  );

  const handleSnapshotError = useCallback(
    (message: string) => addToast("error", "Snapshot Failed", message),
    [addToast]
  );

  const handlePreviewTimeUpdate = useCallback(
    (next: number | null) => {
      playheadTimeRef.current = next;
      const playhead = trimPlayheadElementRef.current;
      if (next === null || duration <= 0) {
        if (playhead) playhead.hidden = true;
        setCanSetInPoint(false);
        setCanSetOutPoint(false);
        return;
      }

      const value = (next / duration) * SLIDER_MAX;
      if (playhead) {
        const visible = value >= viewStartVal && value <= viewEndVal;
        playhead.hidden = !visible;
        if (visible) {
          playhead.style.transform = `translateX(${toViewPct(value)}%)`;
        }
      }

      if (!trimReady) {
        setCanSetInPoint(false);
        setCanSetOutPoint(false);
        return;
      }
      const normalizedValue = Math.round(value);
      const nextIn = normalizeTrim(normalizedValue, endValRef.current, "start");
      const nextOut = normalizeTrim(startValRef.current, normalizedValue, "end");
      const inEnabled = nextIn.start !== startValRef.current || nextIn.end !== endValRef.current;
      const outEnabled = nextOut.start !== startValRef.current || nextOut.end !== endValRef.current;
      setCanSetInPoint((current) => (current === inEnabled ? current : inEnabled));
      setCanSetOutPoint((current) => (current === outEnabled ? current : outEnabled));
    },
    [duration, normalizeTrim, toViewPct, trimReady, viewEndVal, viewStartVal]
  );

  useEffect(() => {
    handlePreviewTimeUpdate(playheadTimeRef.current);
  }, [handlePreviewTimeUpdate]);

  const commitPointerTrimChange = useCallback(() => {
    pointerGestureCleanupRef.current?.();
    pointerGestureCleanupRef.current = null;
    const started = pointerHistoryStartRef.current;
    pointerHistoryStartRef.current = null;
    const activeValue = activeHandleRef.current === "end" ? endValRef.current : startValRef.current;
    finishPreviewScrub(sliderValueToTime(activeValue));
    if (!started) return;
    const now = { start: startValRef.current, end: endValRef.current };
    if (started.start === now.start && started.end === now.end) return;
    flushPendingTrimStateNow();
    pushUndoSnapshot(started);
    redoStackRef.current = [];
    syncTrimHistorySize();
  }, [
    finishPreviewScrub,
    flushPendingTrimStateNow,
    pushUndoSnapshot,
    sliderValueToTime,
    syncTrimHistorySize,
  ]);

  const beginPointerTrimChange = useCallback(() => {
    if (pointerHistoryStartRef.current) {
      commitPointerTrimChange();
    }
    previewRef.current?.stopPlayback();
    const activeValue = activeHandleRef.current === "end" ? endValRef.current : startValRef.current;
    setPreviewFocusNow(sliderValueToTime(activeValue), true);
    pointerHistoryStartRef.current = {
      start: startValRef.current,
      end: endValRef.current,
    };

    const finishGesture = () => commitPointerTrimChange();
    window.addEventListener("pointerup", finishGesture, { once: true });
    window.addEventListener("pointercancel", finishGesture, { once: true });
    window.addEventListener("blur", finishGesture, { once: true });
    pointerGestureCleanupRef.current = () => {
      window.removeEventListener("pointerup", finishGesture);
      window.removeEventListener("pointercancel", finishGesture);
      window.removeEventListener("blur", finishGesture);
    };
  }, [commitPointerTrimChange, setPreviewFocusNow, sliderValueToTime]);

  const handleRangeDragStart = useCallback(
    (e: React.MouseEvent<HTMLDivElement>) => {
      const wrap = trimWrapRef.current;
      if (!wrap) return;
      e.preventDefault();

      const rect = wrap.getBoundingClientRect();
      if (rect.width <= 0) return;

      activeHandleRef.current = "start";
      const originX = e.clientX;
      const originStart = startValRef.current;
      const originEnd = endValRef.current;
      const span = originEnd - originStart;
      let dragging = false;

      const onMove = (moveEvent: MouseEvent) => {
        const deltaPx = moveEvent.clientX - originX;
        if (!dragging) {
          if (Math.abs(deltaPx) < 4) return;
          dragging = true;
          beginPointerTrimChange();
        }
        const deltaVal = (deltaPx / rect.width) * (viewEndVal - viewStartVal);
        let nextStart = originStart + deltaVal;
        nextStart = Math.max(0, Math.min(nextStart, SLIDER_MAX - span));
        const next = applyTrim(nextStart, nextStart + span, { record: false, anchor: "start" });
        schedulePreviewFocus(sliderValueToTime(next?.start ?? startValRef.current), true);
      };

      const onUp = () => {
        dragListenersCleanupRef.current?.();
        dragListenersCleanupRef.current = null;
        if (dragging) {
          suppressNextTimelineClickRef.current = true;
          commitPointerTrimChange();
        }
      };

      dragListenersCleanupRef.current?.();
      dragListenersCleanupRef.current = () => {
        window.removeEventListener("mousemove", onMove);
        window.removeEventListener("mouseup", onUp);
        window.removeEventListener("pointercancel", onUp);
        window.removeEventListener("blur", onUp);
      };
      window.addEventListener("mousemove", onMove);
      window.addEventListener("mouseup", onUp);
      window.addEventListener("pointercancel", onUp);
      window.addEventListener("blur", onUp);
    },
    [
      applyTrim,
      beginPointerTrimChange,
      commitPointerTrimChange,
      schedulePreviewFocus,
      sliderValueToTime,
      viewStartVal,
      viewEndVal,
    ]
  );

  const centerTimelineOnSelection = useCallback(() => {
    setTimelineCenterVal(getSelectionCenter(startValRef.current, endValRef.current, SLIDER_MAX));
  }, []);

  const handleTrimWheel = useCallback(
    (e: React.WheelEvent<HTMLDivElement>) => {
      e.preventDefault();
      if (e.ctrlKey || e.metaKey) {
        const zoomDelta = e.deltaY < 0 ? 1.15 : 1 / 1.15;
        centerTimelineOnSelection();
        setTimelineZoom((prev) => Math.max(1, Math.min(TIMELINE_ZOOM_MAX, prev * zoomDelta)));
        return;
      }

      const panStep = (viewEndVal - viewStartVal) * 0.08;
      setTimelineCenterVal((prev) => {
        const next = prev + (e.deltaY > 0 ? panStep : -panStep);
        return Math.max(0, Math.min(SLIDER_MAX, next));
      });
    },
    [centerTimelineOnSelection, viewStartVal, viewEndVal]
  );

  const seekToTimelinePosition = useCallback(
    (clientX: number, activePreview = false) => {
      const wrap = trimWrapRef.current;
      if (!wrap || !probeData || duration <= 0) return;
      const rect = wrap.getBoundingClientRect();
      if (rect.width <= 0) return;
      const fraction = Math.max(0, Math.min(1, (clientX - rect.left) / rect.width));
      const viewVal = viewStartVal + fraction * (viewEndVal - viewStartVal);
      const time = Math.max(0, Math.min((viewVal / SLIDER_MAX) * duration, duration));
      setPreviewFocusNow(time, activePreview);
    },
    [probeData, duration, setPreviewFocusNow, viewStartVal, viewEndVal]
  );

  const scheduleTimelineSeek = useCallback(
    (clientX: number) => {
      pendingPlayheadClientXRef.current = clientX;
      if (playheadSeekRafRef.current !== null) return;
      playheadSeekRafRef.current = window.requestAnimationFrame(() => {
        playheadSeekRafRef.current = null;
        const pending = pendingPlayheadClientXRef.current;
        pendingPlayheadClientXRef.current = null;
        if (pending !== null) {
          seekToTimelinePosition(pending, true);
        }
      });
    },
    [seekToTimelinePosition]
  );

  const flushPendingTimelineSeek = useCallback(() => {
    if (playheadSeekRafRef.current !== null) {
      window.cancelAnimationFrame(playheadSeekRafRef.current);
      playheadSeekRafRef.current = null;
    }
    const pending = pendingPlayheadClientXRef.current;
    pendingPlayheadClientXRef.current = null;
    if (pending === null) return false;
    seekToTimelinePosition(pending);
    return true;
  }, [seekToTimelinePosition]);

  const handleTimelineClick = useCallback(
    (e: React.MouseEvent<HTMLDivElement>) => {
      if (suppressNextTimelineClickRef.current) {
        suppressNextTimelineClickRef.current = false;
        return;
      }
      if ((e.target as HTMLElement).tagName === "INPUT") return;
      seekToTimelinePosition(e.clientX);
    },
    [seekToTimelinePosition]
  );

  const handlePlayheadDragStart = useCallback(
    (e: React.MouseEvent<HTMLDivElement>) => {
      e.preventDefault();
      e.stopPropagation();
      if (!probeData || duration <= 0) return;
      seekToTimelinePosition(e.clientX, true);
      const onMove = (mv: MouseEvent) => scheduleTimelineSeek(mv.clientX);
      const onUp = () => {
        dragListenersCleanupRef.current?.();
        dragListenersCleanupRef.current = null;
        if (!flushPendingTimelineSeek()) finishPreviewScrub(playheadTimeRef.current);
      };
      dragListenersCleanupRef.current?.();
      dragListenersCleanupRef.current = () => {
        window.removeEventListener("mousemove", onMove);
        window.removeEventListener("mouseup", onUp);
        window.removeEventListener("pointercancel", onUp);
        window.removeEventListener("blur", onUp);
      };
      window.addEventListener("mousemove", onMove);
      window.addEventListener("mouseup", onUp);
      window.addEventListener("pointercancel", onUp);
      window.addEventListener("blur", onUp);
    },
    [
      probeData,
      duration,
      finishPreviewScrub,
      flushPendingTimelineSeek,
      scheduleTimelineSeek,
      seekToTimelinePosition,
    ]
  );

  const setSnapModeFromTimeline = useCallback((mode: SnapMode) => {
    setSnapMode(mode);
  }, []);

  const zoomTimelineOut = useCallback(() => {
    centerTimelineOnSelection();
    setTimelineZoom((prev) => Math.max(1, prev / 1.25));
  }, [centerTimelineOnSelection]);

  const resetTimelineZoom = useCallback(() => {
    setTimelineZoom(1);
    centerTimelineOnSelection();
  }, [centerTimelineOnSelection]);

  const zoomTimelineIn = useCallback(() => {
    centerTimelineOnSelection();
    setTimelineZoom((prev) => Math.min(TIMELINE_ZOOM_MAX, prev * 1.25));
  }, [centerTimelineOnSelection]);

  const setLoopPlaybackFromTimeline = useCallback((enabled: boolean) => {
    setLoopPlayback(enabled);
  }, []);

  const handleStartHandlePointerDown = useCallback(() => {
    activeHandleRef.current = "start";
    beginPointerTrimChange();
  }, [beginPointerTrimChange]);

  const handleEndHandlePointerDown = useCallback(() => {
    activeHandleRef.current = "end";
    beginPointerTrimChange();
  }, [beginPointerTrimChange]);

  const handleStartHandleFocus = useCallback(() => {
    activeHandleRef.current = "start";
  }, []);

  const handleEndHandleFocus = useCallback(() => {
    activeHandleRef.current = "end";
  }, []);

  const handleStartChange = useCallback(
    (next: number) => {
      const pointerGestureActive = pointerHistoryStartRef.current !== null;
      const trim = applyTrim(next, endValRef.current, {
        record: !pointerGestureActive,
        anchor: "start",
      });
      const previewTime = sliderValueToTime(trim?.start ?? startValRef.current);
      if (pointerGestureActive) {
        schedulePreviewFocus(previewTime, true);
      } else {
        setPreviewFocusNow(previewTime, false);
      }
    },
    [applyTrim, schedulePreviewFocus, setPreviewFocusNow, sliderValueToTime]
  );

  const handleEndChange = useCallback(
    (next: number) => {
      const pointerGestureActive = pointerHistoryStartRef.current !== null;
      const trim = applyTrim(startValRef.current, next, {
        record: !pointerGestureActive,
        anchor: "end",
      });
      const previewTime = sliderValueToTime(trim?.end ?? endValRef.current);
      if (pointerGestureActive) {
        schedulePreviewFocus(previewTime, true);
      } else {
        setPreviewFocusNow(previewTime, false);
      }
    },
    [applyTrim, schedulePreviewFocus, setPreviewFocusNow, sliderValueToTime]
  );

  const handleStartTimeCommit = useCallback(
    (time: number) => {
      handleStartChange(timeToTimelineValue(time, duration, SLIDER_MAX));
    },
    [duration, handleStartChange]
  );

  const handleEndTimeCommit = useCallback(
    (time: number) => {
      handleEndChange(timeToTimelineValue(time, duration, SLIDER_MAX));
    },
    [duration, handleEndChange]
  );

  return (
    <div className="app" ref={appRef} data-workflow-mode={workflowMode}>
      {showUpdateModal && updateInfo && (
        <div
          className="update-modal-backdrop"
          onClick={(e) => {
            if (e.target === e.currentTarget) {
              dismissUpdate();
            }
          }}
        >
          <div
            ref={updateModalRef}
            className="update-modal"
            role="dialog"
            aria-modal="true"
            aria-labelledby="update-title"
            aria-describedby="update-description"
            tabIndex={-1}
          >
            <div className="update-modal-header">
              <div>
                <div className="update-modal-kicker">Update available</div>
                <h2 id="update-title">Version {updateInfo.version.replace(/^v/, "")}</h2>
              </div>
              <button
                className="update-close-btn"
                type="button"
                aria-label="Dismiss update"
                onClick={dismissUpdate}
                disabled={installingUpdate}
              >
                ✕
              </button>
            </div>

            <p id="update-description" className="update-modal-copy">
              A newer vidcord release is available. Install will download the matching
              {updateInfo.installerName ? ` ${updateInfo.installerName}` : " installer"} for this
              computer and {pathPlatform === "linux" ? "show it in your file manager." : "open it."}
            </p>

            <div className="update-modal-actions">
              <button
                ref={updatePrimaryActionRef}
                className="update-primary-btn"
                type="button"
                onClick={() => installUpdate(updateInfo.version)}
                disabled={installingUpdate || !updateInfo.installerAvailable}
              >
                {installingUpdate
                  ? pathPlatform === "linux"
                    ? "Downloading..."
                    : "Opening..."
                  : "Install"}
              </button>
              <button
                className="update-secondary-btn"
                type="button"
                onClick={() => void openExternalUrl(updateInfo.url).catch(() => {})}
              >
                Release Page
              </button>
              <button
                className="update-secondary-btn"
                type="button"
                onClick={dismissUpdate}
                disabled={installingUpdate}
              >
                Later
              </button>
            </div>
          </div>
        </div>
      )}

      <div ref={appContentRef} className="app-content" aria-hidden={modalOpen ? true : undefined}>
        <div className="scroll-area">
          <div className="workflow-card">
            <MemoizedSubtree
              dependencies={[
                filePath,
                batchPaths,
                fileName,
                probeData,
                importDetails,
                loadingVideo,
                browseFile,
                browseFolder,
                pasteFromClipboard,
                loadLatestRecording,
                loadSelection,
                isBatchMode,
                gifMode,
                gifOutputFormat,
                losslessTrim,
                workflowMode,
                selectWorkflowMode,
                gifQualityIdx,
                setGifQualityIdx,
                gifFps,
                setGifFps,
                advancedMode,
                qualityIdx,
                setQualityIdx,
                standardFpsValue,
                setFpsOption,
                standardFpsOptions,
                encoders,
                encoderIdx,
                setEncoderIdx,
                removeAudio,
                setRemoveAudio,
                handleRemoveAudioChange,
                audioNormalize,
                setAudioNormalize,
                handleAudioNormalizeChange,
                audioMergeTracks,
                pathPlatform,
                handleAudioMergeChange,
                audioTracks,
                audioTrackSelection,
                setAudioTrackSelection,
                fileLoadGeneration,
                cropAspectRatio,
                setCropAspectRatio,
                cropOptions,
                advSize,
                setAdvSize,
                advResolution,
                setAdvResolution,
                advFps,
                setAdvFps,
                advEncoder,
                setAdvEncoder,
                showPrediction,
                predictedEncoder,
                showEncoderOptions,
                activeEncoderOption,
                setActiveEncoderOption,
                setEncoderInputFocused,
                encoderInputBlurTimeoutRef,
                listedEncoderNames,
                loadListedEncoders,
                filteredEncoderOptions,
                acceptEncoderOption,
                showEncoders,
                saveSettings,
                clearLosslessOfferMode,
              ]}
              render={() => (
                <>
                  {/* File import */}
                  <div className="file-section">
                    {isBatchMode ? (
                      <button
                        type="button"
                        className="loaded-file-card batch-file-card"
                        onClick={browseFile}
                        onDragOver={(event) => event.preventDefault()}
                        onDrop={(event) => {
                          event.preventDefault();
                          const files = Array.from(event.dataTransfer.files);
                          void loadSelection(
                            files.map(
                              (file) => (file as File & { path?: string }).path ?? file.name
                            )
                          );
                        }}
                        aria-label={`Change selected videos, ${batchPaths.length} videos selected`}
                      >
                        <span className="loaded-file-icon">{VIDEO_FILE_ICON}</span>
                        <span className="loaded-file-copy">
                          <span className="loaded-file-name">
                            {batchPaths.length} videos selected
                          </span>
                          <span className="loaded-file-details">
                            Batch mode · trims and encodes each video independently
                          </span>
                        </span>
                        <span className="change-file-label" aria-hidden="true">
                          Change…
                        </span>
                      </button>
                    ) : filePath ? (
                      <button
                        type="button"
                        className="loaded-file-card"
                        onClick={browseFile}
                        onDragOver={(event) => event.preventDefault()}
                        onDrop={(event) => {
                          event.preventDefault();
                          const files = Array.from(event.dataTransfer.files);
                          void loadSelection(
                            files.map(
                              (file) => (file as File & { path?: string }).path ?? file.name
                            )
                          );
                        }}
                        aria-label={`Change selected video, ${fileName}`}
                      >
                        <span className="loaded-file-icon">{VIDEO_FILE_ICON}</span>
                        <span className="loaded-file-copy">
                          <span className="loaded-file-name" title={fileName}>
                            {fileName}
                          </span>
                          <span className="loaded-file-details" aria-label={importDetails?.label}>
                            {importDetails?.text ??
                              (loadingVideo ? "Reading video…" : "Video details unavailable")}
                          </span>
                        </span>
                        <span className="change-file-label" aria-hidden="true">
                          Change…
                        </span>
                      </button>
                    ) : (
                      <div
                        className="drop-zone"
                        onClick={browseFile}
                        onDragOver={(event) => event.preventDefault()}
                        onDrop={(event) => {
                          event.preventDefault();
                          const files = Array.from(event.dataTransfer.files);
                          void loadSelection(
                            files.map(
                              (file) => (file as File & { path?: string }).path ?? file.name
                            )
                          );
                        }}
                      >
                        <span className="drop-label">{fileName}</span>
                        <div className="drop-zone-actions">
                          <button
                            type="button"
                            className="drop-action-btn"
                            onClick={(event) => {
                              event.stopPropagation();
                              void pasteFromClipboard();
                            }}
                            aria-label="Paste a video from the clipboard"
                            title={`Paste a video from the clipboard (${pathPlatform === "macos" ? "Cmd" : "Ctrl"}+V)`}
                          >
                            Paste Video
                          </button>
                          <button type="button" className="browse-btn">
                            Browse File
                          </button>
                          <button
                            type="button"
                            className="drop-action-btn"
                            onClick={(event) => {
                              event.stopPropagation();
                              void loadLatestRecording();
                            }}
                            aria-label="Use the latest recording"
                            title="Load the latest recording"
                          >
                            Latest Recording
                          </button>
                        </div>
                      </div>
                    )}
                    <button
                      type="button"
                      className="folder-import-button"
                      onClick={browseFolder}
                      aria-label="Import videos from a folder"
                      title="Import videos from a folder"
                    >
                      {FOLDER_ICON}
                      <span>Add Folder</span>
                    </button>
                  </div>

                  <WorkflowModeSelector
                    mode={workflowMode}
                    batchMode={isBatchMode}
                    onModeChange={selectWorkflowMode}
                  />

                  {/* GIF settings */}
                  {gifMode && (
                    <div className="row settings-row gif-settings-row">
                      <label className="gif-format-label">
                        Output format
                        <span className="sized-select">
                          <select
                            value={gifOutputFormat}
                            onChange={(event) => {
                              const next = event.target.value === "webp" ? "webp" : "gif";
                              setGifOutputFormat(next);
                              saveSettings({ gif_output_format: next });
                            }}
                          >
                            {GIF_OUTPUT_FORMATS.map((format) => (
                              <option key={format.value} value={format.value}>
                                {format.label} (.{format.extension})
                              </option>
                            ))}
                          </select>
                          <span aria-hidden="true">
                            {gifOutputFormatLabel(gifOutputFormat)} (.{gifOutputFormat})
                          </span>
                        </span>
                      </label>
                      <label className="target-label">
                        Target size
                        <select
                          value={gifQualityIdx}
                          onChange={(event) => {
                            const next = Number(event.target.value);
                            setGifQualityIdx(next);
                            saveSettings({
                              gif_target_mb: GIF_PRESETS[next]?.sizeMb ?? GIF_PRESETS[0].sizeMb,
                              gif_quality_index: undefined,
                            });
                          }}
                        >
                          {GIF_PRESETS.map((preset, index) => (
                            <option key={preset.sizeMb} value={index}>
                              {preset.label}
                            </option>
                          ))}
                        </select>
                      </label>
                      <label className="gif-fps-label">
                        FPS
                        <select
                          value={gifFps}
                          onChange={(event) => {
                            const next = Number(event.target.value);
                            if (next !== 15 && next !== 30 && next !== 50) return;
                            setGifFps(next);
                            saveSettings({ gif_fps: next });
                          }}
                        >
                          {GIF_FPS_OPTIONS.map((fps) => (
                            <option key={fps} value={fps}>
                              {fps}
                            </option>
                          ))}
                        </select>
                      </label>
                      <label className="gif-crop-label">
                        Crop
                        <select
                          value={cropAspectRatio}
                          onChange={(event) => {
                            setCropAspectRatio(event.target.value);
                            saveSettings({ crop_aspect_ratio: event.target.value });
                          }}
                        >
                          {cropOptions.map((option) => (
                            <option key={option.value} value={option.value}>
                              {option.label}
                            </option>
                          ))}
                        </select>
                      </label>
                    </div>
                  )}

                  {/* Basic settings */}
                  {!gifMode && !advancedMode && !losslessTrim && (
                    <div className="row settings-row compress-settings-row">
                      <label className="target-label">
                        Discord target
                        <span className="sized-select">
                          <select
                            value={qualityIdx === 1 ? 0 : qualityIdx}
                            onChange={(e) => {
                              clearLosslessOfferMode();
                              setQualityIdx(+e.target.value);
                              saveSettings({ quality_index: +e.target.value });
                            }}
                          >
                            {QUALITY_PRESETS.map((p) => (
                              <option key={p.label} value={p.index}>
                                {p.label.replace(",", " ·")}
                              </option>
                            ))}
                          </select>
                          <span aria-hidden="true">
                            {selectedQualityPreset.label.replace(",", " ·")}
                          </span>
                        </span>
                      </label>
                      <label className="crop-label">
                        Crop
                        <select
                          value={cropAspectRatio}
                          onChange={(event) => {
                            setCropAspectRatio(event.target.value);
                            saveSettings({ crop_aspect_ratio: event.target.value });
                          }}
                        >
                          {cropOptions.map((option) => (
                            <option key={option.value} value={option.value}>
                              {option.label}
                            </option>
                          ))}
                        </select>
                      </label>
                      <label className="fps-label">
                        FPS
                        <select
                          value={standardFpsValue}
                          onChange={(e) => {
                            setFpsOption(e.target.value);
                            saveSettings({ fps_option: e.target.value });
                          }}
                        >
                          {standardFpsOptions.map((option) => (
                            <option key={option.value} value={option.value}>
                              {option.label}
                            </option>
                          ))}
                        </select>
                      </label>
                      <div className="settings-field encoder-field">
                        <div className="encoder-heading">
                          <label htmlFor="encoder-select">Encoder</label>
                          {isH265Encoder(encoders[encoderIdx]?.name ?? "") && (
                            <span
                              className="encoder-warning"
                              tabIndex={0}
                              aria-label={H265_WARNING_MESSAGE}
                              aria-describedby="h265-warning-tooltip"
                            >
                              <span aria-hidden="true">!</span>
                              <span
                                id="h265-warning-tooltip"
                                className="encoder-warning-tooltip"
                                role="tooltip"
                              >
                                {H265_WARNING_MESSAGE}
                              </span>
                            </span>
                          )}
                        </div>
                        <div className="encoder-row">
                          <div className="sized-select">
                            <select
                              id="encoder-select"
                              value={encoderIdx}
                              onChange={(e) => {
                                setEncoderIdx(+e.target.value);
                                saveSettings({
                                  encoder_index: +e.target.value,
                                  encoder_label: encoders[+e.target.value]?.label,
                                });
                              }}
                            >
                              <optgroup label="H.264 — universally compatible">
                                {encoders.map(
                                  (e, i) =>
                                    !isH265Encoder(e.name) && (
                                      <option key={e.name} value={i}>
                                        {e.label}
                                      </option>
                                    )
                                )}
                              </optgroup>
                              <optgroup label="H.265 — more efficient, may not play for all recipients">
                                {encoders.map(
                                  (e, i) =>
                                    isH265Encoder(e.name) && (
                                      <option key={e.name} value={i}>
                                        {e.label}
                                      </option>
                                    )
                                )}
                              </optgroup>
                            </select>
                            <span aria-hidden="true">{encoders[encoderIdx]?.label}</span>
                          </div>
                          <button
                            type="button"
                            className={`mute-btn${removeAudio ? " active" : ""}`}
                            title={removeAudio ? "Unmute audio" : "Mute audio"}
                            aria-label={removeAudio ? "Unmute audio" : "Mute audio"}
                            onClick={() => {
                              const next = !removeAudio;
                              setRemoveAudio(next);
                              saveSettings({ remove_audio: next });
                            }}
                          >
                            {removeAudio ? (
                              <svg
                                width="13"
                                height="13"
                                viewBox="0 0 24 24"
                                fill="none"
                                stroke="currentColor"
                                strokeWidth="2.2"
                                strokeLinecap="round"
                                strokeLinejoin="round"
                              >
                                <line x1="1" y1="1" x2="23" y2="23" />
                                <path d="M9 9L6 12H2v4h4l5 4v-5.58" />
                              </svg>
                            ) : (
                              <svg
                                width="13"
                                height="13"
                                viewBox="0 0 24 24"
                                fill="none"
                                stroke="currentColor"
                                strokeWidth="2.2"
                                strokeLinecap="round"
                                strokeLinejoin="round"
                              >
                                <polygon points="11 5 6 9 2 9 2 15 6 15 11 19 11 5" />
                                <path d="M15.54 8.46a5 5 0 0 1 0 7.07" />
                              </svg>
                            )}
                          </button>
                          <button
                            type="button"
                            className={`norm-btn${audioNormalize && !removeAudio ? " active" : ""}`}
                            disabled={removeAudio}
                            title={
                              removeAudio
                                ? "Audio is muted"
                                : "Peak-normalize audio so its highest sample peak reaches 0 dB"
                            }
                            aria-label="Peak-normalize audio to 0 dB"
                            onClick={() => {
                              const next = !audioNormalize;
                              setAudioNormalize(next);
                              saveSettings({ audio_normalize: next });
                            }}
                          >
                            {audioNormalize && !removeAudio ? (
                              <svg
                                width="13"
                                height="13"
                                viewBox="0 0 24 24"
                                fill="none"
                                stroke="currentColor"
                                strokeWidth="2.5"
                                strokeLinecap="round"
                                strokeLinejoin="round"
                              >
                                <line x1="3" y1="6" x2="3" y2="18" />
                                <line x1="7.5" y1="3" x2="7.5" y2="21" />
                                <line x1="12" y1="2" x2="12" y2="22" />
                                <line x1="16.5" y1="3" x2="16.5" y2="21" />
                                <line x1="21" y1="6" x2="21" y2="18" />
                              </svg>
                            ) : (
                              <svg
                                width="13"
                                height="13"
                                viewBox="0 0 24 24"
                                fill="none"
                                stroke="currentColor"
                                strokeWidth="2"
                                strokeLinecap="round"
                                strokeLinejoin="round"
                              >
                                <line x1="4" y1="10" x2="4" y2="14" />
                                <line x1="9" y1="7" x2="9" y2="17" />
                                <line x1="14" y1="5" x2="14" y2="19" />
                                <line x1="19" y1="9" x2="19" y2="15" />
                              </svg>
                            )}
                          </button>
                        </div>
                      </div>
                    </div>
                  )}

                  {/* Lossless settings */}
                  {losslessTrim && (
                    <div className="row settings-row lossless-settings-row">
                      <span className="lossless-settings-hint">
                        Copies the original video at keyframes; no re-encoding.
                      </span>
                      <button
                        type="button"
                        className={`mute-btn lossless-audio-toggle${removeAudio ? " active" : ""}`}
                        title={removeAudio ? "Keep audio tracks" : "Remove all audio tracks"}
                        aria-label={removeAudio ? "Keep audio tracks" : "Remove all audio tracks"}
                        aria-pressed={removeAudio}
                        onClick={() => {
                          const next = !removeAudio;
                          setRemoveAudio(next);
                          saveSettings({ remove_audio: next });
                        }}
                      >
                        {removeAudio ? (
                          <svg
                            width="13"
                            height="13"
                            viewBox="0 0 24 24"
                            fill="none"
                            stroke="currentColor"
                            strokeWidth="2.2"
                            strokeLinecap="round"
                            strokeLinejoin="round"
                          >
                            <line x1="1" y1="1" x2="23" y2="23" />
                            <path d="M9 9L6 12H2v4h4l5 4v-5.58" />
                          </svg>
                        ) : (
                          <svg
                            width="13"
                            height="13"
                            viewBox="0 0 24 24"
                            fill="none"
                            stroke="currentColor"
                            strokeWidth="2.2"
                            strokeLinecap="round"
                            strokeLinejoin="round"
                          >
                            <polygon points="11 5 6 9 2 9 2 15 6 15 11 19 11 5" />
                            <path d="M15.54 8.46a5 5 0 0 1 0 7.07" />
                          </svg>
                        )}
                        <span>{removeAudio ? "Audio removed" : "Keep audio"}</span>
                      </button>
                    </div>
                  )}

                  {/* Advanced settings */}
                  {!gifMode && advancedMode && !losslessTrim && (
                    <div className="row settings-row advanced">
                      <label>
                        Size (MB)
                        <input
                          type="number"
                          min="0.1"
                          step="0.1"
                          placeholder="Source"
                          title="Leave blank to use the source bitrate"
                          value={advSize}
                          onChange={(e) => {
                            clearLosslessOfferMode();
                            setAdvSize(e.target.value);
                            saveSettings({ advanced_target_size: e.target.value });
                          }}
                        />
                      </label>
                      <label>
                        Resolution
                        <select
                          value={advResolution}
                          onChange={(e) => {
                            setAdvResolution(e.target.value);
                            saveSettings({ advanced_resolution: e.target.value });
                          }}
                        >
                          {RESOLUTION_OPTIONS.map((r) => (
                            <option key={r}>{r}</option>
                          ))}
                        </select>
                      </label>
                      <label>
                        Crop
                        <select
                          value={cropAspectRatio}
                          onChange={(e) => {
                            setCropAspectRatio(e.target.value);
                            saveSettings({ crop_aspect_ratio: e.target.value });
                          }}
                        >
                          {cropOptions.map((opt) => (
                            <option key={opt.value} value={opt.value}>
                              {opt.label}
                            </option>
                          ))}
                        </select>
                      </label>
                      <label className="fps-label">
                        FPS
                        <input
                          type="number"
                          min="0.1"
                          step="1"
                          placeholder="Off"
                          value={advFps}
                          onChange={(e) => {
                            setAdvFps(e.target.value);
                            saveSettings({ advanced_fps: e.target.value });
                          }}
                        />
                      </label>
                      <div className="settings-field encoder-label">
                        <span id="advanced-encoder-label">Encoder</span>
                        <div className="encoder-row">
                          <div className="encoder-autocomplete">
                            {showPrediction && (
                              <div className="encoder-ghost" aria-hidden="true">
                                {predictedEncoder}
                              </div>
                            )}
                            <input
                              id="advanced-encoder-input"
                              type="text"
                              role="combobox"
                              autoComplete="off"
                              placeholder="libx264"
                              value={advEncoder}
                              aria-labelledby="advanced-encoder-label"
                              aria-autocomplete="list"
                              aria-expanded={showEncoderOptions}
                              aria-controls={
                                showEncoderOptions ? "advanced-encoder-options" : undefined
                              }
                              aria-activedescendant={
                                showEncoderOptions
                                  ? `advanced-encoder-option-${activeEncoderOption}`
                                  : undefined
                              }
                              onFocus={() => {
                                if (encoderInputBlurTimeoutRef.current !== null) {
                                  clearTimeout(encoderInputBlurTimeoutRef.current);
                                  encoderInputBlurTimeoutRef.current = null;
                                }
                                setEncoderInputFocused(true);
                                if (listedEncoderNames.length === 0)
                                  loadListedEncoders().catch(() => {});
                              }}
                              onBlur={() => {
                                if (encoderInputBlurTimeoutRef.current !== null) {
                                  clearTimeout(encoderInputBlurTimeoutRef.current);
                                }
                                encoderInputBlurTimeoutRef.current = setTimeout(() => {
                                  encoderInputBlurTimeoutRef.current = null;
                                  setEncoderInputFocused(false);
                                }, 80);
                              }}
                              onChange={(e) => {
                                setAdvEncoder(e.target.value);
                                saveSettings({ advanced_encoder: e.target.value });
                                setEncoderInputFocused(true);
                              }}
                              onKeyDown={(e) => {
                                if (e.key === "Tab" && showPrediction) {
                                  acceptEncoderOption(predictedEncoder!);
                                  return;
                                }
                                if (
                                  e.key === "ArrowRight" &&
                                  showPrediction &&
                                  e.currentTarget.selectionStart === advEncoder.length &&
                                  e.currentTarget.selectionEnd === advEncoder.length
                                ) {
                                  e.preventDefault();
                                  acceptEncoderOption(predictedEncoder!);
                                  return;
                                }
                                if (e.key === "ArrowDown" && showEncoderOptions) {
                                  e.preventDefault();
                                  setActiveEncoderOption((idx) =>
                                    Math.min(idx + 1, filteredEncoderOptions.length - 1)
                                  );
                                  return;
                                }
                                if (e.key === "ArrowUp" && showEncoderOptions) {
                                  e.preventDefault();
                                  setActiveEncoderOption((idx) => Math.max(idx - 1, 0));
                                  return;
                                }
                                if (e.key === "Enter" && showEncoderOptions) {
                                  e.preventDefault();
                                  acceptEncoderOption(filteredEncoderOptions[activeEncoderOption]);
                                  return;
                                }
                                if (e.key === "Escape") {
                                  setEncoderInputFocused(false);
                                }
                              }}
                            />
                            {showEncoderOptions && (
                              <div className="encoder-options">
                                <div
                                  id="advanced-encoder-options"
                                  role="listbox"
                                  aria-label="Encoder suggestions"
                                >
                                  {filteredEncoderOptions
                                    .slice(
                                      Math.floor(activeEncoderOption / ENCODER_OPTIONS_PER_PAGE) *
                                        ENCODER_OPTIONS_PER_PAGE,
                                      (Math.floor(activeEncoderOption / ENCODER_OPTIONS_PER_PAGE) +
                                        1) *
                                        ENCODER_OPTIONS_PER_PAGE
                                    )
                                    .map((option, pageIndex) => {
                                      const index =
                                        Math.floor(activeEncoderOption / ENCODER_OPTIONS_PER_PAGE) *
                                          ENCODER_OPTIONS_PER_PAGE +
                                        pageIndex;
                                      return (
                                        <div
                                          id={`advanced-encoder-option-${index}`}
                                          role="option"
                                          aria-selected={index === activeEncoderOption}
                                          className={`encoder-option${
                                            index === activeEncoderOption ? " active" : ""
                                          }`}
                                          key={option}
                                          onMouseEnter={() => setActiveEncoderOption(index)}
                                          onMouseDown={(e) => {
                                            e.preventDefault();
                                            acceptEncoderOption(option);
                                          }}
                                        >
                                          {option}
                                        </div>
                                      );
                                    })}
                                </div>
                                {filteredEncoderOptions.length > ENCODER_OPTIONS_PER_PAGE && (
                                  <div
                                    className="pagination"
                                    aria-label="Encoder suggestion pages"
                                    onMouseDown={(event) => event.preventDefault()}
                                  >
                                    <button
                                      type="button"
                                      disabled={activeEncoderOption < ENCODER_OPTIONS_PER_PAGE}
                                      onClick={() => setActiveEncoderOption(0)}
                                    >
                                      Previous
                                    </button>
                                    <span>
                                      {Math.floor(activeEncoderOption / ENCODER_OPTIONS_PER_PAGE) +
                                        1}{" "}
                                      of{" "}
                                      {Math.ceil(
                                        filteredEncoderOptions.length / ENCODER_OPTIONS_PER_PAGE
                                      )}
                                    </span>
                                    <button
                                      type="button"
                                      disabled={activeEncoderOption >= ENCODER_OPTIONS_PER_PAGE}
                                      onClick={() =>
                                        setActiveEncoderOption(ENCODER_OPTIONS_PER_PAGE)
                                      }
                                    >
                                      Next
                                    </button>
                                  </div>
                                )}
                              </div>
                            )}
                          </div>
                          <AudioTrackPicker
                            key={fileLoadGeneration}
                            tracks={audioTracks}
                            selection={audioTrackSelection}
                            removeAudio={removeAudio}
                            audioNormalize={audioNormalize}
                            audioMergeTracks={audioMergeTracks}
                            disabled={!probeData}
                            onChange={setAudioTrackSelection}
                            onRemoveAudioChange={handleRemoveAudioChange}
                            onAudioNormalizeChange={handleAudioNormalizeChange}
                            onAudioMergeChange={handleAudioMergeChange}
                          />
                          <button
                            type="button"
                            className="icon-btn"
                            title="Show FFmpeg encoders"
                            aria-label="Show FFmpeg encoders"
                            onClick={showEncoders}
                          >
                            ℹ
                          </button>
                        </div>
                      </div>
                    </div>
                  )}
                </>
              )}
            />
          </div>

          <div className="editor-group">
            {ffmpegMissing && (
              <div className="ffmpeg-banner">
                <span className="ffmpeg-banner-copy" role="status">
                  FFmpeg required for compression.
                </span>
                <button
                  className="ffmpeg-install-btn"
                  type="button"
                  onClick={installFfmpeg}
                  disabled={installingFfmpeg}
                >
                  {installingFfmpeg ? "Installing…" : "Install"}
                </button>
                <button className="ffmpeg-link-btn" type="button" onClick={retryFfmpegDetection}>
                  Retry
                </button>
                {pathPlatform === "windows" && (
                  <button className="ffmpeg-link-btn" type="button" onClick={chooseFfmpegDirectory}>
                    Choose folder…
                  </button>
                )}
                <button
                  className="ffmpeg-link-btn"
                  type="button"
                  onClick={() =>
                    void openExternalUrl(
                      "https://github.com/cyroz1/vidcord/blob/main/docs/FFMPEG_SETUP.md"
                    ).catch(() => {})
                  }
                >
                  Guide
                </button>
              </div>
            )}
            {isBatchMode ? (
              <BatchQueue
                items={batchQueue}
                selectionKey={batchSelectionKey}
                progressById={batchProgressByIdRef.current}
                liveSummary={batchLiveSummary}
                onClearQueue={clearBatchQueue}
                onRemoveItem={removeBatchItem}
                onMoveItem={moveBatchItem}
                onReorderItem={reorderBatchItem}
                onRetryItem={retryBatchItem}
                onRetryFailed={retryFailedBatchItems}
                activeProgress={activeBatchProgress}
                actionsDisabled={
                  loadingVideo || selectionScanning || compressing || cancelling || finalizingOutput
                }
              />
            ) : (
              <>
                {/* Preview and trim editor */}
                <PreviewPane
                  cropAspectRatio={losslessTrim ? "off" : cropAspectRatio}
                  ref={previewRef}
                  filePath={filePath}
                  loadingVideo={loadingVideo}
                  startTime={startTime}
                  endTime={endTime}
                  loopPlayback={loopPlayback}
                  probeData={probeData}
                  removeAudio={gifMode || removeAudio || previewAudioTrackIndices.length === 0}
                  previewAudioTrackIndices={previewAudioTrackIndices}
                  onTimeUpdate={handlePreviewTimeUpdate}
                  onSnapshot={handleSnapshot}
                  onSnapshotError={handleSnapshotError}
                  onPlaybackError={handlePreviewPlaybackError}
                />

                <TrimTimeline
                  selectedDuration={selectedDuration}
                  selectedDurationPct={selectedDurationPct}
                  editableTimes={!gifMode && (advancedMode || losslessTrim)}
                  losslessTrim={losslessTrim}
                  losslessInfoLoading={losslessInfoLoading}
                  losslessInfoError={losslessInfoError}
                  trimReady={trimReady}
                  canSetInPoint={canSetInPoint}
                  canSetOutPoint={canSetOutPoint}
                  canUndoTrim={trimHistorySize.undo > 0}
                  canRedoTrim={trimHistorySize.redo > 0}
                  snapMode={snapMode}
                  timelineZoom={timelineZoom}
                  trimWrapRef={trimWrapRef}
                  startTime={startTime}
                  endTime={endTime}
                  viewStartVal={viewStartVal}
                  viewEndVal={viewEndVal}
                  startVal={startVal}
                  endVal={endVal}
                  startPct={startPct}
                  endPct={endPct}
                  trimPlayheadRef={trimPlayheadElementRef}
                  onSetInPoint={setInPoint}
                  onSetOutPoint={setOutPoint}
                  onSnapModeChange={setSnapModeFromTimeline}
                  onZoomOut={zoomTimelineOut}
                  onZoomReset={resetTimelineZoom}
                  onZoomIn={zoomTimelineIn}
                  onUndoTrim={undoTrim}
                  onRedoTrim={redoTrim}
                  loopPlayback={loopPlayback}
                  onLoopPlaybackChange={setLoopPlaybackFromTimeline}
                  onTrimWheel={handleTrimWheel}
                  onTimelineClick={handleTimelineClick}
                  onRangeDragStart={handleRangeDragStart}
                  onPlayheadDragStart={handlePlayheadDragStart}
                  onStartHandlePointerDown={handleStartHandlePointerDown}
                  onEndHandlePointerDown={handleEndHandlePointerDown}
                  onStartHandleFocus={handleStartHandleFocus}
                  onEndHandleFocus={handleEndHandleFocus}
                  onPointerUp={commitPointerTrimChange}
                  onStartChange={handleStartChange}
                  onEndChange={handleEndChange}
                  onStartTimeCommit={handleStartTimeCommit}
                  onEndTimeCommit={handleEndTimeCommit}
                />
              </>
            )}

            {isBatchMode && (
              <div className="batch-trim-settings">
                <label>
                  Trim from start (s)
                  <input
                    type="number"
                    min="0"
                    step="0.1"
                    value={batchTrimStartSeconds}
                    onChange={(event) => {
                      const value = Number(event.target.value);
                      const next = Number.isFinite(value) ? Math.max(0, value) : 0;
                      setBatchTrimStartSeconds(next);
                      saveSettings({ batch_trim_start_seconds: next });
                    }}
                  />
                </label>
                <label>
                  Trim from end (s)
                  <input
                    type="number"
                    min="0"
                    step="0.1"
                    value={batchTrimEndSeconds}
                    onChange={(event) => {
                      const value = Number(event.target.value);
                      const next = Number.isFinite(value) ? Math.max(0, value) : 0;
                      setBatchTrimEndSeconds(next);
                      saveSettings({ batch_trim_end_seconds: next });
                    }}
                  />
                </label>
              </div>
            )}
          </div>

          <div className="export-group">
            <ExportSection
              outputDestination={outputDestination}
              customOutputDirectory={customOutputDirectory}
              completionAction={completionAction}
              closeAppAfterExport={closeAppAfterExport}
              exportSummary={exportSummary}
              readyActionLabel={readyActionLabel}
              showProgress={showProgress}
              compressing={compressing}
              cancelling={cancelling}
              finalizingOutput={finalizingOutput}
              selectionScanning={selectionScanning}
              selectionScanProgress={selectionScanProgress}
              ffmpegMissing={ffmpegMissing}
              batchMode={isBatchMode}
              batchReady={
                isBatchMode &&
                !loadingVideo &&
                batchPaths.length > 1 &&
                batchQueue.length === batchPaths.length
              }
              losslessTrim={losslessTrim}
              losslessInfoLoading={losslessInfoLoading}
              filePath={isBatchMode ? null : filePath}
              probeReady={isBatchMode ? false : probeData !== null}
              progress={progress}
              eta={eta}
              onOutputDestinationChange={changeOutputDestination}
              onChooseCustomOutputDirectory={chooseCustomOutputDirectory}
              onCompletionActionChange={changeCompletionAction}
              onCloseAppAfterExportChange={changeCloseAppAfterExport}
              onStartCompression={startCompress}
              onCancelCompression={handleCancelCompression}
            />
          </div>
        </div>

        {/* Footer follows the main content in the fitted window. */}
        <div className="footer">
          <FooterMeta onFeedbackClick={handleFeedbackOpen} updateChannel={updateChannel} />
          <Suspense
            fallback={
              <span className="settings-presets" aria-hidden="true">
                <span className="preset-select">Autosave</span>
              </span>
            }
          >
            <SettingsPresets
              currentSettings={currentPresetSettings}
              batchMode={isBatchMode}
              presets={presets}
              onRestore={restoreSettingsPreset}
              onSave={saveSettingsPreset}
              onDelete={deleteSettingsPreset}
            />
          </Suspense>
        </div>

        {/* Toasts */}
        <div className="toast-container">
          {toasts.map((t) => (
            <Toast key={t.id} {...t} onClose={removeToast} />
          ))}
        </div>
      </div>

      {/* Encoders dialog — lazy-loaded, only rendered after user opens it */}
      {encodersDialogText !== null && (
        <Suspense
          fallback={
            <div className="encoders-dialog" role="status">
              Loading encoders…
            </div>
          }
        >
          <EncodersDialog text={encodersDialogText} onClose={closeEncodersDialog} />
        </Suspense>
      )}

      {/* Bug report dialog — lazy-loaded, only rendered after user opens it */}
      {feedbackOpen && (
        <Suspense
          fallback={
            <div className="encoders-dialog" role="status">
              Loading…
            </div>
          }
        >
          <FeedbackDialog onClose={handleFeedbackClose} />
        </Suspense>
      )}
    </div>
  );
}
