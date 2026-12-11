// @vitest-environment happy-dom
import { act, createRef } from "react";
import { createRoot } from "react-dom/client";
import { expect, it, vi } from "vitest";

const mocks = vi.hoisted(() => ({
  prepare: vi.fn(),
  release: vi.fn().mockResolvedValue(undefined),
}));
vi.mock("../ipc", () => ({
  preparePreviewSource: mocks.prepare,
  releasePreviewSource: mocks.release,
}));
vi.mock("@tauri-apps/api/core", () => ({
  convertFileSrc: (path: string) => `asset://localhost${path}`,
}));
import PreviewPane, { type PreviewHandle } from "../components/PreviewPane";

(globalThis as { IS_REACT_ACT_ENVIRONMENT?: boolean }).IS_REACT_ACT_ENVIRONMENT = true;

it("releases stale preparation results without replacing the newly selected preview", async () => {
  let resolveA!: (url: string) => void;
  let resolveB!: (url: string) => void;
  mocks.prepare
    .mockReturnValueOnce(new Promise<string>((resolve) => (resolveA = resolve)))
    .mockReturnValueOnce(new Promise<string>((resolve) => (resolveB = resolve)));
  const container = document.createElement("div");
  const root = createRoot(container);
  const probe = {
    duration: 6,
    width: 320,
    height: 180,
    bitrate: 1000,
    codec: "h264",
    audio_tracks: [],
  };
  const render = (path: string) =>
    root.render(
      <PreviewPane
        filePath={path}
        probeData={probe}
        cropAspectRatio=""
        loadingVideo={false}
        startTime={0}
        endTime={6}
        removeAudio={true}
        loopPlayback={false}
      />
    );
  try {
    await act(async () => render("/a.mp4"));
    expect(container.querySelector("video")?.getAttribute("src")).toBeNull();
    await act(async () => render("/b.mp4"));
    await act(async () => resolveB("http://127.0.0.1:9000/private-b"));
    expect(container.querySelector("video")?.src).toBe("http://127.0.0.1:9000/private-b");
    await act(async () => resolveA("http://127.0.0.1:9000/private-a"));
    expect(mocks.release).toHaveBeenCalledWith("http://127.0.0.1:9000/private-a");
    expect(container.querySelector("video")?.src).toBe("http://127.0.0.1:9000/private-b");
  } finally {
    await act(async () => root.unmount());
  }
  expect(mocks.release).toHaveBeenCalledWith("http://127.0.0.1:9000/private-b");
});

it("keeps the paused HTML player on its current frame when playback stops", async () => {
  mocks.prepare.mockReset().mockResolvedValue("http://127.0.0.1:9000/private-a");
  const container = document.createElement("div");
  const root = createRoot(container);
  const handle = createRef<PreviewHandle>();
  const probe = {
    duration: 6,
    width: 320,
    height: 180,
    bitrate: 1000,
    codec: "h264",
    audio_tracks: [],
  };
  try {
    await act(async () =>
      root.render(
        <PreviewPane
          ref={handle}
          filePath="/a.mp4"
          probeData={probe}
          cropAspectRatio=""
          loadingVideo={false}
          startTime={0}
          endTime={6}
          removeAudio={true}
          loopPlayback={false}
        />
      )
    );
    const video = container.querySelector("video");
    expect(video?.src).toBe("http://127.0.0.1:9000/private-a");
    await act(async () => {
      video?.dispatchEvent(new Event("loadedmetadata"));
    });
    expect(video?.style.display).toBe("block");
    await act(async () => {
      handle.current?.startPlayback();
    });
    await act(async () => {
      handle.current?.stopPlayback();
    });
    // Stopping only pauses the element: the source is not torn down or
    // reloaded and the video stays visible on the frame it stopped on.
    expect(video?.src).toBe("http://127.0.0.1:9000/private-a");
    expect(video?.style.display).toBe("block");
    expect(video?.paused).toBe(true);
  } finally {
    await act(async () => root.unmount());
  }
});

