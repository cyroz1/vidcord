import type { WindowMonitorArea } from "./windowSizing";
import { invoke } from "@tauri-apps/api/core";
import { createImportScanId } from "./importScanId";
import type { LosslessTrimInfo, LosslessVideoExtension } from "./losslessTrim";

export type Settings = Record<string, unknown>;

export type ExpandedImportPaths = {
  videoPaths: string[];
  skippedNonVideoFiles: number;
  skippedFolderLinks: number;
  unreadableItems: number;
  foldersScanned: number;
  /** True when the scan stopped at the backend entry cap, so results are incomplete. */
  truncated: boolean;
  /** True when a newer selection superseded this scan, so results are incomplete. */
  superseded: boolean;
};

export type ImportScanProgress = {
  scanId: string;
  itemsDiscovered: number;
  videosFound: number;
  foldersScanned: number;
};

export function isTauriRuntime(): boolean {
  return typeof window !== "undefined" && "__TAURI_INTERNALS__" in window;
}

export function windowGeometry() {
  return invoke<{
    outer: { width: number; height: number } | null;
    position: { x: number; y: number } | null;
    monitor: Required<WindowMonitorArea> | null;
  }>("window_geometry");
}

export function exitApp(): Promise<void> {
  return invoke<void>("exit_app");
}

export function preparePreviewSource(path: string, codec: string): Promise<string | null> {
  return invoke("prepare_preview_source", { path, codec });
}

export function releasePreviewSource(url: string): Promise<void> {
  return invoke("release_preview_source", { url });
}

export type OutputExtension = LosslessVideoExtension | "gif" | "webp" | "png";

export type ProbeData = {
  duration: number;
  width: number;
  height: number;
  display_width?: number;
  display_height?: number;
  frame_rate?: number;
  bitrate: number;
  codec: string;
  pix_fmt?: string | null;
  color_transfer?: string | null;
  audio_tracks: AudioTrack[];
};

export type BatchProbeResult = {
  data: ProbeData | null;
  error: string | null;
};

export type AudioTrack = {
  index: number;
  name: string;
  codec: string;
  bitrate_kbps: number;
  duration: number;
  size_bytes: number;
  channels: number;
};

export type Encoder = {
  name: string;
  label: string;
  auto_selectable?: boolean;
  ffmpeg_missing?: boolean;
};

export type FfmpegInstallResult = {
  status:
    | "installed"
    | "already_available"
    | "failed"
    | "unsupported"
    | "requires_privileged"
    | "needs_manual_download";
  message: string;
  hint_command?: string | null;
  guide_url?: string | null;
};

export type CompressOptions = {
  input_path: string;
  output_path: string;
  encoder: string;
  video_bitrate_k: number;
  source_video_bitrate_k?: number | null;
  target_size_mb: number | null;
  start_time: number;
  end_time: number;
  remove_audio: boolean;
  audio_track_indices?: number[] | null;
  audio_normalize?: boolean;
  audio_merge_tracks?: boolean;
  crop_aspect_ratio?: string;
  output_fps: number | null;
  source_fps?: number;
  scale_filter: string | null;
  source_width?: number | null;
  source_height?: number | null;
  source_pix_fmt?: string | null;
  source_color_transfer?: string | null;
  vaapi_device: string | null;
  gif_mode: boolean;
  gif_output_format?: "gif" | "webp" | null;
  lossless_trim: boolean;
  fallback_output_path?: string | null;
  fallback_target_size_mb?: number | null;
};

export type BatchCompressOptions = CompressOptions;

export type BatchCompressItem = {
  id: number;
  opts: BatchCompressOptions;
};

export type BatchProgressPayload = {
  item_id: number;
  item_percent: number;
  percent: number;
  eta: string;
  status: string;
  phase: "encoding" | "completed" | "failed" | "cancelled";
  active_count: number;
  completed_count: number;
  total_count: number;
  attempt?: number;
  attempt_total?: number;
  encoder?: string;
  video_bitrate_k?: number;
};

export type BatchItemResult = {
  id: number;
  input_path: string;
  success: boolean;
  cancelled?: boolean;
  message: string;
  output_path?: string | null;
  input_size_bytes?: number | null;
  output_size_bytes?: number | null;
};

