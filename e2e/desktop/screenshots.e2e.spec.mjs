import assert from "node:assert/strict";
import { mkdirSync, statSync } from "node:fs";
import path from "node:path";
import { assertPngOutput } from "../../scripts/e2e/media.mjs";
import { clickMode, dropFiles, selectedMode } from "./app.e2e.spec.mjs";

const sampleA = process.env.VIDCORD_E2E_SAMPLE_A;
const sampleB = process.env.VIDCORD_E2E_SAMPLE_B;
const artifactsDirectory = process.env.VIDCORD_E2E_ARTIFACTS;

// Mode tab labels from the workflow-mode-selector in src/App.tsx, with the
// screenshot filename each one produces in the artifacts directory.
const singleFileModes = [
  { name: "Compress", file: "mode-compress.png" },
  {
    name: "Advanced",
    file: "mode-advanced.png",
    readySelector: 'button[aria-label$="open audio settings"]',
  },
  { name: "Lossless Trim", file: "mode-lossless-trim.png" },
  { name: "GIF", file: "mode-gif.png", readySelector: ".gif-format-label select" },
];

// This scenario only runs when the desktop runner is invoked with
// VIDCORD_E2E_SCREENSHOTS_ONLY=1 (the mode-screenshots step in e2e.yml). It
// captures one full-window screenshot per export mode with the generated
// sample video loaded, purely as review evidence: a capture failure is
// reported per mode and fails this scenario without affecting the pass/fail
// scenarios in app.e2e.spec.mjs, which run in a separate invocation.
describe("vidcord desktop mode screenshots", function () {
  it("captures screenshots of every mode", async function () {
    this.timeout(12 * 60 * 1000);
    assert.ok(sampleA, "sample video fixture was not configured");
    assert.ok(sampleB, "second sample video fixture was not configured");
    assert.ok(artifactsDirectory, "artifacts directory was not configured");
    mkdirSync(artifactsDirectory, { recursive: true });

    // The E2E build always reports a newer release. Dismiss its expected
    // modal before interacting with the app, like the workflow scenario does.
    const dismissUpdate = await browser.$('button[aria-label="Dismiss update"]');
    await dismissUpdate.waitForDisplayed({ timeout: 60_000 });
    await dismissUpdate.click();
    await browser.waitUntil(async () => !(await dismissUpdate.isDisplayed()), {
      timeout: 10_000,
      timeoutMsg: "The deterministic update modal did not close",
    });

    await dropFiles([sampleA]);
    await browser.$(".loaded-file-card").waitForDisplayed({ timeout: 60_000 });
    await browser.waitUntil(async () => await browser.$(".compress-btn").isEnabled(), {
      timeout: 60_000,
      timeoutMsg: "The imported sample video did not finish probing",
    });
    assert.match(await browser.$(".loaded-file-card").getText(), /sample-a\.mp4/);

    // Wait until the preview has actually decoded a frame instead of showing
    // the empty state, then park it on a colorful test-pattern frame.
    await browser.waitUntil(
      () =>
        browser.execute(
          () => (document.querySelector(".preview-pane video")?.readyState ?? 0) >= 2
        ),
      { timeout: 30_000, timeoutMsg: "The preview did not decode a frame" }
    );
    await browser.execute(() => {
      const video = document.querySelector(".preview-pane video");
      if (video) {
        video.pause();
        video.currentTime = 1;
      }
    });
    await browser.waitUntil(
      () =>
        browser.execute(() => {
          const video = document.querySelector(".preview-pane video");
          return Boolean(video) && !video.seeking && video.readyState >= 2;
        }),
      { timeout: 10_000, timeoutMsg: "The preview did not settle on the parked frame" }
    );
    console.log("Desktop screenshots: sample loaded with a decoded preview frame");

    // Capture each mode independently so one failure cannot hide the rest;
    // the collected failures are asserted once at the end.
    const failures = [];
    const capture = async (name, file, readySelector) => {
      try {
        if (readySelector) {
          await browser.$(readySelector).waitForDisplayed({ timeout: 10_000 });
        }
        await waitForWindowSettled();
        const target = path.join(artifactsDirectory, file);
        await browser.saveScreenshot(target);
        assertPngOutput(target);
        console.log(`Desktop screenshots: captured ${file} (${statSync(target).size} bytes)`);
      } catch (error) {
        failures.push(`${name}: ${error.message}`);
        console.error(`Desktop screenshots: failed to capture ${name}:`, error);
      }
    };

    for (const mode of singleFileModes) {
      try {
        await clickMode(mode.name);
        assert.equal(await selectedMode(), mode.name);
      } catch (error) {
        failures.push(`${mode.name}: ${error.message}`);
        console.error(`Desktop screenshots: could not switch to ${mode.name}:`, error);
        continue;
      }
      await capture(mode.name, mode.file, mode.readySelector);
    }

    // The Batch tab stays disabled until more than one file is queued, so
    // drop both sample clips; the import routes multi-file selections to the
    // batch queue regardless of the currently loaded file.
    try {
      await dropFiles([sampleA, sampleB]);
      await browser.$(".batch-queue").waitForDisplayed({ timeout: 60_000 });
      await browser.waitUntil(
        async () =>
          await browser.$('button[aria-label="Clear all videos from the queue"]').isEnabled(),
        { timeout: 120_000, timeoutMsg: "The batch queue did not finish probing" }
      );
      assert.equal(await selectedMode(), "Batch");
      await capture("Batch", "mode-batch.png");
    } catch (error) {
      failures.push(`Batch: ${error.message}`);
      console.error("Desktop screenshots: failed to capture Batch:", error);
    }

    assert.deepEqual(failures, [], `Mode screenshot failures:\n${failures.join("\n")}`);
  });
});

// Mode switches resize the native window to fit the new controls. Wait for
// the viewport to stop changing (the same settle pattern the workflow
// scenario uses for its baseline) so screenshots are not taken mid-resize.
async function waitForWindowSettled() {
  let lastSize = "";
  let stableSince = 0;
  await browser.waitUntil(
    async () => {
      const size = await browser.execute(() => `${window.innerWidth}x${window.innerHeight}`);
      if (size !== lastSize) {
        lastSize = size;
        stableSince = Date.now();
      }
      return Date.now() - stableSince >= 1000;
    },
    { timeout: 20_000, interval: 100, timeoutMsg: "The window size did not settle" }
  );
}