it("shows the failure state when the current preview candidate errors", async () => {
  mocks.prepare.mockReset().mockResolvedValue("http://127.0.0.1:9000/private-a");
  const container = document.createElement("div");
  const root = createRoot(container);
  const probe = {
    duration: 6,
    width: 320,
    height: 180,
    bitrate: 1000,
    codec: "h264",
    audio_tracks: [],
  };
  try {
    await act(async () =>
      root.render(
        <PreviewPane
          filePath="/a.mp4"
          probeData={probe}
          cropAspectRatio=""
          loadingVideo={false}
          startTime={0}
          endTime={6}
          removeAudio={true}
          loopPlayback={false}
        />
      )
    );
    const video = container.querySelector("video")!;
    expect(video.src).toBe("http://127.0.0.1:9000/private-a");
    await act(async () => {
      video.dispatchEvent(new Event("error"));
    });
    expect(container.textContent).toContain("HTML video preview unavailable");
  } finally {
    await act(async () => root.unmount());
  }
});

it("does not wedge when the first playback candidate fails and the fallback succeeds", async () => {
  // A Windows-style path yields two asset-protocol candidates (the raw path
  // and its forward-slash normalization); prepare returns null off Linux, so
  // playback walks the candidate list itself.
  mocks.prepare.mockReset().mockResolvedValue(null);
  const container = document.createElement("div");
  const root = createRoot(container);
  const handle = createRef<PreviewHandle>();
  const probe = {
    duration: 6,
    width: 320,
    height: 180,
    bitrate: 1000,
    codec: "h264",
    audio_tracks: [],
  };
  const filePath = "C:\\clips\\a.mp4";
  const firstCandidate = `asset://localhost${filePath}`;
  const fallbackCandidate = "asset://localhostC:/clips/a.mp4";
  try {
    await act(async () =>
      root.render(
        <PreviewPane
          ref={handle}
          filePath={filePath}
          probeData={probe}
          cropAspectRatio=""
          loadingVideo={false}
          startTime={0}
          endTime={6}
          removeAudio={true}
          loopPlayback={false}
        />
      )
    );
    const video = container.querySelector("video")!;
    expect(video.getAttribute("src")).toBe(firstCandidate);
    // Keep playback deterministic: happy-dom does not decode media.
    Object.assign(video, { play: () => Promise.resolve() });
    await act(async () => {
      handle.current?.startPlayback();
    });
    // The first candidate errors: the imperative fallback advances the
    // element to the next candidate, and the React error handler receives
    // the same event with the element already reporting that candidate.
    // Neither may wedge the pane on the failure placeholder.
    await act(async () => {
      video.dispatchEvent(new Event("error"));
    });
    expect(video.getAttribute("src")).toBe(fallbackCandidate);
    expect(container.textContent).not.toContain("HTML video preview unavailable");
    // The fallback then loads and the pane becomes ready on it.
    await act(async () => {
      video.dispatchEvent(new Event("loadedmetadata"));
    });
    expect(video.style.display).toBe("block");
    expect(container.textContent).not.toContain("HTML video preview unavailable");
  } finally {
    await act(async () => root.unmount());
  }
});

it("keeps the playback-time overlay in sync through the isolated readout", async () => {
  mocks.prepare.mockReset().mockResolvedValue("http://127.0.0.1:9000/private-a");
  const container = document.createElement("div");
  const root = createRoot(container);
  const handle = createRef<PreviewHandle>();
  const probe = {
    duration: 6,
    width: 320,
    height: 180,
    bitrate: 1000,
    codec: "h264",
    audio_tracks: [],
  };
  try {
    await act(async () =>
      root.render(
        <PreviewPane
          ref={handle}
          filePath="/a.mp4"
          probeData={probe}
          cropAspectRatio=""
          loadingVideo={false}
          startTime={0}
          endTime={6}
          removeAudio={true}
          loopPlayback={false}
        />
      )
    );
    const overlay = () =>
      Array.from(container.querySelectorAll("div")).find((node) =>
        /^\d+\.\ds \/ \d+\.\ds$/.test(node.textContent ?? "")
      );
    expect(overlay()?.textContent).toBe("0.0s / 6.0s");
    await act(async () => {
      handle.current?.seekTo(2);
    });
    expect(overlay()?.textContent).toBe("2.0s / 6.0s");
  } finally {
    await act(async () => root.unmount());
  }
});