export type BatchDonePayload = {
  success: boolean;
  cancelled: boolean;
  message: string;
  results: BatchItemResult[];
};

export type BatchPublicationPayload = {
  published_paths: string[];
  error?: string | null;
};

/// The channel that delivers updates for a package-manager or platform
/// managed install, as reported by the Rust updater (`package_manager` in
/// the check payload). Managed installs never enter the GitHub flow.
export type UpdatePackageManager = "apt" | "dnf" | "pacman" | "flatpak";

export type UpdateCheckResult = {
  update_available: boolean;
  latest_version?: string;
  release_url?: string;
  installer_available?: boolean;
  installer_name?: string;
  updates_managed_by_package_manager?: boolean;
  package_manager?: UpdatePackageManager;
};

export type UpdateInstallResult = {
  path: string;
  installer_name: string;
};

export function loadSettings(): Promise<Settings> {
  return invoke<Settings>("load_settings");
}

export function saveSettings(settings: Settings): Promise<void> {
  return invoke("save_settings", { settings });
}

export function frontendReady(): Promise<void> {
  return invoke("frontend_ready");
}

export function expandImportPaths(paths: string[], scanId: string): Promise<ExpandedImportPaths> {
  return invoke<ExpandedImportPaths>("expand_import_paths", { paths, scanId });
}

export function syncNativeWindowTheme(dark: boolean): Promise<void> {
  return invoke("sync_native_window_theme", { dark });
}

export function probe(path: string): Promise<ProbeData> {
  return invoke<ProbeData>("probe", { path });
}

export function probeBatch(paths: string[]): Promise<BatchProbeResult[]> {
  return invoke<BatchProbeResult[]>("probe_batch", { paths });
}

export function getLosslessTrimInfo(path: string, requestId?: number): Promise<LosslessTrimInfo> {
  return invoke<LosslessTrimInfo>("get_lossless_trim_info", { path, requestId });
}

export function cancelLosslessTrimProbe(requestId: number): Promise<void> {
  return invoke("cancel_lossless_trim_probe", { requestId });
}

export function detectEncoders(): Promise<Encoder[]> {
  return invoke<Encoder[]>("detect_encoders");
}

export function installFfmpegDependency(allowPrivileged: boolean): Promise<FfmpegInstallResult> {
  return invoke<FfmpegInstallResult>("install_ffmpeg_dependency", {
    opts: { allow_privileged: allowPrivileged },
  });
}

export function listFfmpegVideoEncoders(): Promise<string> {
  return invoke<string>("list_ffmpeg_video_encoders");
}

export function compressVideo(opts: CompressOptions): Promise<string> {
  return invoke<string>("compress_video", { opts });
}

export function compressBatch(items: BatchCompressItem[]): Promise<BatchDonePayload> {
  return invoke<BatchDonePayload>("compress_batch", { items });
}

export function cancelCompression(): Promise<boolean> {
  return invoke<boolean>("cancel_compression");
}

export function checkForUpdates(currentVersion: string): Promise<UpdateCheckResult> {
  return invoke<UpdateCheckResult>("check_for_updates", { currentVersion });
}

export function downloadAndOpenUpdateInstaller(releaseTag: string): Promise<UpdateInstallResult> {
  return invoke<UpdateInstallResult>("download_and_open_update_installer", {
    approvedReleaseTag: releaseTag,
  });
}

export function showInFileExplorer(path: string): Promise<void> {
  return invoke("show_in_file_explorer", { path });
}

export function showFilesInFileExplorer(paths: string[]): Promise<void> {
  return invoke("show_files_in_file_explorer", { paths });
}

export function copyFileToClipboard(path: string): Promise<void> {
  return invoke("copy_file_to_clipboard", { path });
}

export function copyFilesToClipboard(paths: string[]): Promise<void> {
  return invoke("copy_files_to_clipboard", { paths });
}

export function readClipboardFilePaths(): Promise<string[]> {
  return invoke<string[]>("read_clipboard_file_paths");
}

export function findLatestRecording(): Promise<string | null> {
  return invoke<string | null>("find_latest_recording");
}

