import { FFmpeg, FFFSType } from "@ffmpeg/ffmpeg";
import coreURL from "@ffmpeg/core?url";
import wasmURL from "@ffmpeg/core/wasm?url";
import coreMtURL from "@ffmpeg/core-mt?url";
import wasmMtURL from "@ffmpeg/core-mt/wasm?url";
import workerMtURL from "@ffmpeg/core-mt/worker?url";
import { isBrowserFileSizeSupported, MAX_BROWSER_INPUT_LABEL } from "./webMedia";

export type FfmpegProgressEvent = {
  progress: number;
  time: number;
  frame?: number;
  speed?: number;
  bytes?: number;
  stage?: "reading";
};

export type FfmpegProgressHandler = (event: FfmpegProgressEvent) => void;

export type BrowserEncoderLoadProgress = {
  stage: "downloading" | "starting";
  loadedBytes: number;
  totalBytes: number | null;
};

/**
 * How long an encoder worker may go without emitting a progress event or
 * settling before it is declared stalled. Healthy encodes emit progress
 * constantly; a worker that goes quiet for this long (on phones the OS can
 * kill it under memory pressure, typically right after the final 100%
 * progress event during mux/finalization, without ever replying) will never
 * settle its exec promise on its own.
 */
const ENCODER_STALL_SILENCE_MS = 4 * 60_000;
/** Character cap for the retained FFmpeg diagnostics quoted in errors. */
const LOG_BUFFER_LIMIT = 32_000;
// The key=value lines FFmpeg's -progress report writes to stdout. Anything
// else on stdout is ordinary log output and stays in the log buffer.
const PROGRESS_LOG_LINE =
  /^(?:frame|fps|bitrate|total_size|out_time|out_time_us|out_time_ms|dup_frames|drop_frames|speed|progress|stream_\d+_\d+_q)=/;

export class EncoderStallError extends Error {}

export function isEncoderStallError(error: unknown): error is EncoderStallError {
  return error instanceof EncoderStallError;
}

export type BrowserFfmpegSession = {
  readVideoCodec?: () => Promise<string | null>;
  prepareFile: (
    argsForInput: (inputName: string) => string[],
    outputName: string,
    onProgress?: FfmpegProgressHandler
  ) => Promise<void>;
  transcode: (
    argsForInput: (inputName: string) => string[],
    outputName: string,
    onProgress?: FfmpegProgressHandler
  ) => Promise<Uint8Array<ArrayBuffer>>;
  run: (
    argsForInput: (inputName: string) => string[],
    onProgress?: FfmpegProgressHandler,
    onLog?: (message: string) => void,
    timeoutMs?: number
  ) => Promise<string>;
  dispose: () => Promise<void>;
};

type WasmSource = {
  url: string;
  cleanup: () => void;
};

type EncoderCore = {
  coreURL: string;
  wasmURL: string;
  workerURL?: string;
};

/**
 * The multithreaded core uses a pool of browser workers. It
 * needs SharedArrayBuffer, which browsers only expose on cross-origin
 * isolated pages (the hosted site sends COOP/COEP headers to get it).
 * Everywhere else (desktop webview, local previews, non-isolated tabs)
 * the single-threaded core keeps its exact previous load path.
 */
function encoderCore(): EncoderCore {
  return globalThis.crossOriginIsolated === true && typeof SharedArrayBuffer !== "undefined"
    ? { coreURL: coreMtURL, wasmURL: wasmMtURL, workerURL: workerMtURL }
    : { coreURL, wasmURL };
}

function directWasmSource(url: string): WasmSource {
  return { url, cleanup: () => undefined };
}

function isWasmBytes(bytes: Uint8Array): boolean {
  return (
    bytes.length >= 4 &&
    bytes[0] === 0x00 &&
    bytes[1] === 0x61 &&
    bytes[2] === 0x73 &&
    bytes[3] === 0x6d
  );
}

