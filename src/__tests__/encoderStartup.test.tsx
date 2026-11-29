// @vitest-environment happy-dom
import { act } from "react";
import { createRoot } from "react-dom/client";
import { expect, it, vi } from "vitest";
import { useEncoders } from "../hooks/useEncoders";

const detectEncoders = vi.hoisted(() => vi.fn());
vi.mock("../ipc", () => ({ detectEncoders }));

(globalThis as { IS_REACT_ACT_ENVIRONMENT?: boolean }).IS_REACT_ACT_ENVIRONMENT = true;

it("waits for a quiet startup window and refreshes only once across later imports", async () => {
  vi.useFakeTimers();
  vi.stubGlobal("requestIdleCallback", undefined);
  detectEncoders.mockResolvedValue([{ name: "libx264", label: "CPU (libx264)" }]);
  const root = createRoot(document.createElement("div"));
  const ignore = () => {};
  function Harness({ busy }: { busy: boolean }) {
    useEncoders({
      settingsLoaded: true,
      startupBusy: busy,
      savedEncoderLabel: undefined,
      savedEncoderIndex: 0,
      cachedEncoders: null,
      onEncodersDetected: ignore,
      onFfmpegMissing: ignore,
    });
    return null;
  }

  const render = (busy: boolean) => act(async () => root.render(<Harness busy={busy} />));
  const settle = () => act(async () => void (await vi.advanceTimersByTimeAsync(3_000)));

  try {
    await render(false);
    await render(true);
    await settle();
    expect(detectEncoders).toHaveBeenCalledTimes(0);
    await render(false);
    await settle();
    expect(detectEncoders).toHaveBeenCalledTimes(1);
    await render(true);
    await render(false);
    await settle();
    expect(detectEncoders).toHaveBeenCalledTimes(1);
  } finally {
    await act(async () => root.unmount());
    vi.unstubAllGlobals();
    vi.useRealTimers();
  }
});
