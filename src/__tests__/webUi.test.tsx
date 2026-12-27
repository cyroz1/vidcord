// @vitest-environment happy-dom

import { act, useState, type MutableRefObject } from "react";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { createRoot, type Root } from "react-dom/client";
import { mockIntersectionObserverAsVisible } from "./webTestUtils";

vi.mock("../web/DesktopUpgrade", () => ({
  default: ({ children }: { children?: unknown }) => children,
}));

import WebApp from "../web/WebApp";
import WebTrimTimeline from "../web/WebTrimTimeline";

let root: Root;
let container: HTMLDivElement;
let storageValues: Map<string, string>;

(globalThis as { IS_REACT_ACT_ENVIRONMENT?: boolean }).IS_REACT_ACT_ENVIRONMENT = true;

function createVideoRef(currentTime = 20): MutableRefObject<HTMLVideoElement | null> {
  const video = document.createElement("video");
  Object.defineProperty(video, "currentTime", {
    configurable: true,
    value: currentTime,
    writable: true,
  });
  return { current: video };
}

beforeEach(() => {
  mockIntersectionObserverAsVisible();
  storageValues = new Map();
  Object.defineProperty(window, "localStorage", {
    configurable: true,
    value: {
      getItem: (key: string) => storageValues.get(key) ?? null,
      setItem: (key: string, value: string) => storageValues.set(key, value),
      removeItem: (key: string) => storageValues.delete(key),
      clear: () => storageValues.clear(),
    },
  });
  container = document.createElement("div");
  document.body.appendChild(container);
  root = createRoot(container);
});

afterEach(() => {
  act(() => root.unmount());
  container.remove();
  storageValues.clear();
  vi.unstubAllGlobals();
});

async function renderWebApp(): Promise<void> {
  await act(async () => {
    root.render(<WebApp />);
    await import("../web/WebEditor");
  });
}

