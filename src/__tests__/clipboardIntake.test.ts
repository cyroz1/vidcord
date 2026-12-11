import { describe, expect, it, vi } from "vitest";
import {
  clipboardVideoExtension,
  firstSupportedVideoPath,
  pickClipboardVideoFile,
  readClipboardVideo,
} from "../clipboardIntake";

import { invoke } from "@tauri-apps/api/core";
import { stageClipboardVideo } from "../ipc";

vi.mock("@tauri-apps/api/core", () => ({ invoke: vi.fn() }));

describe("clipboard intake helpers", () => {
  it("bounds stalled clipboard reads", async () => {
    vi.useFakeTimers();
    vi.stubGlobal("navigator", { clipboard: { read: () => new Promise(() => {}) } });
    try {
      const result = readClipboardVideo();
      await vi.advanceTimersByTimeAsync(5000);
      await expect(result).resolves.toBeNull();
    } finally {
      vi.unstubAllGlobals();
      vi.useRealTimers();
    }
  });

  it("stages large files sequentially and releases partial transfers on replacement", async () => {
    const bytes = 4 * 1024 * 1024;
    const file = new Blob([new Uint8Array(bytes + 1)]);
    const mock = vi
      .mocked(invoke)
      .mockResolvedValueOnce(null)
      .mockResolvedValueOnce("/tmp/video.mp4");
    await expect(stageClipboardVideo(file, "mp4", () => true)).resolves.toBe("/tmp/video.mp4");
    expect(mock.mock.calls.map(([, data]) => (data as Uint8Array).length)).toEqual([bytes, 1]);
    mock.mockClear().mockResolvedValue(null);
    await expect(
      stageClipboardVideo(file, "mp4", () => mock.mock.calls.length === 0)
    ).resolves.toBeNull();
    expect(mock).toHaveBeenLastCalledWith("release_staged_clipboard_video", {
      path: expect.any(String),
    });
  });

  it("picks the first supported video path from native clipboard paths", () => {
    expect(
      firstSupportedVideoPath(["C:\\notes.txt", "D:\\clips\\run.MP4", "D:\\clips\\other.mkv"])
    ).toBe("D:\\clips\\run.MP4");
    expect(firstSupportedVideoPath(["/home/user/clip.webm"])).toBe("/home/user/clip.webm");
  });

  it("returns null when no clipboard path is a supported video", () => {
    expect(firstSupportedVideoPath(["C:\\photo.png", "C:\\song.mp3"])).toBeNull();
    expect(firstSupportedVideoPath([])).toBeNull();
  });

  it("derives the extension from the file name before the MIME type", () => {
    expect(clipboardVideoExtension({ name: "clip.MOV", type: "" })).toBe("mov");
    expect(clipboardVideoExtension({ name: "clip.mp4", type: "video/webm" })).toBe("mp4");
  });

  it("falls back to the MIME type for unnamed pasted blobs", () => {
    expect(clipboardVideoExtension({ name: "", type: "video/webm; codecs=vp9" })).toBe("webm");
    expect(clipboardVideoExtension({ name: "download", type: "video/quicktime" })).toBe("mov");
    expect(clipboardVideoExtension({ name: "", type: "video/x-matroska" })).toBe("mkv");
  });

  it("rejects files that are not usable videos", () => {
    expect(clipboardVideoExtension({ name: "photo.png", type: "image/png" })).toBeNull();
    expect(clipboardVideoExtension({ name: "", type: "" })).toBeNull();
  });

  it("picks the first usable pasted file", () => {
    const text = { name: "notes.txt", type: "text/plain" };
    const video = { name: "", type: "video/mp4" };
    expect(pickClipboardVideoFile([text, video])).toBe(video);
    expect(pickClipboardVideoFile([text])).toBeNull();
    expect(pickClipboardVideoFile([])).toBeNull();
  });
});
