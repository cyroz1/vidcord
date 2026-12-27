// @vitest-environment happy-dom
import { act, useRef } from "react";
import { createRoot } from "react-dom/client";
import { expect, it, vi } from "vitest";
import { useDesktopWindowSizing } from "../hooks/useDesktopWindowSizing";

const native = vi.hoisted(() => ({
  innerSize: vi.fn(async () => ({ width: 800, height: 600 })),
  outerSize: vi.fn(async () => ({ width: 800, height: 600 })),
  outerPosition: vi.fn(async () => null),
  onMoved: vi.fn(async (_callback: () => void) => vi.fn()),
  onScaleChanged: vi.fn(async () => vi.fn()),
  setSize: vi.fn(async () => undefined),
}));
vi.mock("@tauri-apps/api/window", () => ({
  getCurrentWindow: () => native,
  currentMonitor: async () => null,
}));
vi.mock("../ipc", () => ({ isTauriRuntime: () => true }));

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
    expect(native.outerSize).toHaveBeenCalled();
    expect(native.innerSize).not.toHaveBeenCalled();
    native.outerSize.mockClear();
    for (let i = 0; i < 20; i++) {
      move();
      await vi.advanceTimersByTimeAsync(16);
    }
    expect(native.outerSize).not.toHaveBeenCalled();
    native.outerSize.mockRejectedValueOnce(new Error("unavailable"));
    await vi.advanceTimersByTimeAsync(200);
    expect(native.outerSize).toHaveBeenCalledTimes(1);
    expect(native.innerSize).toHaveBeenCalledTimes(1);
  } finally {
    act(() => root.unmount());
    vi.useRealTimers();
    vi.unstubAllGlobals();
  }
});