describe("browser UI", () => {
  it("locks trim history during exports and supports the advertised shortcuts", async () => {
    const videoRef = createVideoRef();
    function TimelineHarness({ disabled = false }: { disabled?: boolean }) {
      const [range, setRange] = useState({ start: 10, end: 50 });
      return (
        <WebTrimTimeline
          keysReady
          frameRate={30}
          onSnapshot={vi.fn()}
          onTogglePlayback={vi.fn()}
          duration={60}
          startTime={range.start}
          endTime={range.end}
          videoRef={videoRef}
          disabled={disabled}
          editableTimes
          losslessTrim={false}
          losslessInfoLoading={false}
          losslessInfoError={null}
          historyKey="clip"
          loopPlayback={false}
          onLoopPlaybackChange={vi.fn()}
          onRangeChange={(start, end) => setRange({ start, end })}
          onSeek={vi.fn()}
        />
      );
    }
    await act(async () => root.render(<TimelineHarness />));
    const timeline = container.querySelector(".web-timeline")!;
    await act(async () =>
      timeline.dispatchEvent(new KeyboardEvent("keydown", { key: "i", bubbles: true }))
    );
    expect(container.querySelector<HTMLInputElement>('input[aria-label="Trim start"]')?.value).toBe(
      "20"
    );
    expect(
      container.querySelector<HTMLButtonElement>('button[aria-label="Undo trim"]')?.disabled
    ).toBe(false);
    await act(async () => root.render(<TimelineHarness disabled />));
    expect(
      container.querySelector<HTMLButtonElement>('button[aria-label="Undo trim"]')?.disabled
    ).toBe(true);
    await act(async () =>
      timeline.dispatchEvent(
        new KeyboardEvent("keydown", { key: "z", ctrlKey: true, bubbles: true })
      )
    );
    expect(container.querySelector<HTMLInputElement>('input[aria-label="Trim start"]')?.value).toBe(
      "20"
    );
    await act(async () => root.render(<TimelineHarness />));
    await act(async () =>
      timeline.dispatchEvent(
        new KeyboardEvent("keydown", { key: "z", ctrlKey: true, bubbles: true })
      )
    );
    expect(container.querySelector<HTMLInputElement>('input[aria-label="Trim start"]')?.value).toBe(
      "10"
    );
    await act(async () =>
      timeline.dispatchEvent(
        new KeyboardEvent("keydown", { key: "z", ctrlKey: true, shiftKey: true, bubbles: true })
      )
    );
    expect(container.querySelector<HTMLInputElement>('input[aria-label="Trim start"]')?.value).toBe(
      "20"
    );
    const track = container.querySelector(".web-trim-dual-wrap")!;
    const normalScroll = new WheelEvent("wheel", { deltaY: 10, cancelable: true });
    await act(async () => track.dispatchEvent(normalScroll));
    expect(normalScroll.defaultPrevented).toBe(false);
    const zoom = new WheelEvent("wheel", { deltaY: -10, ctrlKey: true, cancelable: true });
    // happy-dom's WheelEvent currently omits the MouseEvent modifier fields.
    Object.defineProperty(zoom, "ctrlKey", { value: true });
    await act(async () => track.dispatchEvent(zoom));
    expect(zoom.defaultPrevented).toBe(true);
  });
  it("renders the shared GIF targets when GIF mode is selected", async () => {
    await renderWebApp();

    const gifButton = Array.from(container.querySelectorAll("button")).find(
      (button) => button.textContent?.trim() === "GIF"
    );
    expect(gifButton).toBeDefined();

    await act(async () => {
      gifButton?.click();
    });

    const targetSelect = Array.from(
      container.querySelectorAll<HTMLSelectElement>(".web-gif-grid select")
    ).find(
      (select) =>
        select.closest("label")?.querySelector("span")?.textContent?.trim() === "Target size"
    );
    expect(Array.from(targetSelect?.options ?? [], (option) => option.textContent)).toEqual([
      "5 MB",
      "10 MB",
      "20 MB",
    ]);
  });

  it("provides an accessible compact mobile navigation", async () => {
    await renderWebApp();

    const menu = container.querySelector<HTMLDetailsElement>(".web-mobile-navigation");
    const menuButton = container.querySelector<HTMLElement>(
      'summary[aria-label="Open navigation"]'
    );
    const mobileNav = container.querySelector<HTMLElement>(".web-mobile-nav");
    expect(menu).not.toBeNull();
    expect(menuButton).not.toBeNull();
    expect(menu?.open).toBe(false);

    await act(async () => {
      menuButton?.click();
    });
    expect(menu?.open).toBe(true);
    expect(mobileNav?.parentElement).toBe(menu);

    const webDemoLink = mobileNav?.querySelector<HTMLAnchorElement>('a[href="#web-editor"]');
    await act(async () => {
      webDemoLink?.click();
    });
    expect(menu?.open).toBe(false);

    await act(async () => {
      menuButton?.click();
    });
    expect(menu?.open).toBe(true);

    await act(async () => {
      menuButton?.click();
    });
    expect(menu?.open).toBe(false);
  });

  it("keeps the full Lossless Trim label available to assistive technology", async () => {
    await renderWebApp();

    const losslessTab = container.querySelector<HTMLButtonElement>(
      ".web-mode-tabs button:nth-child(3)"
    );
    expect(losslessTab?.textContent?.trim()).toBe("Lossless TrimLossless");
    expect(losslessTab?.querySelector(".web-mode-tab-full")?.textContent).toBe("Lossless Trim");
    expect(losslessTab?.querySelector(".web-mode-tab-compact")?.textContent).toBe("Lossless");
  });

  it("exposes browser timeline snap and zoom controls", async () => {
    const onRangeChange = vi.fn();
    const onSeek = vi.fn();
    const videoRef = createVideoRef();

    await act(async () => {
      root.render(
        <WebTrimTimeline
          keysReady
          frameRate={30}
          onSnapshot={vi.fn()}
          onTogglePlayback={vi.fn()}
          duration={60}
          startTime={10}
          endTime={50}
          videoRef={videoRef}
          editableTimes
          losslessTrim={false}
          losslessInfoLoading={false}
          losslessInfoError={null}
          historyKey="clip"
          loopPlayback={false}
          onLoopPlaybackChange={vi.fn()}
          onRangeChange={onRangeChange}
          onSeek={onSeek}
        />
      );
    });

    const moreButton = container.querySelector<HTMLButtonElement>(
      'button[aria-label="More trim options"]'
    );
    expect(moreButton).not.toBeNull();

    await act(async () => {
      moreButton?.click();
    });

    expect(
      container.querySelector('[role=group][aria-label="Timeline snap interval"]')
    ).not.toBeNull();
    const zoomIn = container.querySelector<HTMLButtonElement>(
      'button[aria-label="Zoom timeline in"]'
    );
    expect(zoomIn).not.toBeNull();

    await act(async () => {
      zoomIn?.click();
    });

    expect(
      container.querySelector('button[aria-label="Reset timeline zoom to 1x"]')?.textContent
    ).toBe("1.3x");
  });

  it("does not advertise desktop-only keyboard shortcuts in the browser timeline", async () => {
    const videoRef = createVideoRef();
    await act(async () => {
      root.render(
        <WebTrimTimeline
          keysReady
          frameRate={30}
          onSnapshot={vi.fn()}
          onTogglePlayback={vi.fn()}
          duration={60}
          startTime={10}
          endTime={50}
          videoRef={videoRef}
          editableTimes={false}
          losslessTrim={false}
          losslessInfoLoading={false}
          losslessInfoError={null}
          historyKey="clip-shortcuts"
          loopPlayback={false}
          onLoopPlaybackChange={vi.fn()}
          onRangeChange={vi.fn()}
          onSeek={vi.fn()}
        />
      );
    });

    const labeledButtons = container.querySelectorAll<HTMLButtonElement>(
      "button.web-trim-labeled-btn"
    );
    expect(labeledButtons[0]?.title).toBe("Set in point to playhead");
    expect(labeledButtons[1]?.title).toBe("Set out point to playhead");
    expect(
      container.querySelector<HTMLButtonElement>('button[aria-label="Undo trim"]')?.title
    ).toBe("Undo trim");
    expect(
      container.querySelector<HTMLButtonElement>('button[aria-label="Redo trim"]')?.title
    ).toBe("Redo trim");
  });

  it("coalesces pointer moves and commits the release position before the next frame", async () => {
    const onSeek = vi.fn();
    const videoRef = createVideoRef();
    await act(async () => {
      root.render(
        <WebTrimTimeline
          keysReady
          frameRate={30}
          onSnapshot={vi.fn()}
          onTogglePlayback={vi.fn()}
          duration={60}
          startTime={0}
          endTime={60}
          videoRef={videoRef}
          editableTimes
          losslessTrim={false}
          losslessInfoLoading={false}
          losslessInfoError={null}
          historyKey="drag"
          loopPlayback={false}
          onLoopPlaybackChange={vi.fn()}
          onRangeChange={vi.fn()}
          onSeek={onSeek}
        />
      );
    });
    const handle = container.querySelector<HTMLElement>(".web-trim-playhead")!;
    Object.assign(handle, { hasPointerCapture: () => true, releasePointerCapture: vi.fn() });
    const track = handle.parentElement!.parentElement!;
    const bounds = vi
      .spyOn(track, "getBoundingClientRect")
      .mockReturnValue(new DOMRect(0, 0, 60, 10));
    const frames = vi.spyOn(window, "requestAnimationFrame").mockReturnValue(42);
    const cancel = vi.spyOn(window, "cancelAnimationFrame");
    const send = (type: string, clientX: number) =>
      handle.dispatchEvent(new PointerEvent(type, { bubbles: true, clientX, pointerId: 1 }));
    try {
      send("pointermove", 10);
      send("pointermove", 20);
      expect(bounds).not.toHaveBeenCalled();
      expect(frames).toHaveBeenCalledTimes(1);
      frames.mock.calls[0][0](0);
      expect(onSeek).toHaveBeenCalledWith(20);
      send("pointermove", 30);
      send("pointerup", 45);
      expect(cancel).toHaveBeenCalledWith(42);
      expect(onSeek).toHaveBeenLastCalledWith(45);
      expect(onSeek).toHaveBeenCalledTimes(2);
    } finally {
      frames.mockRestore();
      cancel.mockRestore();
    }
  });

  it("updates the playhead and point controls from media events", async () => {
    const videoRef = createVideoRef();
    await act(async () => {
      root.render(
        <WebTrimTimeline
          keysReady
          frameRate={30}
          onSnapshot={vi.fn()}
          onTogglePlayback={vi.fn()}
          duration={60}
          startTime={10}
          endTime={50}
          videoRef={videoRef}
          editableTimes
          losslessTrim={false}
          losslessInfoLoading={false}
          losslessInfoError={null}
          historyKey="playback-clock"
          loopPlayback={false}
          onLoopPlaybackChange={vi.fn()}
          onRangeChange={vi.fn()}
          onSeek={vi.fn()}
        />
      );
    });

    const playhead = container.querySelector<HTMLElement>(".web-trim-playhead-position")!;
    const initialTransform = playhead.style.transform;
    videoRef.current!.currentTime = 49.95;
    await act(async () => videoRef.current!.dispatchEvent(new Event("timeupdate")));

    expect(playhead.style.transform).not.toBe(initialTransform);
    expect(
      container.querySelector<HTMLButtonElement>('button[title="Set in point to playhead"]')
        ?.disabled
    ).toBe(true);
  });
});