it("does not seek back to the scrub point when playback stops mid-clip", async () => {
  mocks.prepare.mockReset().mockResolvedValue("http://127.0.0.1:9000/private-a");
  const container = document.createElement("div");
  const root = createRoot(container);
  const handle = createRef<PreviewHandle>();
  const probe = {
    duration: 6,
    width: 320,
    height: 180,
    bitrate: 1000,
    codec: "h264",
    audio_tracks: [],
  };
  try {
    await act(async () =>
      root.render(
        <PreviewPane
          ref={handle}
          filePath="/a.mp4"
          probeData={probe}
          cropAspectRatio=""
          loadingVideo={false}
          startTime={0}
          endTime={6}
          removeAudio={true}
          loopPlayback={false}
        />
      )
    );
    const video = container.querySelector("video")!;
    expect(video.src).toBe("http://127.0.0.1:9000/private-a");
    // happy-dom does not decode media; drive the element's clock directly so
    // seeks and playback positions behave deterministically.
    let mediaTime = 0;
    const exactSeeks: number[] = [];
    Object.defineProperty(video, "currentTime", {
      get: () => mediaTime,
      set: (value: number) => {
        exactSeeks.push(value);
        mediaTime = value;
      },
      configurable: true,
    });
    Object.defineProperty(video, "readyState", { get: () => 4, configurable: true });
    await act(async () => {
      video.dispatchEvent(new Event("loadedmetadata"));
    });
    // App sends scrub focus through the imperative handle.
    await act(async () => {
      handle.current?.seekTo(2);
    });
    expect(mediaTime).toBe(2);
    let seeking = true;
    const fastSeek = vi.fn((value: number) => {
      mediaTime = Math.floor(value);
      seeking = true;
    });
    Object.defineProperty(video, "seeking", { get: () => seeking, configurable: true });
    Object.defineProperty(video, "fastSeek", { value: fastSeek, configurable: true });

    // Drag moves and releases share one slot even across several gestures.
    await act(async () => {
      handle.current?.seekTo(3.5, true);
      handle.current?.seekTo(4.5, true);
    });
    expect(mediaTime).toBe(2);
    expect(fastSeek).not.toHaveBeenCalled();
    seeking = false;
    await act(async () => video.dispatchEvent(new Event("seeked")));
    expect(fastSeek).toHaveBeenCalledExactlyOnceWith(4.5);
    expect(mediaTime).toBe(4);

    await act(async () => {
      handle.current?.seekTo(4.5);
      handle.current?.seekTo(5, true);
      handle.current?.seekTo(5.5);
      handle.current?.seekTo(2.25, true);
      handle.current?.seekTo(2.25);
    });
    expect(mediaTime).toBe(4);
    seeking = false;
    await act(async () => video.dispatchEvent(new Event("seeked")));
    expect(mediaTime).toBe(2.25);
    expect(fastSeek).toHaveBeenCalledTimes(1);
    fastSeek.mockImplementationOnce((value) => {
      mediaTime = value;
      seeking = true;
    });
    await act(async () => {
      handle.current?.seekTo(3.75, true);
      handle.current?.seekTo(3.75);
    });
    expect(exactSeeks).toEqual([2, 2.25]);
    seeking = false;
    await act(async () => video.dispatchEvent(new Event("seeked")));
    expect(exactSeeks).toEqual([2, 2.25, 3.75]);
    await act(async () => {
      handle.current?.startPlayback();
    });
    // Playback advances past the scrub point, then the user stops.
    mediaTime = 4.5;
    await act(async () => {
      handle.current?.stopPlayback();
    });
    // The paused element must stay on the frame it stopped on, not jump
    // back to the 2s point playback started from.
    expect(mediaTime).toBe(4.5);
    expect(handle.current?.getCurrentTime()).toBe(4.5);
  } finally {
    await act(async () => root.unmount());
  }
});