function responseContentLength(response: Response): number | null {
  // Fetch exposes decoded body bytes, while Content-Length describes the
  // encoded transfer. Those sizes cannot be compared or used for progress.
  const encoding = response.headers.get("content-encoding");
  if (encoding && encoding.toLowerCase() !== "identity") return null;
  const contentLength = Number(response.headers.get("content-length"));
  return Number.isFinite(contentLength) && contentLength > 0 ? contentLength : null;
}

async function resolveWasmSource(
  wasmUrl: string,
  signal: AbortSignal,
  onProgress?: (progress: BrowserEncoderLoadProgress) => void
): Promise<WasmSource> {
  let response: Response;

  try {
    response = await fetch(`${wasmUrl}.gz`, { cache: "force-cache", signal });
  } catch {
    signal.throwIfAborted();
    // Desktop builds keep the uncompressed asset, so a missing compressed
    // sibling is expected outside the hosted browser bundle.
    return directWasmSource(wasmUrl);
  }

  if (!response.ok) return directWasmSource(wasmUrl);

  const totalBytes = responseContentLength(response);
  let loadedBytes = 0;
  const reportDownload = () => onProgress?.({ stage: "downloading", loadedBytes, totalBytes });
  reportDownload();

  const body = (response.body ?? (await response.blob()).stream()).pipeThrough(
    new TransformStream<Uint8Array<ArrayBuffer>, Uint8Array<ArrayBuffer>>({
      transform(chunk, output) {
        signal.throwIfAborted();
        loadedBytes += chunk.byteLength;
        reportDownload();
        output.enqueue(chunk);
      },
    })
  );
  // Read only enough to identify the payload. Some hosts serve this asset
  // with Content-Encoding, in which case Fetch has already decoded it.
  const reader = body.getReader();
  const prefix = new Uint8Array(4);
  let prefixLength = 0;
  const firstChunks: Uint8Array<ArrayBuffer>[] = [];
  while (prefixLength < prefix.length) {
    const { value, done } = await reader.read();
    if (done) break;
    firstChunks.push(value);
    const header = value.subarray(0, prefix.length - prefixLength);
    prefix.set(header, prefixLength);
    prefixLength += header.length;
  }
  const isGzip = prefix[0] === 0x1f && prefix[1] === 0x8b;
  if (!isGzip && !isWasmBytes(prefix)) {
    await reader.cancel();
    return directWasmSource(wasmUrl);
  }
  if (isGzip && typeof DecompressionStream === "undefined") {
    await reader.cancel();
    throw new Error("This browser cannot decompress the WebAssembly encoder bundle.");
  }

  const stream = new ReadableStream<Uint8Array<ArrayBuffer>>({
    async pull(output) {
      const firstChunk = firstChunks.shift();
      if (firstChunk) {
        output.enqueue(firstChunk);
        return;
      }
      const { value, done } = await reader.read();
      if (done) output.close();
      else output.enqueue(value);
    },
    cancel(reason) {
      return reader.cancel(reason);
    },
  });
  const wasmStream = isGzip
    ? stream.pipeThrough<Uint8Array<ArrayBuffer>>(new DecompressionStream("gzip"))
    : stream;
  const wasmBlob = await new Response(wasmStream, {
    headers: { "Content-Type": "application/wasm" },
  }).blob();
  signal.throwIfAborted();
  const blobURL = URL.createObjectURL(wasmBlob);

  return {
    url: blobURL,
    cleanup: () => URL.revokeObjectURL(blobURL),
  };
}

function readBytes(data: Uint8Array | string): Uint8Array<ArrayBuffer> {
  if (typeof data === "string") return new TextEncoder().encode(data);
  if (data.buffer instanceof ArrayBuffer) {
    return new Uint8Array(data.buffer, data.byteOffset, data.byteLength);
  }

  // FFmpeg normally transfers an ArrayBuffer from its worker. Keep a safe
  // fallback for runtimes backed by SharedArrayBuffer-like memory.
  const copy = new Uint8Array(data.byteLength);
  copy.set(data);
  return copy;
}

function inputFileName(file: File, sequence: number): string {
  const extension = file.name.match(/\.([a-z0-9]+)$/i)?.[1]?.toLowerCase() ?? "mp4";
  return `input-${sequence}.${extension}`;
}

