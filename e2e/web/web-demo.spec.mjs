import { test, expect } from "@playwright/test";
import { execFileSync } from "node:child_process";
import { mkdirSync, readFileSync } from "node:fs";
import path from "node:path";
import {
  assertGifOutput,
  assertLosslessOutput,
  assertPngOutput,
  assertVideoOutput,
} from "../../scripts/e2e/media.mjs";

const root = process.env.VIDCORD_E2E_ROOT;
const sampleA = process.env.VIDCORD_E2E_SAMPLE_A;
const sampleB = process.env.VIDCORD_E2E_SAMPLE_B;
const outputDirectory = process.env.VIDCORD_E2E_OUTPUTS;
const artifactsDirectory = process.env.VIDCORD_E2E_ARTIFACTS;

test("browser demo controls, all export modes, batch, and real output files", async ({ page }) => {
  test.setTimeout(12 * 60 * 1000);
  expect(root).toBeTruthy();
  expect(sampleA).toBeTruthy();
  expect(sampleB).toBeTruthy();
  mkdirSync(outputDirectory, { recursive: true });
  mkdirSync(artifactsDirectory, { recursive: true });

  page.setDefaultTimeout(20_000);
  const pageErrors = [];
  const consoleErrors = [];
  page.on("pageerror", (error) => pageErrors.push(error.message));
  page.on("console", (message) => {
    if (message.type() === "error") consoleErrors.push(message.text());
  });
  await page.route(/https:\/\/(api\.github\.com|img\.shields\.io)\/.*/, (route) => route.abort());
  await page.goto("/");
  await expect(page).toHaveTitle(/vidcord/i);
  await expect(page.getByRole("heading", { name: /^vidcord/ })).toBeVisible();
  await page.getByRole("link", { name: "Web Demo", exact: true }).click();
  await expect(page).toHaveURL(/#web-editor$/);
  await expect(
    page.getByRole("heading", { name: "Compress a file quickly in your browser." })
  ).toBeVisible();

  const input = page.locator('input[type="file"]');
  await input.setInputFiles(sampleA);
  await expect(
    page.getByRole("button", { name: "Change selected video, sample-a.mp4" })
  ).toBeVisible();
  await expect
    .poll(() => page.locator("video").evaluate((video) => video.readyState))
    .toBeGreaterThanOrEqual(1);
  await expect(page.locator(".web-preview-time-overlay")).toContainText("6.0s");

  // Exercise the preview and snapshot actions against a real decoded frame.
  const playButton = page.getByRole("button", { name: "Play trim segment" });
  const previewFrame = page.locator(".web-preview-frame");
  await previewFrame.scrollIntoViewIfNeeded();
  await previewFrame.hover({ position: { x: 24, y: 24 } });
  await playButton.click();
  await expect(page.getByRole("button", { name: "Stop preview" })).toBeVisible();
  await page.getByRole("button", { name: "Stop preview" }).click();
  const snapshotDownloadPromise = page.waitForEvent("download");
  await page.getByRole("button", { name: "Download a PNG snapshot of the current frame" }).click();
  const snapshotDownload = await snapshotDownloadPromise;
  const snapshotPath = path.join(outputDirectory, "browser-snapshot.png");
  await snapshotDownload.saveAs(snapshotPath);
  assertPngOutput(snapshotPath);

  // Standard Compress controls, including reversible audio toggles.
  await page.getByLabel("Discord target").selectOption({ index: 1 });
  await page.getByLabel("Crop").first().selectOption({ index: 1 });
  await page.getByLabel("FPS").first().selectOption("off");
  const mute = page.getByRole("button", { name: "Mute audio" });
  await mute.click();
  await expect(page.getByRole("button", { name: "Unmute audio" })).toHaveAttribute(
    "aria-pressed",
    "true"
  );
  await page.getByRole("button", { name: "Unmute audio" }).click();
  const normalize = page.getByRole("button", { name: "Peak-normalize audio to 0 dB" });
  await normalize.click();
  await expect(normalize).toHaveAttribute("aria-pressed", "true");
  await normalize.click();
  const compressPath = path.join(outputDirectory, "browser-compress.mp4");
  await exportAndSave(page, compressPath, { pageErrors, consoleErrors });
  const compressed = assertVideoOutput(compressPath, { minDuration: 5, maxDuration: 7 });
  expect(compressed.video.codec_name).toBe("h264");
  expect(compressed.audio?.codec_name).toBe("aac");

  // Advanced settings and the timeline history/precision controls.
  await page.getByRole("button", { name: "Advanced", exact: true }).click();
  await page.getByLabel("Size (MB)").fill("0.5");
  await page.getByLabel("Resolution").selectOption("480p");
  await page.getByLabel("Crop").selectOption({ index: 1 });
  await page.getByLabel("FPS").fill("24");
  await page.getByLabel("FPS").press("Tab");
  await page.getByLabel("Trim start time").fill("1");
  await page.getByLabel("Trim start time").press("Enter");
  await page.getByLabel("Trim end time").fill("4");
  await page.getByLabel("Trim end time").press("Enter");
  await expect(page.getByRole("button", { name: "Undo trim" })).toBeEnabled();
  await page.getByRole("button", { name: "Undo trim" }).click();
  await expect(page.getByRole("button", { name: "Redo trim" })).toBeEnabled();
  await page.getByRole("button", { name: "Redo trim" }).click();

  const seekTimeline = page.getByRole("button", { name: "Seek video timeline" });
  const timelineBounds = await seekTimeline.boundingBox();
  expect(timelineBounds).not.toBeNull();
  const startHandle = page.getByRole("slider", { name: "Trim start" });
  const endHandle = page.getByRole("slider", { name: "Trim end" });
  await seekTimeline.click({
    position: { x: timelineBounds.width * 0.55, y: timelineBounds.height / 2 },
  });
  await page.getByRole("button", { name: "In", exact: true }).click();
  await expect.poll(async () => Number(await startHandle.inputValue())).toBeGreaterThan(3);
  await seekTimeline.click({
    position: { x: timelineBounds.width * 0.75, y: timelineBounds.height / 2 },
  });
  await page.getByRole("button", { name: "Out", exact: true }).click();
  await expect.poll(async () => Number(await endHandle.inputValue())).toBeGreaterThan(4);
  await page.getByLabel("Trim start time").fill("1");
  await page.getByLabel("Trim start time").press("Enter");
  await page.getByLabel("Trim end time").fill("4");
  await page.getByLabel("Trim end time").press("Enter");

  const loop = page.getByRole("button", { name: "Loop trim playback" });
  await loop.click();
  await expect(loop).toHaveAttribute("aria-pressed", "true");
  await loop.click();
  await page.getByRole("button", { name: "More trim options" }).click();
  const timelineOptions = page.getByRole("dialog", { name: "More trim options" });
  await expect(timelineOptions).toBeVisible();
  const timeFormat = timelineOptions.getByRole("checkbox", {
    name: "Show hours, minutes and seconds",
  });
  await timeFormat.check();
  await expect(timeFormat).toBeChecked();
  await timeFormat.uncheck();
  const sound = timelineOptions.getByRole("checkbox", { name: "Play preview audio" });
  await sound.uncheck();
  await expect(page.locator(".web-preview-frame video")).toHaveJSProperty("muted", true);
  await sound.check();
  await expect(page.locator(".web-preview-frame video")).toHaveJSProperty("muted", false);
  await timelineOptions.getByRole("button", { name: "0.5 s" }).click();
  await page.getByRole("button", { name: "Zoom timeline in" }).click();
  await page.getByRole("button", { name: "Zoom timeline in" }).click();
  await page.getByRole("button", { name: "Zoom timeline out" }).click();
  await page.getByRole("button", { name: "Reset timeline zoom to 1x" }).click();
  await expect(timelineOptions).toBeVisible();
  await timelineOptions.getByText("Keyboard shortcuts").click();
  await expect(
    page.getByRole("dialog", { name: "Keyboard shortcuts" }).getByText("Step a frame")
  ).toBeVisible();
  const optionsButton = page.getByRole("button", { name: "More trim options" });
  await page.keyboard.press("Escape");
  await expect(optionsButton).toHaveAttribute("aria-expanded", "false");
  await page.keyboard.press("?");
  await expect(optionsButton).toHaveAttribute("aria-expanded", "true");
  await page.keyboard.press("Escape");
  await expect(optionsButton).toHaveAttribute("aria-expanded", "false");

  const advancedPath = path.join(outputDirectory, "browser-advanced.mp4");
  await exportAndSave(page, advancedPath, { pageErrors, consoleErrors });
  const advanced = assertVideoOutput(advancedPath, { minDuration: 2, maxDuration: 4 });
  expect(advanced.video.codec_name).toBe("h264");
  expect(advanced.audio?.codec_name).toBe("aac");
  expect(advanced.duration).toBeLessThan(compressed.duration);

  // Lossless Trim must preserve the source codec, copy audio, and honor keyframes.
  await page.getByRole("button", { name: "Lossless Trim", exact: true }).click();
  const removeLosslessAudio = page.getByRole("button", { name: "Remove audio tracks" });
  await removeLosslessAudio.click();
  await expect(page.getByRole("button", { name: "Keep audio" })).toHaveAttribute(
    "aria-pressed",
    "true"
  );
  await page.getByRole("button", { name: "Keep audio" }).click();
  const losslessPath = path.join(outputDirectory, "browser-lossless.mp4");
  await exportAndSave(page, losslessPath, { pageErrors, consoleErrors });
  const lossless = assertLosslessOutput(losslessPath, { minDuration: 2, maxDuration: 4.5 });
  expect(lossless.audio?.codec_name).toBe("aac");

  // GIF target, frame-rate, crop selectors, and actual animated output.
  await page.getByRole("button", { name: "GIF", exact: true }).click();
  await expect(page.locator(".web-preview-frame video")).toHaveJSProperty("muted", true);
  await page.getByLabel("Target size").selectOption("5");
  await page.getByLabel("FPS").selectOption("15");
  await page.getByLabel("Crop").selectOption({ index: 0 });
  const gifPath = path.join(outputDirectory, "browser-gif.gif");
  await exportAndSave(page, gifPath, { pageErrors, consoleErrors, timeoutMs: 45_000 });
  assertGifOutput(gifPath, { minDuration: 2, maxDuration: 4 });

  await page.getByLabel("Output format").selectOption("webp");
  const webpPath = path.join(outputDirectory, "browser-animated.webp");
  await exportAndSave(page, webpPath, { pageErrors, consoleErrors, timeoutMs: 45_000 });
  const webpBytes = readFileSync(webpPath);
  expect(webpBytes.toString("ascii", 8, 12)).toBe("WEBP");
  expect(webpBytes.includes("ANIM")).toBe(true);
  expect(webpBytes.includes("ANMF")).toBe(true);

  // Batch queue selection, ordering, removal, import, and exports for both clips.
  await input.setInputFiles([sampleA, sampleB]);
  try {
    await expect(
      page.getByRole("button", { name: "Move sample-a.mp4 down in queue" })
    ).toBeVisible();
  } catch (error) {
    const pageState = await page
      .evaluate(() => {
        const input = document.querySelector('input[type="file"]');
        return {
          url: location.href,
          title: document.title,
          hasWebEditor: Boolean(document.querySelector(".web-editor-column")),
          input: input
            ? {
                value: input.value,
                disabled: input.disabled,
                multiple: input.multiple,
                files: Array.from(input.files ?? [], (file) => ({
                  name: file.name,
                  size: file.size,
                  type: file.type,
                })),
              }
            : null,
          queueNames: Array.from(
            document.querySelectorAll(".web-queue-name"),
            (node) => node.textContent?.trim() ?? ""
          ),
          bodyText: document.body.innerText.slice(-2_000),
        };
      })
      .catch((stateError) => ({ evaluationError: String(stateError) }));
    const diagnostics = {
      pageState,
      pageErrors,
      consoleErrors,
    };
    throw new Error(`${error.message}\nBatch picker diagnostics: ${JSON.stringify(diagnostics)}`);
  }
  await page.getByRole("button", { name: "Move sample-b.mp4 up in queue" }).click();
  await expect(page.locator(".web-queue-name")).toHaveText(["sample-b.mp4", "sample-a.mp4"]);
  await page.getByRole("button", { name: "Move sample-b.mp4 down in queue" }).click();
  await page.getByRole("button", { name: "Remove sample-b.mp4 from queue" }).click();
  await expect(page.locator(".web-queue-name")).toHaveCount(0);
  await input.setInputFiles([sampleA, sampleB]);
  await expect(page.getByRole("button", { name: "Export 2 videos" })).toBeVisible();
  const batchDownloads = Promise.all([
    page.waitForEvent("download", { timeout: 240_000 }),
    page.waitForEvent("download", { timeout: 240_000 }),
  ]);
  await page.getByRole("button", { name: "Export 2 videos" }).click();
  const [batchDownloadA, batchDownloadB] = await batchDownloads;
  const batchPaths = [
    path.join(outputDirectory, "browser-batch-a.mp4"),
    path.join(outputDirectory, "browser-batch-b.mp4"),
  ];
  await Promise.all([batchDownloadA.saveAs(batchPaths[0]), batchDownloadB.saveAs(batchPaths[1])]);
  for (const batchPath of batchPaths) {
    const batchOutput = assertVideoOutput(batchPath, { minDuration: 5, maxDuration: 7 });
    expect(batchOutput.video.codec_name).toBe("h264");
  }
  await expect(page.locator(".web-export-button")).toHaveText("Export 2 videos", {
    timeout: 60_000,
  });

  expect(pageErrors).toEqual([]);
  expect(
    consoleErrors.filter((message) => !message.startsWith("Failed to load resource:"))
  ).toEqual([]);
  await page.screenshot({
    path: path.join(artifactsDirectory, "web-demo-success.png"),
    fullPage: true,
  });
});

test("Advanced keeps WebM audio when the browser exposes no tracks", async ({ page }) => {
  mkdirSync(outputDirectory, { recursive: true });
  const webm = path.join(root, "single-track.webm");
  execFileSync(process.env.FFMPEG_PATH || "ffmpeg", [
    "-v",
    "error",
    "-y",
    "-i",
    sampleA,
    "-t",
    "2",
    "-c:v",
    "libvpx-vp9",
    "-deadline",
    "realtime",
    "-cpu-used",
    "8",
    "-c:a",
    "libopus",
    webm,
  ]);
  await page.addInitScript(() => {
    Object.defineProperty(HTMLMediaElement.prototype, "audioTracks", { get: () => [] });
  });
  await page.route(/https:\/\/(api\.github\.com|img\.shields\.io)\/.*/, (route) => route.abort());
  await page.goto("/#web-editor");
  await page.locator('input[type="file"]').setInputFiles(webm);
  await page.getByRole("button", { name: "Advanced", exact: true }).click();
  await page.getByRole("button", { name: "Audio mixer" }).click();
  await expect(page.getByRole("checkbox", { name: "Track 1" })).toBeChecked();
  await page.getByRole("button", { name: "Close dialog" }).click();
  const output = path.join(outputDirectory, "advanced-webm.mp4");
  await exportAndSave(page, output);
  expect(assertVideoOutput(output, { minDuration: 1.9, maxDuration: 2.2 }).audio?.codec_name).toBe(
    "aac"
  );
});

test("merges selected audio tracks into one stream in Advanced mode", async ({ page }) => {
  test.setTimeout(12 * 60 * 1000);
  const sampleMulti = process.env.VIDCORD_E2E_SAMPLE_MULTI;
  expect(sampleMulti).toBeTruthy();
  expect(outputDirectory).toBeTruthy();
  expect(artifactsDirectory).toBeTruthy();
  mkdirSync(outputDirectory, { recursive: true });
  mkdirSync(artifactsDirectory, { recursive: true });
  page.setDefaultTimeout(20_000);
  const pageErrors = [];
  const consoleErrors = [];
  page.on("pageerror", (error) => pageErrors.push(error.message));
  page.on("console", (message) => {
    if (message.type() === "error") consoleErrors.push(message.text());
  });
  // Chromium does not implement the WebKit audioTracks API the editor reads
  // source track lists from, so report the fixture's two real tracks through
  // it. The export itself still runs against the real two-track file.
  await page.addInitScript(() => {
    Object.defineProperty(HTMLMediaElement.prototype, "audioTracks", {
      configurable: true,
      get() {
        return [
          { label: "Track 1", language: "" },
          { label: "Track 2", language: "" },
        ];
      },
    });
  });
  await page.route(/https:\/\/(api\.github\.com|img\.shields\.io)\/.*/, (route) => route.abort());
  await page.goto("/#web-editor");
  await expect(page).toHaveTitle(/vidcord/i);
  const input = page.locator('input[type="file"]');
  await input.setInputFiles(sampleMulti);
  await page.getByRole("button", { name: "Advanced", exact: true }).click();

  const mixer = page.getByRole("button", { name: "Audio mixer" });
  await mixer.click();
  const picker = page.getByRole("dialog", { name: "Audio mixer" });
  await expect(picker).toBeVisible();
  await expect(page.getByRole("checkbox", { name: "Track 1" })).toBeChecked();
  const secondTrack = page.getByRole("checkbox", { name: "Track 2" });
  await expect(secondTrack).toBeChecked();
  await secondTrack.uncheck();
  // Turning off the last track mutes the mix and remembers that track.
  await picker.getByRole("checkbox", { name: "Track 1" }).click();
  const muteSwitch = picker.getByRole("checkbox", { name: "Mute audio" });
  await expect(muteSwitch).toBeChecked();
  await expect(secondTrack).toBeDisabled();
  await page.mouse.click(4, 4);
  await expect(picker).toBeHidden();
  await page.getByRole("button", { name: "Compress", exact: true }).click();
  await page.getByRole("button", { name: "Unmute audio" }).click();
  await page.getByRole("button", { name: "Advanced", exact: true }).click();
  await mixer.click();
  await expect(muteSwitch).not.toBeChecked();
  await expect(secondTrack).not.toBeChecked();
  await secondTrack.check();
  await picker.getByRole("checkbox", { name: "Normalize volume" }).check();

  const merge = page.getByRole("checkbox", { name: "Mix selected tracks into one" });
  await expect(merge).toBeChecked();
  await merge.uncheck();
  await merge.check();
  await expect(merge).toBeChecked();
  await picker.scrollIntoViewIfNeeded();
  await page.screenshot({ path: path.join(artifactsDirectory, "web-merge-audio-tracks.png") });

  await picker.getByRole("button", { name: "Close dialog" }).click();
  await expect(picker).toBeHidden();
  const mergedPath = path.join(outputDirectory, "browser-merged-audio.mp4");
  await exportAndSave(page, mergedPath, { pageErrors, consoleErrors });
  const merged = assertVideoOutput(mergedPath, { minDuration: 5, maxDuration: 7 });
  expect(merged.video.codec_name).toBe("h264");
  expect(merged.audio?.codec_name).toBe("aac");
  expect(merged.audioCount).toBe(1);
  // The loudnorm fallback resamples this fixture to 96 kHz if the codec
  // probe suppresses the peak analysis reports in the shared WASM worker.
  expect(Number(merged.audio.sample_rate)).toBe(44_100);

  // Turning merge back off keeps the same selection as separate streams.
  await mixer.click();
  await merge.uncheck();
  await page.keyboard.press("Escape");
  await expect(picker).toBeHidden();
  const separatePath = path.join(outputDirectory, "browser-separate-audio.mp4");
  await exportAndSave(page, separatePath, { pageErrors, consoleErrors });
  const separate = assertVideoOutput(separatePath, { minDuration: 5, maxDuration: 7 });
  expect(separate.audioCount).toBe(2);
  expect(Number(separate.audio.sample_rate)).toBe(44_100);

  expect(pageErrors).toEqual([]);
  expect(
    consoleErrors.filter((message) => !message.startsWith("Failed to load resource:"))
  ).toEqual([]);
});

async function exportAndSave(
  page,
  outputPath,
  { pageErrors = [], consoleErrors = [], timeoutMs = 240_000 } = {}
) {
  const downloadPromise = page.waitForEvent("download", { timeout: timeoutMs });
  await page.locator(".web-export-button").click();
  let download;
  try {
    download = await Promise.race([
      downloadPromise,
      page
        .waitForFunction(
          () =>
            document.querySelector(".web-progress-line")?.textContent?.includes("Export failed"),
          null,
          { timeout: timeoutMs }
        )
        .then(async () => {
          const notice = await page
            .locator(".web-notice")
            .textContent()
            .catch(() => "<none>");
          throw new Error(`The UI reported an export failure before the download: ${notice}`);
        }),
    ]);
  } catch (error) {
    const diagnostics = {
      progress: await page
        .locator(".web-progress-line")
        .innerText()
        .catch(() => "<unavailable>"),
      exportButton: await page
        .locator(".web-export-button")
        .innerText()
        .catch(() => "<unavailable>"),
      notice: await page
        .locator(".web-notice")
        .innerText()
        .catch(() => "<none>"),
      pageErrors,
      consoleErrors,
    };
    throw new Error(
      `${error.message}\nBrowser export diagnostics: ${JSON.stringify(diagnostics, null, 2)}`
    );
  }
  await download.saveAs(outputPath);
  await expect(page.locator('input[type="file"]')).toBeEnabled();
}

test("uses the multithreaded encoder core on the cross-origin isolated page", async ({ page }) => {
  test.setTimeout(12 * 60 * 1000);
  expect(sampleA).toBeTruthy();
  mkdirSync(outputDirectory, { recursive: true });
  mkdirSync(artifactsDirectory, { recursive: true });
  page.setDefaultTimeout(20_000);
  const pageErrors = [];
  page.on("pageerror", (error) => pageErrors.push(error.message));
  const requestUrls = [];
  page.on("request", (request) => requestUrls.push(request.url()));
  // No page.route() here: request routing makes Chromium stop reporting
  // the encoder's nested pthread worker loads to the page request event.
  await page.goto("/#web-editor");
  await expect(page).toHaveTitle(/vidcord/i);
  // The e2e server sends COOP/COEP like production hosting, so the page is
  // cross-origin isolated and the encoder must pick the multithreaded core.
  // Only the multithreaded core loads a dedicated worker asset; the
  // single-threaded core has none.
  expect(await page.evaluate(() => window.crossOriginIsolated)).toBe(true);

  const input = page.locator('input[type="file"]');
  await input.setInputFiles(sampleA);
  await expect(
    page.getByRole("button", { name: "Change selected video, sample-a.mp4" })
  ).toBeVisible();

  const exportPath = path.join(outputDirectory, "browser-multithreaded-export.mp4");
  await exportAndSave(page, exportPath, { pageErrors, consoleErrors: [] });
  const output = assertVideoOutput(exportPath, { minDuration: 5, maxDuration: 7 });
  expect(output.video.codec_name).toBe("h264");
  expect(requestUrls.some((url) => /ffmpeg-core\.worker-/.test(url))).toBe(true);
  expect(pageErrors).toEqual([]);
});

test("mobile deep trim shows measured encoding progress before download", async ({ browser }) => {
  const context = await browser.newContext({
    viewport: { width: 390, height: 844 },
    deviceScaleFactor: 2,
    isMobile: true,
    hasTouch: true,
    userAgent:
      "Mozilla/5.0 (Linux; Android 13; Mobile) AppleWebKit/537.36 Chrome/128.0.0.0 Mobile Safari/537.36",
    acceptDownloads: true,
  });
  try {
    const page = await context.newPage();
    const pageErrors = [];
    page.on("pageerror", (error) => pageErrors.push(error.message));
    await page.route(/https:\/\/(api\.github\.com|img\.shields\.io)\/.*/, (route) => route.abort());
    await page.goto("/#web-editor");
    await expect(page).toHaveTitle(/vidcord/i);
    await page.locator('input[type="file"]').setInputFiles(process.env.VIDCORD_E2E_SAMPLE_TRIM);
    await page.getByRole("button", { name: "Advanced", exact: true }).click();
    await expect(page.locator(".web-preview-time-overlay")).toContainText("18.0s");
    await page.getByLabel("Trim start time").fill("9");
    await page.getByLabel("Trim start time").press("Enter");
    await page.getByLabel("Trim end time").fill("17");
    await page.getByLabel("Trim end time").press("Enter");
    await expect(page.getByLabel("Trim start time")).toHaveValue(/9(?:\.0+)?/);
    await page.locator(".web-export-button").scrollIntoViewIfNeeded();
    const cdp = await context.newCDPSession(page);
    await cdp.send("Emulation.setCPUThrottlingRate", { rate: 4 });

    const download = page.waitForEvent("download", { timeout: 120_000 });
    await page.locator(".web-export-button").click();
    const progress = page.getByRole("progressbar", { name: "Export progress" });
    await expect(progress).toHaveAttribute("aria-valuetext", /frames.*speed/, { timeout: 30_000 });
    await expect(progress).toHaveAttribute("aria-valuenow", /^(?:[1-9]|[1-9][0-9])$/);
    await page.screenshot({ path: path.join(artifactsDirectory, "mobile-encoding.png") });
    const outputPath = path.join(outputDirectory, "mobile-trim.mp4");
    await (await download).saveAs(outputPath);
    expect(
      assertVideoOutput(outputPath, { minDuration: 7.8, maxDuration: 8.2 }).video.codec_name
    ).toBe("h264");
    await expect(progress).toHaveAttribute("aria-valuenow", "100");
    await expect(page.locator(".web-progress-line")).toContainText("Downloaded");
    expect(pageErrors).toEqual([]);
  } finally {
    await context.close();
  }
});

test.describe("codec compatibility popover", () => {
  test.use({ hasTouch: true });
  test("requires both playback and re-encoding support and blocks unreadable input", async ({
    page,
  }) => {
    await page.addInitScript(() => {
      const canPlayType = HTMLMediaElement.prototype.canPlayType;
      HTMLMediaElement.prototype.canPlayType = function (type) {
        if (/hvc1|hev1/.test(type)) return "";
        if (/avc1|av01/.test(type)) return "probably";
        if (type.includes("vp09")) return "maybe";
        return canPlayType.call(this, type);
      };
    });
    await page.route(/https:\/\/(api\.github\.com|img\.shields\.io)\/.*/, (route) => route.abort());
    await page.goto("/#web-editor");
    const trigger = page.getByText("Input codec compatibility", { exact: true });
    const compatibility = page.locator(".web-hero-copy .web-input-compatibility");
    const panel = compatibility.locator(".web-input-compatibility-panel");
    await expect(panel).toBeHidden();
    await trigger.click();
    await expect(panel).toBeVisible();
    await expect(panel).toContainText("Use the desktop app to re-encode AV1");
    const statusFor = (codec) => panel.locator("dl div").filter({ hasText: codec }).locator("dd");
    await expect(statusFor("HEVC (H.265) in MP4")).toHaveText("Playback unavailable");
    await expect(statusFor("H.264 in MP4")).toHaveText("Supported");
    await expect(statusFor("AV1 in MP4")).toHaveText("Browser export unavailable");
    await expect(statusFor("AV1 in WebM")).toHaveText("Browser export unavailable");
    await expect(statusFor("VP9 in WebM")).toHaveText("Playback unconfirmed");

    const browserSection = page.locator("#browser");
    await browserSection.evaluate((section) =>
      section.scrollIntoView({ block: "center", behavior: "instant" })
    );
    await expect
      .poll(() =>
        panel.evaluate((element) => {
          const panelBounds = element.getBoundingClientRect();
          const sectionBounds = document.getElementById("browser").getBoundingClientRect();
          const top = Math.max(panelBounds.top, sectionBounds.top);
          const bottom = Math.min(panelBounds.bottom, sectionBounds.bottom);
          const x = Math.max(panelBounds.left, sectionBounds.left) + 16;
          return bottom > top && element.contains(document.elementFromPoint(x, (top + bottom) / 2));
        })
      )
      .toBe(true);

    await trigger.press("Escape");
    await expect(panel).toBeHidden();
    await expect(trigger).toBeFocused();
    await page.setViewportSize({ width: 390, height: 844 });
    await trigger.tap();
    await expect(panel).toBeVisible();
    const bounds = await panel.boundingBox();
    expect(bounds.x + bounds.width).toBeLessThanOrEqual(390);
    await page.screenshot({
      path: path.join(artifactsDirectory, "input-compatibility-popover.png"),
    });
    await trigger.tap();

    const input = page.locator('input[type="file"]');
    await input.setInputFiles({
      name: "unreadable.mp4",
      mimeType: "video/mp4",
      buffer: Buffer.from("This file does not contain media."),
    });
    const warning = page.locator(".web-input-warning");
    await expect(warning).toContainText("Video unavailable for browser export");
    await expect(warning).toContainText("Its codec or container may be unsupported");
    await expect(page.locator(".web-export-button")).toBeDisabled();
    await page.locator(".web-export-button").scrollIntoViewIfNeeded();
    await page.screenshot({ path: path.join(artifactsDirectory, "input-compatibility.png") });

    await input.setInputFiles(sampleA);
    await expect(warning).toBeHidden();
    await expect(page.locator(".web-export-button")).toBeEnabled();
  });
});

test("desktop screenshots follow the system theme without reloading", async ({ page }) => {
  const heroRequests = [];
  page.on("request", (request) => {
    if (request.url().includes("/marketing-assets/window")) heroRequests.push(request.url());
  });
  await page.emulateMedia({ colorScheme: "light" });
  await page.goto("/");
  const windows = page.locator(".hero-product img, .detail-image img");
  await expect(windows).toHaveCount(5);
  await windows.evaluateAll((images) => {
    for (const image of images) image.loading = "eager";
  });
  for (const [index, colorScheme] of ["light", "dark", "light"].entries()) {
    if (index > 0) await page.emulateMedia({ colorScheme });
    await expect
      .poll(() =>
        windows.evaluateAll(
          (images, light) =>
            images.every(
              (image) =>
                image.complete &&
                image.naturalWidth > 0 &&
                image.currentSrc.endsWith(".webp") &&
                image.currentSrc.includes("-light-") === light
            ),
          colorScheme === "light"
        )
      )
      .toBe(true);
    if (index === 0) {
      // The test server uses no-store, so preload and render may request the same URL twice.
      expect(new Set(heroRequests).size).toBe(1);
      expect(heroRequests[0]).toContain("window-light-");
    }
  }
});
