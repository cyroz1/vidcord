// @vitest-environment happy-dom
import { act, useRef } from "react";
import { createRoot } from "react-dom/client";
import { expect, it, vi } from "vitest";
import { useDesktopWindowSizing } from "../hooks/useDesktopWindowSizing";

const native = vi.hoisted(() => ({
  innerSize: vi.fn(async () => ({ width: 800, height: 600 })),
  windowGeometry: vi.fn(
    async (): Promise<{
      outer: { width: number; height: number } | null;
      position: null;
      monitor: null;
    }> => ({
      outer: { width: 800, height: 600 },
      position: null,
      monitor: null,
    })
  ),
  onMoved: vi.fn(async (_callback: () => void) => vi.fn()),
  onScaleChanged: vi.fn(async () => vi.fn()),
  setSize: vi.fn(async () => undefined),
}));
vi.mock("@tauri-apps/api/window", () => ({
  getCurrentWindow: () => native,
}));
vi.mock("../ipc", () => ({ isTauriRuntime: () => true, windowGeometry: native.windowGeometry }));

function App() {
  const ref = useRef<HTMLDivElement>(null);
  useDesktopWindowSizing(ref);
  return <div ref={ref} />;
}

it("fits once after a move burst and only requests inner size as a fallback", async () => {
  vi.stubGlobal("IS_REACT_ACT_ENVIRONMENT", true);
  vi.useFakeTimers();
  const root = createRoot(document.createElement("div"));
  try {
    await act(async () => root.render(<App />));
    await vi.advanceTimersByTimeAsync(200);
    const move = native.onMoved.mock.calls[0][0];
    expect(native.windowGeometry).toHaveBeenCalled();
    expect(native.innerSize).not.toHaveBeenCalled();
    native.windowGeometry.mockClear();
    for (let i = 0; i < 20; i++) {
      move();
      await vi.advanceTimersByTimeAsync(16);
    }
    expect(native.windowGeometry).not.toHaveBeenCalled();
    native.windowGeometry.mockResolvedValueOnce({ outer: null, monitor: null, position: null });
    await vi.advanceTimersByTimeAsync(200);
    expect(native.windowGeometry).toHaveBeenCalledTimes(1);
    expect(native.innerSize).toHaveBeenCalledTimes(1);
  } finally {
    act(() => root.unmount());
    vi.useRealTimers();
    vi.unstubAllGlobals();
  }
});