export class BrowserFfmpegEngine {
  private ffmpeg: FFmpeg | null = null;

  private loading: Promise<void> | null = null;

  private loadProgress: {
    listeners: Set<(progress: BrowserEncoderLoadProgress) => void>;
    latest: BrowserEncoderLoadProgress | null;
  } | null = null;

  private loadGeneration = 0;

  private loadController: AbortController | null = null;

  private sessionOwner: symbol | null = null;

  private sequence = 0;

  private operationProgressHandler: FfmpegProgressHandler | null = null;

  private progressReport: FfmpegProgressEvent = { progress: Number.NaN, time: Number.NaN };

  private hasStructuredProgress = false;

  private logLines: string[] = [];

  private logSize = 0;

  private runLogHandler: ((message: string) => void) | null = null;

  /**
   * The diagnostics buffer keeps the newest LOG_BUFFER_LIMIT characters.
   * Lines are stored individually with a running size so appending costs
   * O(1) per line; the joined text is only built when an error quotes it
   * or a `run()` caller asks for the full log.
   */
  private appendLog(line: string): void {
    const stored = line.length > LOG_BUFFER_LIMIT ? line.slice(-LOG_BUFFER_LIMIT) : line;
    this.logLines.push(stored);
    this.logSize += stored.length + 1;
    while (this.logSize > LOG_BUFFER_LIMIT && this.logLines.length > 1) {
      const removed = this.logLines.shift();
      if (removed === undefined) break;
      this.logSize -= removed.length + 1;
    }
  }

  private logText(): string {
    return this.logLines.join("\n");
  }

  private clearLog(): void {
    this.logLines = [];
    this.logSize = 0;
  }

  private stallWatch: {
    deadline: number;
    timer: ReturnType<typeof setTimeout>;
    fire: () => void;
  } | null = null;

  private readonly handleProgress = ({ progress, time }: FfmpegProgressEvent) => {
    // The core sometimes sends FFmpeg's no-timestamp sentinel as an
    // unsigned-looking 64-bit value. It cannot describe encoded media.
    const usableTime = Number.isSafeInteger(time) && time >= 0;
    const event = {
      progress: usableTime && Number.isFinite(progress) ? Math.max(0, Math.min(1, progress)) : 0,
      time: usableTime ? time : Number.NaN,
    };
    this.refreshWatchdog();
    if (!this.hasStructuredProgress) this.operationProgressHandler?.(event);
  };

  private refreshWatchdog(): void {
    const watch = this.stallWatch;
    if (watch) watch.deadline = performance.now() + ENCODER_STALL_SILENCE_MS;
  }

  private readonly handleLog = ({ message, type }: { message: string; type?: string }) => {
    if (type === "stdout" && this.operationProgressHandler) {
      for (const line of message.split(/\r?\n/)) {
        this.readProgressLine(line);
        // Progress reports stay out of the log, but anything else FFmpeg
        // writes to stdout (banner, stream info) still belongs in the
        // diagnostics that failure errors quote.
        const trimmed = line.trim();
        if (trimmed && !PROGRESS_LOG_LINE.test(trimmed)) {
          this.runLogHandler?.(trimmed);
          this.appendLog(trimmed);
        }
      }
      return;
    }
    this.refreshWatchdog();
    this.runLogHandler?.(message);
    this.appendLog(message);
  };

  private readProgressLine(line: string): void {
    const [key, raw] = line.trim().split("=", 2);
    if (key === "progress" && (raw === "continue" || raw === "end")) {
      this.refreshWatchdog();
      this.hasStructuredProgress = true;
      this.operationProgressHandler?.(this.progressReport);
      this.progressReport = { progress: Number.NaN, time: Number.NaN };
      return;
    }

    const value = raw?.trim();
    if (!value) return;
    const number = Number(key === "speed" ? value.replace(/x$/, "") : value);
    if (!Number.isFinite(number) || number < 0) return;
    if (key === "out_time_us" && Number.isSafeInteger(number)) this.progressReport.time = number;
    if (key === "frame") this.progressReport.frame = number;
    if (key === "speed") this.progressReport.speed = number;
    if (key === "total_size") this.progressReport.bytes = number;
  }

