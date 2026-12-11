/**
 * Pure decision helpers for loading a video from the clipboard. The native
 * side reports file paths; file data without a path arrives as File/Blob
 * objects whose name or MIME type decides the staged file's extension.
 * Both routes end in the same path-based intake as drag and drop.
 */
export type ClipboardFileLike = {
  name: string;
  type: string;
};

export const MAX_CLIPBOARD_VIDEO_BYTES = 512 * 1024 * 1024;

const SUPPORTED_EXTENSIONS = new Set(["mp4", "avi", "mov", "mkv", "flv", "wmv", "webm"]);

const MIME_EXTENSIONS: Record<string, string> = {
  "video/mp4": "mp4",
  "video/webm": "webm",
  "video/quicktime": "mov",
  "video/x-matroska": "mkv",
  "video/x-msvideo": "avi",
  "video/avi": "avi",
  "video/x-flv": "flv",
  "video/x-ms-wmv": "wmv",
};

function extensionOf(name: string): string {
  const dot = name.lastIndexOf(".");
  return dot >= 0 ? name.slice(dot + 1).toLowerCase() : "";
}

/** The first clipboard path the desktop intake accepts, or null. */
export function firstSupportedVideoPath(paths: readonly string[]): string | null {
  for (const path of paths) {
    if (SUPPORTED_EXTENSIONS.has(extensionOf(path))) return path;
  }
  return null;
}

/** The supported extension for pasted file data, from its name or MIME type. */
export function clipboardVideoExtension(file: ClipboardFileLike): string | null {
  const fromName = extensionOf(file.name);
  if (SUPPORTED_EXTENSIONS.has(fromName)) return fromName;
  const type = file.type.split(";", 1)[0].trim().toLowerCase();
  return type.startsWith("video/") ? (MIME_EXTENSIONS[type] ?? null) : null;
}

/** The first pasted file that carries a usable video, or null. */
export function pickClipboardVideoFile<T extends ClipboardFileLike>(files: readonly T[]): T | null {
  for (const file of files) {
    if (clipboardVideoExtension(file) !== null) return file;
  }
  return null;
}

// Some WebViews never settle a clipboard permission request. Bound the
// fallback so another paste can be attempted even if the prompt is lost.
export async function readClipboardVideo(): Promise<File | null> {
  let timer: ReturnType<typeof setTimeout> | undefined;
  const read = async () => {
    for (const item of await navigator.clipboard.read()) {
      const type = item.types.find((type) => clipboardVideoExtension({ name: "", type }));
      if (type) return new File([await item.getType(type)], "", { type });
    }
    return null;
  };
  try {
    return await Promise.race([
      read(),
      new Promise<null>((resolve) => {
        timer = setTimeout(() => resolve(null), 5000);
      }),
    ]);
  } catch {
    return null;
  } finally {
    clearTimeout(timer);
  }
}