it("enters the playing state from the element's playing event when play() never settles", async () => {
  mocks.prepare.mockReset().mockResolvedValue("http://127.0.0.1:9000/private-a");
  const container = document.createElement("div");
  const root = createRoot(container);
  const handle = createRef<PreviewHandle>();
  const probe = {
    duration: 6,
    width: 320,
    height: 180,
    bitrate: 1000,
    codec: "h264",
    audio_tracks: [],
  };
  try {
    await act(async () =>
      root.render(
        <PreviewPane
          ref={handle}
          filePath="/a.mp4"
          probeData={probe}
          cropAspectRatio=""
          loadingVideo={false}
          startTime={0}
          endTime={6}
          removeAudio={true}
          loopPlayback={false}
        />
      )
    );
    const video = container.querySelector("video");
    expect(video?.src).toBe("http://127.0.0.1:9000/private-a");
    // WebKitGTK can leave the play() promise pending while the element is
    // already playing; keep it pending so only the "playing" event can
    // mark the start.
    Object.assign(video!, { play: () => new Promise(() => {}) });
    await act(async () => {
      video?.dispatchEvent(new Event("loadedmetadata"));
    });
    await act(async () => {
      handle.current?.startPlayback();
    });
    expect(container.querySelector('button[aria-label="Stop playback"]')).toBeNull();
    await act(async () => {
      video?.dispatchEvent(new Event("playing"));
    });
    const stopButton = container.querySelector('button[aria-label="Stop playback"]');
    expect(stopButton).not.toBeNull();
    await act(async () => {
      stopButton?.dispatchEvent(new MouseEvent("click", { bubbles: true }));
    });
    expect(container.querySelector('button[aria-label="Play trim segment"]')).not.toBeNull();
  } finally {
    await act(async () => root.unmount());
  }
});

it("enters the playing state from the element's own state when play() never settles and no start event fires", async () => {
  mocks.prepare.mockReset().mockResolvedValue("http://127.0.0.1:9000/private-a");
  const container = document.createElement("div");
  const root = createRoot(container);
  const handle = createRef<PreviewHandle>();
  const probe = {
    duration: 6,
    width: 320,
    height: 180,
    bitrate: 1000,
    codec: "h264",
    audio_tracks: [],
  };
  try {
    await act(async () =>
      root.render(
        <PreviewPane
          ref={handle}
          filePath="/a.mp4"
          probeData={probe}
          cropAspectRatio=""
          loadingVideo={false}
          startTime={0}
          endTime={6}
          removeAudio={true}
          loopPlayback={false}
        />
      )
    );
    const video = container.querySelector("video")!;
    expect(video.src).toBe("http://127.0.0.1:9000/private-a");
    // Engine model matching the user's WebKitGTK build on the loopback
    // source: play() returns a promise that never settles and neither the
    // "play" nor the "playing" event is ever delivered, yet the element
    // itself is playing — its paused state reads false. Only a start
    // detection grounded in the element's own observable state can enter
    // the playing state here.
    let enginePaused = true;
    Object.defineProperty(video, "paused", {
      get: () => enginePaused,
      configurable: true,
    });
    Object.defineProperty(video, "ended", { get: () => false, configurable: true });
    const play = vi.fn(() => new Promise<void>(() => {}));
    const pause = vi.fn(() => {
      enginePaused = true;
    });
    Object.assign(video, { play, pause });
    await act(async () => {
      video.dispatchEvent(new Event("loadedmetadata"));
    });
    await act(async () => {
      handle.current?.startPlayback();
    });
    expect(play).toHaveBeenCalledTimes(1);
    expect(container.querySelector('button[aria-label="Stop playback"]')).toBeNull();
    // The element starts presenting frames; no start event is dispatched
    // and the play() promise stays pending. The bounded start watch reads
    // the element's own state and marks the start.
    enginePaused = false;
    await act(async () => {
      await new Promise((resolve) => setTimeout(resolve, 300));
    });
    const stopButton = container.querySelector('button[aria-label="Stop playback"]');
    expect(stopButton).not.toBeNull();
    expect(handle.current?.isPlaying()).toBe(true);
    // A queued pause from an earlier load must not stop a new playback.
    await act(async () => {
      video.dispatchEvent(new Event("pause"));
    });
    expect(handle.current?.isPlaying()).toBe(true);
    // A second press on the toggle must stop playback, not restart the
    // segment from its start.
    await act(async () => {
      stopButton?.dispatchEvent(new MouseEvent("click", { bubbles: true }));
    });
    expect(pause).toHaveBeenCalledTimes(1);
    expect(play).toHaveBeenCalledTimes(1);
    expect(handle.current?.isPlaying()).toBe(false);
    expect(container.querySelector('button[aria-label="Play trim segment"]')).not.toBeNull();
  } finally {
    await act(async () => root.unmount());
  }
});
