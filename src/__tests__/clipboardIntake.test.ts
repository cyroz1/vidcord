import { describe, expect, it } from "vitest";
import {
  clipboardVideoExtension,
  firstSupportedVideoPath,
  pickClipboardVideoFile,
} from "../clipboardIntake";

describe("clipboard intake helpers", () => {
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
    expect(clipboardVideoExtension({ name: "", type: "video/webm" })).toBe("webm");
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