  private argsWithProgress(args: string[], onProgress?: FfmpegProgressHandler): string[] {
    this.progressReport = { progress: Number.NaN, time: Number.NaN };
    this.hasStructuredProgress = false;
    // Automatic sizing can exhaust the WASM pthread pool before x264
    // starts. Bound decoder, filter and encoder workers independently.
    if (encoderCore().workerURL && args.includes("-i")) {
      const cores = globalThis.navigator?.hardwareConcurrency || 4;
      const decode = String(Math.min(4, cores));
      args = [
        "-filter_threads",
        decode,
        "-filter_complex_threads",
        decode,
        "-threads:v",
        decode,
        ...args,
      ];
      const codec = args.indexOf("libx264");
      if (codec >= 0) args.splice(codec + 1, 0, "-threads:v", String(Math.min(8, cores)));
    }
    return onProgress
      ? ["-nostats", "-stats_period", "0.25", "-progress", "pipe:1", ...args]
      : args;
  }

  get isLoaded(): boolean {
    return this.ffmpeg?.loaded === true;
  }

  async load(onProgress?: (progress: BrowserEncoderLoadProgress) => void): Promise<void> {
    if (this.ffmpeg?.loaded) return;
    if (this.loading) {
      if (onProgress && this.loadProgress) {
        this.loadProgress.listeners.add(onProgress);
        if (this.loadProgress.latest) onProgress(this.loadProgress.latest);
      }
      return this.loading;
    }

    const progressState = {
      listeners: new Set(onProgress ? [onProgress] : []),
      latest: null as BrowserEncoderLoadProgress | null,
    };
    this.loadProgress = progressState;
    const reportProgress = (progress: BrowserEncoderLoadProgress) => {
      progressState.latest = progress;
      for (const listener of progressState.listeners) listener(progress);
    };

    const ffmpeg = new FFmpeg();
    ffmpeg.on("progress", this.handleProgress);
    ffmpeg.on("log", this.handleLog);
    this.ffmpeg = ffmpeg;
    const loadGeneration = this.loadGeneration;
    const controller = new AbortController();
    this.loadController = controller;
    const timeout = setTimeout(() => {
      controller.abort(new Error("The browser encoder took too long to load. Please retry."));
      ffmpeg.terminate();
    }, 120_000);
    this.loading = (async () => {
      let wasmSource: WasmSource | null = null;

      try {
        const core = encoderCore();
        wasmSource = await resolveWasmSource(core.wasmURL, controller.signal, reportProgress);
        if (this.loadGeneration !== loadGeneration || this.ffmpeg !== ffmpeg) {
          ffmpeg.terminate();
          throw new Error("The browser encoder load was cancelled.");
        }
        reportProgress({ stage: "starting", loadedBytes: 0, totalBytes: null });
        await ffmpeg.load(
          {
            coreURL: core.coreURL,
            wasmURL: wasmSource.url,
            ...(core.workerURL ? { workerURL: core.workerURL } : {}),
          },
          { signal: controller.signal }
        );
        controller.signal.throwIfAborted();
      } catch (error: unknown) {
        if (this.ffmpeg === ffmpeg) this.ffmpeg = null;
        ffmpeg.terminate();
        throw new Error(
          `The browser encoder could not start: ${String(controller.signal.reason ?? error)}`
        );
      } finally {
        clearTimeout(timeout);
        wasmSource?.cleanup();
        if (this.loadGeneration === loadGeneration) {
          this.loading = null;
          this.loadController = null;
          this.loadProgress = null;
        }
      }
    })();
    return this.loading;
  }