// Await each write before reading the next slice, bounding both the WebView
// allocation and Tauri's copies of the raw request body.
export async function stageClipboardVideo(
  file: Blob,
  extension: string,
  isCurrent: () => boolean
): Promise<string | null> {
  const chunkSize = 4 * 1024 * 1024;
  const id = createImportScanId();
  let path: string | null = null;
  try {
    for (let offset = 0; offset < file.size; offset += chunkSize) {
      const bytes = await file.slice(offset, offset + chunkSize).arrayBuffer();
      if (!isCurrent()) return null;
      path = await invoke<string | null>("stage_clipboard_video", new Uint8Array(bytes), {
        headers: {
          "x-vidcord-extension": extension,
          "x-vidcord-id": id,
          "x-vidcord-offset": String(offset),
          "x-vidcord-total": String(file.size),
        },
      });
      if (path) return path;
    }
    throw new Error("The pasted video is empty or incomplete.");
  } finally {
    if (!path) await releaseStagedClipboardVideo(id).catch(() => {});
  }
}

export function releaseStagedClipboardVideo(path: string): Promise<void> {
  return invoke<void>("release_staged_clipboard_video", { path });
}

export function publishStagedOutput(stagedPath: string, destinationPath: string): Promise<string> {
  return invoke<string>("publish_staged_output", { stagedPath, destinationPath });
}

export function publishBatchStagedOutputs(
  stagedPaths: string[],
  destinationPaths: string[]
): Promise<BatchPublicationPayload> {
  return invoke<BatchPublicationPayload>("publish_batch_staged_outputs", {
    stagedPaths,
    destinationPaths,
  });
}

export function discardStagedOutput(stagedPath: string): Promise<void> {
  return invoke("discard_staged_output", { stagedPath });
}

export function getVaapiDevice(): Promise<string | null> {
  return invoke<string | null>("get_vaapi_device");
}

export function resolveOutputPath(
  inputPath: string,
  outputDirectory?: string,
  useInputDirectory = false,
  outputExtension: OutputExtension = "mp4"
): Promise<string> {
  return invoke<string>("resolve_output_path", {
    inputPath,
    outputDirectory,
    useInputDirectory,
    outputExtension,
  });
}

export function resolveStagingOutputPath(
  inputPath: string,
  outputExtension: OutputExtension = "mp4"
): Promise<string> {
  return invoke<string>("resolve_staging_output_path", { inputPath, outputExtension });
}

export function resolveBatchOutputPaths(
  inputPaths: string[],
  outputDirectory: string | undefined,
  useInputDirectory: boolean,
  staging: boolean
): Promise<string[]> {
  return invoke<string[]>("resolve_batch_output_paths", {
    inputPaths,
    outputDirectory,
    useInputDirectory,
    staging,
    outputExtension: "mp4",
  });
}

export function getOs(): Promise<string> {
  return invoke<string>("get_os");
}

export function sendSystemNotification(title: string, body: string): Promise<boolean> {
  return invoke<boolean>("send_system_notification", { title, body });
}

export type BugReport = {
  subject: string;
  body: string;
  reportPath: string;
};

export function collectBugReport(description: string | null): Promise<BugReport> {
  return invoke<BugReport>("collect_bug_report", { description });
}

/**
 * Deletes the saved full report copy after a confirmed endpoint send, so
 * a full log copy does not linger on disk. Not for the mailto fallback,
 * where the user may still need the file.
 */
export function deleteBugReport(reportPath: string): Promise<void> {
  return invoke("delete_bug_report", { reportPath });
}

export function saveSnapshotImage(
  outputPath: string,
  pngBytes: Uint8Array,
  overwrite: boolean
): Promise<string> {
  // Raw binary IPC: the PNG bytes are the request body, so they cross once
  // and unencoded instead of as one JSON number per byte. The destination
  // travels in headers, percent-encoded because header values cannot carry
  // arbitrary (e.g. non-ASCII) path characters.
  return invoke<string>("save_snapshot_image", pngBytes, {
    headers: {
      "x-vidcord-output-path": encodeURIComponent(outputPath),
      "x-vidcord-overwrite": overwrite ? "true" : "false",
    },
  });
}