  async createSession(file: File): Promise<BrowserFfmpegSession> {
    if (!isBrowserFileSizeSupported(file)) {
      throw new Error(`Browser exports support video files up to ${MAX_BROWSER_INPUT_LABEL}.`);
    }
    if (this.sessionOwner) throw new Error("The browser encoder is busy.");
    const owner = Symbol("browser export session");
    this.sessionOwner = owner;
    const operationGeneration = this.loadGeneration;
    try {
      await this.load();
    } catch (error: unknown) {
      if (this.sessionOwner === owner) this.sessionOwner = null;
      throw error;
    }
    const ffmpeg = this.ffmpeg;
    if (!ffmpeg || this.loadGeneration !== operationGeneration) {
      if (this.sessionOwner === owner) this.sessionOwner = null;
      throw new Error("Export cancelled.");
    }

    const sequence = ++this.sequence;
    const mountPoint = `/input-${sequence}`;
    const name = inputFileName(file, sequence);
    const inputName = `${mountPoint}/${name}`;
    let mounted = false;
    const cleanupInput = async () => {
      if (this.ffmpeg === ffmpeg) {
        await this.withStallWatchdog(async () => {
          if (mounted) await ffmpeg.unmount(mountPoint).catch(() => false);
          await ffmpeg.deleteDir(mountPoint).catch(() => false);
        }).catch(() => undefined);
      }
      if (this.sessionOwner === owner) this.sessionOwner = null;
    };
    try {
      this.assertActive(ffmpeg, operationGeneration);
      await this.withStallWatchdog(() => ffmpeg.createDir(mountPoint));
      mounted = await this.withStallWatchdog(() =>
        ffmpeg.mount(FFFSType.WORKERFS, { blobs: [{ name, data: file }] }, mountPoint)
      );
      if (!mounted) throw new Error("The browser encoder could not open this video.");
      this.assertActive(ffmpeg, operationGeneration);
    } catch (error: unknown) {
      await cleanupInput();
      throw error;
    }

    let disposed = false;
    const preparedFiles = new Set<string>();
    const ensureActive = () => {
      if (disposed) throw new Error("Export session closed.");
      this.assertActive(ffmpeg, operationGeneration);
    };

    const transcode = async (
      argsForInput: (inputName: string) => string[],
      outputName: string,
      onProgress?: FfmpegProgressHandler
    ): Promise<Uint8Array<ArrayBuffer>> => {
      ensureActive();
      this.clearLog();
      this.runLogHandler = null;
      let outputRemoved = false;
      try {
        this.operationProgressHandler = onProgress ?? null;
        const exitCode = await this.withStallWatchdog(() =>
          ffmpeg.exec(this.argsWithProgress(argsForInput(inputName), onProgress))
        );
        ensureActive();
        if (exitCode !== 0) {
          throw new Error(
            `FFmpeg stopped with exit code ${exitCode}.\n${this.logText().slice(-4000)}`
          );
        }
        onProgress?.({ progress: 0, time: Number.NaN, stage: "reading" });
        const bytes = readBytes(await this.withStallWatchdog(() => ffmpeg.readFile(outputName)));
        ensureActive();
        if (bytes.byteLength === 0) throw new Error("FFmpeg produced an empty output file.");
        // Delete the WASM FS copy before returning, so the bytes are not
        // held twice while the caller wraps them in a Blob for download.
        // The finally below repeats the delete as a safety net, but only
        // on the error paths that never reach this point.
        await this.withStallWatchdog(() => ffmpeg.deleteFile(outputName)).catch(
          (error: unknown) => {
            if (isEncoderStallError(error)) throw error;
          }
        );
        outputRemoved = true;
        ensureActive();
        return bytes;
      } catch (error: unknown) {
        // A stalled worker already tore the engine down; report the stall
        // as-is instead of masking it as a cancellation.
        if (!isEncoderStallError(error)) ensureActive();
        throw error;
      } finally {
        if (this.ffmpeg === ffmpeg) {
          this.operationProgressHandler = null;
          this.runLogHandler = null;
        }
        if (!outputRemoved && this.ffmpeg === ffmpeg) {
          await this.withStallWatchdog(() => ffmpeg.deleteFile(outputName)).catch(
            (error: unknown) => {
              if (isEncoderStallError(error)) throw error;
            }
          );
        }
      }
    };

    const run = async (
      argsForInput: (inputName: string) => string[],
      onProgress?: FfmpegProgressHandler,
      onLog?: (message: string) => void,
      timeoutMs = -1
    ): Promise<string> => {
      ensureActive();
      this.clearLog();
      try {
        this.runLogHandler = onLog ?? null;
        this.operationProgressHandler = onProgress ?? null;
        const exitCode = await this.withStallWatchdog(() =>
          ffmpeg.exec(this.argsWithProgress(argsForInput(inputName), onProgress), timeoutMs)
        );
        ensureActive();
        if (exitCode !== 0) {
          throw new Error(
            `FFmpeg stopped with exit code ${exitCode}.\n${this.logText().slice(-4000)}`
          );
        }
        return this.logText();
      } catch (error: unknown) {
        // A stalled worker already tore the engine down; report the stall
        // as-is instead of masking it as a cancellation.
        if (!isEncoderStallError(error)) ensureActive();
        throw error;
      } finally {
        if (this.ffmpeg === ffmpeg) {
          this.operationProgressHandler = null;
          this.runLogHandler = null;
        }
      }
    };

    const dispose = async () => {
      if (disposed) return;
      disposed = true;
      if (this.ffmpeg === ffmpeg) {
        this.operationProgressHandler = null;
        this.runLogHandler = null;
      }
      if (this.ffmpeg === ffmpeg && preparedFiles.size > 0) {
        await this.withStallWatchdog(() =>
          Promise.all([...preparedFiles].map((path) => ffmpeg.deleteFile(path).catch(() => false)))
        ).catch(() => undefined);
      }
      await cleanupInput();
    };

    const prepareFile: BrowserFfmpegSession["prepareFile"] = async (
      argsForInput,
      outputName,
      onProgress
    ) => {
      preparedFiles.add(outputName);
      await run(argsForInput, onProgress);
      // The only callers are GIF palette passes, whose output the render
      // pass consumes from the FS. Checking existence by directory listing
      // avoids transferring the whole intermediate into JS just to learn
      // it is non-empty; a palette the render pass cannot use fails there
      // with FFmpeg's own error.
      let entries: { name: string; isDir: boolean }[];
      try {
        entries = await this.withStallWatchdog(() => ffmpeg.listDir("/"));
      } catch (error: unknown) {
        if (isEncoderStallError(error)) throw error;
        ensureActive();
        throw new Error(
          `FFmpeg did not create the intermediate file ${outputName}.\n${this.logText().slice(-4000)}\n${String(error)}`
        );
      }
      if (!entries.some((entry) => !entry.isDir && entry.name === outputName)) {
        throw new Error(
          `FFmpeg did not create the intermediate file ${outputName}.\n${this.logText().slice(-4000)}`
        );
      }
    };

    const readVideoCodec = async () => {
      ensureActive();
      const probeName = "video-codec.txt";
      try {
        const code = await this.withStallWatchdog(() =>
          ffmpeg.ffprobe(
            [
              "-v",
              "error",
              "-select_streams",
              "v:0",
              "-show_entries",
              "stream=codec_name",
              "-of",
              "csv=p=0",
              "-o",
              probeName,
              inputName,
            ],
            5_000
          )
        );
        ensureActive();
        // This WASM wrapper can leave its return flag at -1 after a
        // successful probe. Only consume a complete codec record.
        if (code !== 0 && code !== -1) return null;
        const codec = await this.withStallWatchdog(() => ffmpeg.readFile(probeName, "utf8"));
        ensureActive();
        const codecName = typeof codec === "string" ? codec.trim() : "";
        return /^[a-z0-9_]+$/.test(codecName) ? codecName : null;
      } catch (error: unknown) {
        if (isEncoderStallError(error)) throw error;
        ensureActive();
        return null;
      } finally {
        if (this.ffmpeg === ffmpeg) {
          await this.withStallWatchdog(() => ffmpeg.deleteFile(probeName)).catch(
            (error: unknown) => {
              if (isEncoderStallError(error)) throw error;
            }
          );
        }
      }
    };

    return { transcode, run, prepareFile, readVideoCodec, dispose };
  }

  async transcode(
    file: File,
    argsForInput: (inputName: string) => string[],
    outputName: string,
    onProgress?: FfmpegProgressHandler
  ): Promise<Uint8Array<ArrayBuffer>> {
    const session = await this.createSession(file);
    try {
      return await session.transcode(argsForInput, outputName, onProgress);
    } finally {
      await session.dispose();
    }
  }

  async run(
    file: File,
    argsForInput: (inputName: string) => string[],
    onProgress?: FfmpegProgressHandler,
    onLog?: (message: string) => void,
    timeoutMs = -1
  ): Promise<string> {
    const session = await this.createSession(file);
    try {
      return await session.run(argsForInput, onProgress, onLog, timeoutMs);
    } finally {
      await session.dispose();
    }
  }

  private assertActive(ffmpeg: FFmpeg, operationGeneration: number): void {
    if (this.loadGeneration !== operationGeneration || this.ffmpeg !== ffmpeg || !ffmpeg.loaded) {
      throw new Error("Export cancelled.");
    }
  }

  /**
   * Bounds one worker request. The worker-side promise can fail to settle when the browser kills the worker (phones under memory
   * pressure do this silently), which used to park exports at 100% on
   * "Continuing…" forever. The watchdog fails loudly instead, and tears the
   * wedged worker down so the next export reloads fresh.
   */
  private withStallWatchdog<T>(exec: () => Promise<T>): Promise<T> {
    return new Promise<T>((resolve, reject) => {
      let settled = false;
      const settle = (fn: () => void) => {
        if (settled) return;
        settled = true;
        if (this.stallWatch?.fire === onStall) this.disarmStallWatchdog();
        fn();
      };
      // If the watchdog fires first it rejects with the stall error and the
      // wedged worker is torn down; a late exec result is then ignored.
      const onStall = () =>
        settle(() =>
          reject(
            new EncoderStallError(
              "The browser encoder stopped responding. Your video never left this device. Try the export again."
            )
          )
        );
      this.armStallWatchdog(onStall);
      try {
        exec().then(
          (result) => settle(() => resolve(result)),
          (error) => settle(() => reject(error))
        );
      } catch (error) {
        settle(() => reject(error));
      }
    });
  }

  private armStallWatchdog(fire: () => void): void {
    this.disarmStallWatchdog();
    // Progress can arrive for every frame. Update only the deadline on
    // activity and reschedule when the existing timer actually wakes.
    const check = () => {
      const watch = this.stallWatch;
      if (watch?.fire !== fire) return;
      const remaining = watch.deadline - performance.now();
      if (remaining > 0) watch.timer = setTimeout(check, remaining);
      else this.fireStallWatchdog();
    };
    this.stallWatch = {
      deadline: performance.now() + ENCODER_STALL_SILENCE_MS,
      timer: setTimeout(check, ENCODER_STALL_SILENCE_MS),
      fire,
    };
  }

  private disarmStallWatchdog(): void {
    const watch = this.stallWatch;
    if (watch) clearTimeout(watch.timer);
    this.stallWatch = null;
  }

  private fireStallWatchdog(): void {
    const watch = this.stallWatch;
    this.stallWatch = null;
    // The worker thread is wedged: on phones the OS can kill it under memory
    // pressure (typically right after the final 100% progress event, during
    // mux/finalization) without ever replying, which used to park exports at
    // 100% on "Continuing…" forever. Terminate it to release its memory, then
    // reuse cancel()'s teardown (its controller is already null here) so the
    // next export reloads a fresh worker instead of reusing this one.
    watch?.fire();
    this.cancel();
  }

  cancel(): void {
    this.disarmStallWatchdog();
    this.loadGeneration += 1;
    this.loadController?.abort(new Error("Export cancelled."));
    this.loadController = null;
    this.loading = null;
    this.loadProgress = null;
    this.sessionOwner = null;
    this.operationProgressHandler = null;
    this.runLogHandler = null;
    if (!this.ffmpeg) return;
    this.ffmpeg.off("progress", this.handleProgress);
    this.ffmpeg.off("log", this.handleLog);
    this.ffmpeg.terminate();
    this.ffmpeg = null;
  }

  dispose(): void {
    this.cancel();
  }
}
