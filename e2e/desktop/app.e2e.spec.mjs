import assert from "node:assert/strict";
import { execFileSync } from "node:child_process";
import {
  copyFileSync,
  existsSync,
  mkdirSync,
  readdirSync,
  readFileSync,
  rmSync,
  statSync,
  utimesSync,
  writeFileSync,
} from "node:fs";
import os from "node:os";
import path from "node:path";
import {
  assertGifOutput,
  assertLosslessOutput,
  assertPngOutput,
  assertVideoOutput,
} from "../../scripts/e2e/media.mjs";

const sampleA = process.env.VIDCORD_E2E_SAMPLE_A;
const batchInputs = process.env.VIDCORD_E2E_INPUTS;
const outputDirectory = process.env.VIDCORD_E2E_OUTPUTS;
const artifactsDirectory = process.env.VIDCORD_E2E_ARTIFACTS;

describe("vidcord desktop end-to-end workflow", function () {
  it("fits controls on a scaled short display", async function () {
    this.timeout(12 * 60 * 1000);
    const multiAudio = process.env.VIDCORD_E2E_MULTI_AUDIO;
    assert.ok(multiAudio, "multi-track audio fixture was not configured");
    const scale = await browser.execute(() => window.devicePixelRatio);
    assert.ok(scale >= 1.9, `Expected a scaled desktop, got ${scale}`);
    await browser.$('button[aria-label="Dismiss update"]').waitForDisplayed({ timeout: 60_000 });
    await browser.$('button[aria-label="Dismiss update"]').click();
    try {
      await browser.waitUntil(
        async () =>
          await browser.execute(
            () =>
              document.querySelector(".app")?.hasAttribute("data-compact-tight") &&
              document.querySelector(".app")?.hasAttribute("data-compact-narrow")
          ),
        { timeout: 30_000, timeoutMsg: "The short-screen layout was not selected" }
      );
    } catch (error) {
      // Collect the same measurements as other layout failures even when the
      // compact arrangement never becomes active.
      await assertMainFits("short-screen layout selection");
      throw error;
    }
    await assertMainFits("short-screen initial");
    const shortScreenWidth = await browser.execute(() => window.innerWidth);
    for (const mode of ["Advanced", "Lossless Trim", "GIF", "Compress"]) {
      await clickMode(mode);
      await assertMainFits(`short-screen ${mode}`);
      assert.equal(await browser.execute(() => window.innerWidth), shortScreenWidth);
    }
    await dropFiles([multiAudio]);
    await browser.$(".loaded-file-card").waitForDisplayed({ timeout: 60_000 });
    await browser.waitUntil(async () => await browser.$(".compress-btn").isEnabled(), {
      timeout: 60_000,
    });
    await clickMode("Advanced");
    await browser.$('button[aria-label$="open audio settings"]').click();
    const audio = '[role="dialog"][aria-label="Audio settings"]';
    await browser.$(audio).waitForDisplayed();
    await assertOverlayFits(audio);
    assert.equal((await browser.$$(".audio-track-option")).length, 1);
    const firstTrack = await browser.$(".audio-track-name").getText();
    await browser.$('[aria-label="Audio track pages"] button:last-child').click();
    await browser.waitUntil(
      async () => (await browser.$(".audio-track-name").getText()) !== firstTrack,
      { timeout: 10_000 }
    );
    await assertOverlayFits(audio);
    await browser.$('button[aria-label="Close audio settings"]').click();

    const queueDirectory = path.join(outputDirectory, "large-layout-queue");
    mkdirSync(queueDirectory, { recursive: true });
    const paths = Array.from({ length: 32 }, (_, index) => {
      const target = path.join(queueDirectory, `clip-${String(index + 1).padStart(2, "0")}.mp4`);
      copyFileSync(sampleA, target);
      return target;
    });
    await dropFiles(paths);
    await browser.$(".batch-queue").waitForDisplayed({ timeout: 60_000 });
    await browser.waitUntil(
      async () =>
        await browser.$('button[aria-label="Clear all videos from the queue"]').isEnabled(),
      { timeout: 120_000 }
    );
    await assertMainFits("one-row large batch");
    assert.equal((await queueNames()).length, 1);
    await browser.$('input[aria-label="Go to page"]').setValue("32");
    await browser.$(".page-jump button").click();
    await browser.waitUntil(async () => (await queueNames())[0] === "clip-32.mp4", {
      timeout: 10_000,
    });
    await assertMainFits("large batch page jump");
    await browser.saveScreenshot(path.join(artifactsDirectory, "desktop-short-wayland.png"));
  });

  it("rejects corrupt and unsupported files with clear errors", async function () {
    this.timeout(12 * 60 * 1000);
    mkdirSync(outputDirectory, { recursive: true });
    const corruptPath = path.join(outputDirectory, "corrupt-sample.mp4");
    writeFileSync(corruptPath, "this is not video data, only garbage bytes");
    // Probe the corrupt file directly first: this asserts the backend rejects
    // it with a clear error before the UI drop exercises the same path.
    const directProbe = await browser.execute(async (p) => {
      const tauri = window.__TAURI__;
      const timeout = new Promise((resolve) => setTimeout(() => resolve("TIMEOUT"), 15000));
      const probe = tauri.core.invoke("probe", { path: p }).then(
        () => "OK",
        (e) => `ERR:${String(e).slice(0, 60)}`
      );
      return Promise.race([probe, timeout]);
    }, corruptPath);
    console.log("Desktop E2E: direct probe of corrupt file:", directProbe);
    assert.ok(
      String(directProbe).startsWith("ERR:"),
      `Expected the backend to reject the corrupt file, got: ${directProbe}`
    );
    await dropFiles([corruptPath]);
    await browser.waitUntil(
      async () =>
        (await browser.execute(() => document.body.textContent)).includes("Error loading video"),
      { timeout: 60_000, timeoutMsg: "The corrupt file did not surface a load error" }
    );
    console.log("Desktop E2E: corrupt file load error");

    const textPath = path.join(outputDirectory, "not-a-video.txt");
    writeFileSync(textPath, "hello");
    await dropFiles([textPath]);
    await browser.waitUntil(
      async () =>
        (
          await browser
            .execute(() =>
              Array.from(document.querySelectorAll(".toast")).map((element) => element.textContent)
            )
            .catch(() => [])
        ).some((text) => text?.includes("No Videos Found")),
      {
        timeout: 30_000,
        timeoutMsg: "The unsupported file did not trigger a No Videos Found toast",
      }
    );
    await dismissAllToasts();
    console.log("Desktop E2E: unsupported file toast");
  });

  it("tests controls, every export mode, batch queue, and real native outputs", async function () {
    this.timeout(12 * 60 * 1000);
    assert.ok(sampleA, "sample video fixture was not configured");
    assert.ok(batchInputs, "batch fixture directory was not configured");
    mkdirSync(outputDirectory, { recursive: true });
    mkdirSync(artifactsDirectory, { recursive: true });

    const compressFromAskPath = path.join(outputDirectory, "desktop-compress-ask.mp4");
    await setTauriDialogMocks(
      [[sampleA], outputDirectory, [batchInputs], [batchInputs]],
      [path.join(outputDirectory, "desktop-snapshot.png"), compressFromAskPath]
    );

    await waitForDisplayed(".drop-zone");
    // The E2E build always reports a newer release. Dismiss its expected modal
    // before the workflow scenario interacts with the inert app content.
    const dismissUpdate = await browser.$('button[aria-label="Dismiss update"]');
    await dismissUpdate.waitForDisplayed({ timeout: 60_000 });
    await dismissUpdate.click();
    await browser.waitUntil(async () => !(await dismissUpdate.isDisplayed()), {
      timeout: 10_000,
      timeoutMsg: "The deterministic update modal did not close",
    });
    await assertMainFits("initial screen");
    // Closing the update dialog can trigger an asynchronous native resize.
    // A layout can fit during that transition, so wait for the viewport to
    // settle before using its width as the mode-switch baseline.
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
      { timeout: 20_000, interval: 100, timeoutMsg: "The initial window size did not settle" }
    );
    await assertMainFits("settled initial screen");
    const stableWindowWidth = await browser.execute(() => window.innerWidth);
    const initialLayout = await browser.execute(() => ({
      compact: document.querySelector(".app")?.hasAttribute("data-compact-narrow"),
      tight: document.querySelector(".app")?.hasAttribute("data-compact-tight"),
      viewport: [innerWidth, innerHeight],
      scale: devicePixelRatio,
    }));
    await browser.$(".drop-zone").click();
    await browser.$(".loaded-file-card").waitForDisplayed({ timeout: 60_000 });
    await browser.waitUntil(async () => await browser.$(".compress-btn").isEnabled(), {
      timeout: 60_000,
      timeoutMsg: "The imported sample video did not finish probing",
    });
    assert.match(await browser.$(".loaded-file-card").getText(), /sample-a\.mp4/);
    console.log("Desktop E2E: sample imported and probed");

    // Every desktop mode selector remains reachable before a file is exported.
    for (const mode of ["Advanced", "Lossless Trim", "GIF", "Compress"]) {
      await clickMode(mode);
      assert.equal(await selectedMode(), mode);
      await assertMainFits(`${mode} mode`);
      const modeLayout = await browser.execute(() => ({
        compact: document.querySelector(".app")?.hasAttribute("data-compact-narrow"),
        tight: document.querySelector(".app")?.hasAttribute("data-compact-tight"),
        viewport: [innerWidth, innerHeight],
        scale: devicePixelRatio,
      }));
      assert.equal(
        modeLayout.viewport[0],
        stableWindowWidth,
        `The window width changed in ${mode} mode: initial ${JSON.stringify(initialLayout)}, current ${JSON.stringify(modeLayout)}`
      );
    }
    await browser.$(".target-label select").selectByAttribute("value", "4");
    await assertMainFits("long target label");
    await browser.execute(() => {
      const style = document.createElement("style");
      style.id = "e2e-larger-select-text";
      style.textContent = ".sized-select select { font-size: 16px !important; }";
      document.head.appendChild(style);
      window.dispatchEvent(new Event("resize"));
    });
    await assertMainFits("larger selected text");
    await browser.execute(() => {
      document.getElementById("e2e-larger-select-text")?.remove();
      window.dispatchEvent(new Event("resize"));
    });
    await browser.$(".target-label select").selectByAttribute("value", "0");
    await clickMode("GIF");
    await browser.$(".gif-format-label select").selectByAttribute("value", "webp");
    await assertMainFits("WebP format label");
    await browser.$(".gif-format-label select").selectByAttribute("value", "gif");
    await clickMode("Compress");
    await assertMainFits("restored Compress mode");
    await browser.waitUntil(
      async () => (await browser.execute(() => window.innerWidth)) === stableWindowWidth,
      {
        timeout: 10_000,
        interval: 100,
        timeoutMsg: "The window width did not return to its baseline after temporary label growth",
      }
    );
    assert.equal(await browser.execute(() => window.innerWidth), stableWindowWidth);
    await browser.execute(() => {
      window.__vidcordResizeCount = 0;
      window.addEventListener("resize", () => {
        window.__vidcordResizeCount += 1;
      });
    });
    for (let i = 0; i < 8; i += 1) {
      await browser.$('button[aria-label="More trim options"]').click();
      await browser.$('button[aria-label="Close trim options"]').click();
    }
    await browser.pause(1000);
    assert.equal(await browser.execute(() => window.innerWidth), stableWindowWidth);
    assert.ok(
      (await browser.execute(() => window.__vidcordResizeCount)) <= 2,
      "Repeated clicks caused the window to resize continuously"
    );
    console.log("Desktop E2E: all desktop modes switch");

    // Exercise all output destination and completion controls. The one native
    // save dialog used below is intercepted by the E2E dialog bridge and still publishes through
    // the actual Rust staged-output path.
    const outputSelect = await browser.$("#output-destination-select");
    console.log("Desktop E2E: output starts at", await outputSelect.getValue());
    await outputSelect.selectByAttribute("value", "custom");
    console.log(
      "Desktop E2E: custom folder chooser returned",
      await browser.execute(() => window.__VIDCORD_E2E_DIALOGS__?.openQueue.length)
    );
    await browser.waitUntil(async () => (await outputSelect.getValue()) === "custom", {
      timeout: 60_000,
      timeoutMsg: "The output destination did not switch to the custom folder option",
    });
    await outputSelect.selectByAttribute("value", "downloads");
    assert.equal(await outputSelect.getValue(), "downloads");
    await outputSelect.selectByAttribute("value", "source");
    assert.equal(await outputSelect.getValue(), "source");
    await outputSelect.selectByAttribute("value", "ask");
    assert.equal(await outputSelect.getValue(), "ask");

    const completionSelect = await browser.$("#completion-action-select");
    for (const action of ["copy", "reveal", "none"]) {
      await completionSelect.selectByAttribute("value", action);
      assert.equal(await completionSelect.getValue(), action);
    }
    const closeAfterExport = await browser.$(".output-close-toggle input");
    await closeAfterExport.click();
    assert.equal(await closeAfterExport.isSelected(), true);
    await closeAfterExport.click();
    assert.equal(await closeAfterExport.isSelected(), false);
    console.log("Desktop E2E: output and completion controls");

    // Named preset save, restore, and delete paths.
    await selectLabel("Crop", "select").then((crop) => crop.selectByAttribute("value", "1:1"));
    const presetSelect = await browser.$('select[aria-label="Settings preset"]');
    await presetSelect.selectByAttribute("value", "save");
    await browser.$('input[aria-label="Preset name"]').setValue("E2E control preset");
    await browser.$("button.preset-save-button").click();
    await browser.waitUntil(async () => {
      const optionTexts = await browser.execute(() =>
        Array.from(document.querySelectorAll('select[aria-label="Settings preset"] option')).map(
          (option) => option.textContent?.trim()
        )
      );
      return optionTexts.includes("E2E control preset");
    });
    await selectLabel("Crop", "select").then((crop) => crop.selectByAttribute("value", "off"));
    await presetSelect.selectByVisibleText("E2E control preset");
    await browser.waitUntil(
      async () => (await (await selectLabel("Crop", "select")).getValue()) === "1:1"
    );
    await browser.$('button[aria-label="Delete preset E2E control preset"]').click();
    console.log("Desktop E2E: settings preset save, restore, and delete");

    // Advanced audio mixer and the live encoder dialog both run against the
    // real desktop backend and system FFmpeg installation.
    await clickMode("Advanced");
    const audioSettingsButton = await browser.$('button[aria-label$="open audio settings"]');
    await audioSettingsButton.click();
    const audioDialog = await browser.$('[role="dialog"][aria-label="Audio settings"]');
    await audioDialog.waitForDisplayed();
    await assertOverlayFits('[role="dialog"][aria-label="Audio settings"]');
    const audioChecks = await audioDialog.$$('input[type="checkbox"]');
    const initialMute = await audioChecks[0].isSelected();
    await audioChecks[0].click();
    assert.equal(await audioChecks[0].isSelected(), !initialMute);
    await audioChecks[0].click();
    assert.equal(await audioChecks[0].isSelected(), initialMute);
    const initialNormalize = await audioChecks[1].isSelected();
    await audioChecks[1].click();
    assert.equal(await audioChecks[1].isSelected(), !initialNormalize);
    await audioChecks[1].click();
    assert.equal(await audioChecks[1].isSelected(), initialNormalize);
    const initialMerge = await audioChecks[2].isSelected();
    await audioChecks[2].click();
    assert.equal(await audioChecks[2].isSelected(), !initialMerge);
    await audioChecks[2].click();
    assert.equal(await audioChecks[2].isSelected(), initialMerge);
    const selectAllLabel = await audioDialog.$(".audio-track-select-all span");
    const initialSelectAllLabel = (await selectAllLabel.getText()).trim();
    await audioChecks[3].click();
    await browser.waitUntil(
      async () => (await selectAllLabel.getText()).trim() !== initialSelectAllLabel,
      { timeout: 10_000, timeoutMsg: "Select all tracks did not toggle its label" }
    );
    const toggledSelectAllLabel = (await selectAllLabel.getText()).trim();
    await audioChecks[3].click();
    await browser.waitUntil(
      async () => (await selectAllLabel.getText()).trim() === initialSelectAllLabel,
      { timeout: 10_000, timeoutMsg: "Select all tracks did not restore its initial state" }
    );
    assert.notEqual(toggledSelectAllLabel, initialSelectAllLabel);
    await browser.$('button[aria-label="Close audio settings"]').click();
    console.log("Desktop E2E: audio track settings");

    await browser.$('button[aria-label="Show FFmpeg encoders"]').click();
    await browser.$('[role="dialog"][aria-labelledby="encoders-dialog-title"]').waitForDisplayed();
    await assertOverlayFits('[role="dialog"][aria-labelledby="encoders-dialog-title"]');
    let foundX264 = false;
    for (let page = 0; page < 100; page += 1) {
      if (
        /libx264/i.test(await browser.$('[aria-label="Available FFmpeg video encoders"]').getText())
      ) {
        foundX264 = true;
        break;
      }
      const nextPage = await browser.$(".encoders-dialog .pagination button:last-child");
      if (!(await nextPage.isEnabled())) break;
      await nextPage.click();
    }
    assert.ok(foundX264, "The paged encoder list did not include libx264");
    await assertOverlayFits('[role="dialog"][aria-labelledby="encoders-dialog-title"]');
    await browser.$('button[aria-label="Close FFmpeg video encoders"]').click();
    console.log("Desktop E2E: encoder dialog");

    await browser.$('button[aria-label="Report a bug"]').click();
    await browser.$('[role="dialog"][aria-labelledby="feedback-dialog-title"]').waitForDisplayed();
    await assertOverlayFits('[role="dialog"][aria-labelledby="feedback-dialog-title"]');
    await browser.$('button[aria-label="Close bug report dialog"]').click();

    // Check the native playback control is available on platforms where the
    // WebKit/GStreamer surface exposes it. Browser playback is exercised above.
    if (process.platform !== "linux") {
      assert.equal(await browser.$('button[aria-label="Play trim segment"]').isEnabled(), true);
    }

    // Capture the decoded HTML video frame and publish its PNG through Tauri.
    await browser.waitUntil(
      () =>
        browser.execute(
          () => (document.querySelector(".preview-pane video")?.readyState ?? 0) >= 2
        ),
      { timeout: 30_000, timeoutMsg: "The HTML video player did not decode a snapshot frame" }
    );
    assert.equal(
      await browser.execute(
        () => getComputedStyle(document.querySelector(".preview-pane video")).objectFit
      ),
      "cover",
      "The desktop preview preserves the selected square crop"
    );
    const expectedSeek = await browser.execute(() => {
      const timeline = document.querySelector(".trim-dual-wrap");
      const { left, width } = timeline.getBoundingClientRect();
      const playhead = timeline.querySelector(".trim-playhead");
      const mouse = (type, fraction) =>
        new MouseEvent(type, { bubbles: true, clientX: left + width * fraction });
      let repeatedDrags = 0;
      const drag = () => {
        const end = repeatedDrags % 2 === 0 ? 0.28 : 0.72;
        playhead.dispatchEvent(mouse("mousedown", 0.33));
        window.dispatchEvent(mouse("mousemove", 0.24));
        window.dispatchEvent(mouse("mousemove", end));
        window.dispatchEvent(mouse("mouseup", end));
        repeatedDrags++;
        if (repeatedDrags < 12) window.requestAnimationFrame(drag);
        else timeline.dataset.scrubTestFinished = "true";
      };
      window.requestAnimationFrame(drag);
      return document.querySelector(".preview-pane video").duration * 0.72;
    });
    await browser.waitUntil(
      () =>
        browser.execute((expected) => {
          const video = document.querySelector(".preview-pane video");
          const finished = document.querySelector(".trim-dual-wrap").dataset.scrubTestFinished;
          return (
            finished === "true" && !video.seeking && Math.abs(video.currentTime - expected) < 0.15
          );
        }, expectedSeek),
      { timeout: 10_000, timeoutMsg: "The preview did not settle at the final drag position" }
    );
    console.log("Desktop E2E: repeated scrubs settled at the final drag position");

    const pngCountBefore = fileSet(outputDirectory, ".png");
    await browser.execute(() => document.querySelector(".snapshot-button").focus());
    await browser.$('button[aria-label="Save preview frame snapshot"]').click();
    const snapshotPath = await waitForNewOutput(outputDirectory, pngCountBefore, ".png");
    assertPngOutput(snapshotPath);
    console.log("Desktop E2E: preview snapshot output");

    // Test the standard Compress mode, crop/FPS/audio toggles, and the native
    // Ask-when-done save/publish flow.
    await clickMode("Compress");
    const quality = await browser.$("label.target-label select");
    await quality.selectByIndex(1);
    await selectLabel("Crop", "select").then((crop) => crop.selectByAttribute("value", "1:1"));
    await selectLabel("FPS", "select").then((fps) => fps.selectByAttribute("value", "24"));
    const mute = await browser.$('button[aria-label="Mute audio"]');
    await mute.click();
    const unmute = await browser.$('button[aria-label="Unmute audio"]');
    assert.match(await unmute.getAttribute("class"), /active/);
    await browser.$('button[aria-label="Unmute audio"]').click();
    const normalize = await browser.$('button[aria-label="Peak-normalize audio to 0 dB"]');
    await normalize.click();
    assert.match(await normalize.getAttribute("class"), /active/);
    await normalize.click();

    const outputBeforeAsk = fileSet(outputDirectory, ".mp4");
    await startExport(outputBeforeAsk, outputDirectory, ".mp4");
    assert.ok(
      statSync(compressFromAskPath).size > 128,
      "Ask when done published its selected MP4 path"
    );
    const compressed = assertVideoOutput(compressFromAskPath, { minDuration: 5, maxDuration: 7 });
    assert.equal(compressed.video.codec_name, "h264");
    assert.equal(compressed.audio?.codec_name, "aac");
    assertRatio(compressed.video, 1);
    assertFrameRate(compressed.video, 24);
    console.log("Desktop E2E: standard compression output verified");

    // Advanced mode writes beside its source, trims to the selected range,
    // and applies its size, resolution, crop, frame-rate, and encoder controls.
    await outputSelect.selectByAttribute("value", "source");
    await clickMode("Advanced");
    await labeledControl("Size (MB)", "input").then((input) => input.setValue("0.5"));
    await selectLabel("Resolution", "select").then((resolution) =>
      resolution.selectByVisibleText("480p")
    );
    await selectLabel("Crop", "select").then((crop) => crop.selectByAttribute("value", "1:1"));
    await labeledControl("FPS", "input").then((fps) => fps.setValue("24"));
    await setTrimRange("1", "4");
    await exerciseTrimToolbar();
    await setTrimRange("1", "4");

    const advancedBefore = fileSet(path.dirname(sampleA), ".mp4");
    await startExport(advancedBefore, path.dirname(sampleA), ".mp4");
    const advancedPath = newestOutput(path.dirname(sampleA), advancedBefore, ".mp4");
    const advanced = assertVideoOutput(advancedPath, { minDuration: 2, maxDuration: 4 });
    assert.equal(advanced.video.codec_name, "h264");
    assertRatio(advanced.video, 1);
    assertFrameRate(advanced.video, 24);
    console.log("Desktop E2E: advanced output verified");

    // Lossless Trim must preserve the compressed source stream and audio.
    await outputSelect.selectByAttribute("value", "custom");
    await clickMode("Lossless Trim");
    const removeAudio = await browser.$('button[aria-label="Remove all audio tracks"]');
    await removeAudio.click();
    assert.equal(
      await browser.$('button[aria-label="Keep audio tracks"]').getAttribute("aria-pressed"),
      "true"
    );
    await browser.$('button[aria-label="Keep audio tracks"]').click();
    const losslessBefore = fileSet(outputDirectory, ".mp4");
    await startExport(losslessBefore, outputDirectory, ".mp4");
    const losslessPath = newestOutput(outputDirectory, losslessBefore, ".mp4");
    const lossless = assertLosslessOutput(losslessPath, { minDuration: 2, maxDuration: 4.5 });
    assert.equal(lossless.audio?.codec_name, "aac");
    console.log("Desktop E2E: lossless output verified");

    // GIF settings and an actual animated GIF, not just a mode-switch check.
    await clickMode("GIF");
    await selectLabel("Target size", "select").then((target) => target.selectByIndex(0));
    await selectLabel("FPS", "select").then((fps) => fps.selectByAttribute("value", "15"));
    await selectLabel("Crop", "select").then((crop) => crop.selectByAttribute("value", "1:1"));
    const gifBefore = fileSet(outputDirectory, ".gif");
    await startExport(gifBefore, outputDirectory, ".gif");
    const gifPath = newestOutput(outputDirectory, gifBefore, ".gif");
    const gif = assertGifOutput(gifPath, { minDuration: 2, maxDuration: 4 });
    assertRatio(gif.video, 1);
    console.log("Desktop E2E: GIF output verified");

    // Folder import, batch trims, queue ordering/removal, real per-file export,
    // and clear-queue control.
    await browser.$('button[aria-label="Import videos from a folder"]').click();
    await waitForDisplayed(".batch-queue");
    await browser.waitUntil(async () => (await browser.$$(".batch-queue-name")).length === 2, {
      timeout: 60_000,
      timeoutMsg: "The batch queue did not list both imported videos",
    });
    await assertMainFits("batch queue");
    // The batch settings row stacks the Encoder caption above its select,
    // aligned with the Discord target, Crop, and FPS captions; batch used
    // to flatten the field wrappers and leave the caption inline beside
    // the select, vertically centered against the taller stacked fields.
    const encoderGeometry = await browser.execute(() => {
      const field = document.querySelector(
        '.app[data-workflow-mode="batch"] .compress-settings-row .encoder-field'
      );
      const label = field?.querySelector(".encoder-heading > label");
      const select = field?.querySelector("select");
      if (!label || !select) return null;
      const labelRect = label.getBoundingClientRect();
      const selectRect = select.getBoundingClientRect();
      return {
        labelBottom: labelRect.bottom,
        labelLeft: labelRect.left,
        selectTop: selectRect.top,
        selectLeft: selectRect.left,
      };
    });
    assert.ok(encoderGeometry, "The batch encoder field was not rendered");
    assert.ok(
      encoderGeometry.labelBottom <= encoderGeometry.selectTop + 1,
      "The batch Encoder caption should stack above its select"
    );
    assert.ok(
      Math.abs(encoderGeometry.labelLeft - encoderGeometry.selectLeft) <= 2,
      "The batch Encoder caption should align with its select"
    );
    console.log("Desktop E2E: batch encoder caption stacks above its select");
    const moveSampleBUp = await browser.$('button[aria-label="Move sample-b.mp4 up in queue"]');
    await browser.waitUntil(async () => await moveSampleBUp.isEnabled(), {
      timeout: 60_000,
      timeoutMsg: "The folder scan did not enable batch queue ordering",
    });
    await moveSampleBUp.click();
    await browser.waitUntil(async () => (await queueNames())[0] === "sample-b.mp4", {
      timeout: 60_000,
      timeoutMsg: "The batch queue did not move sample-b.mp4 to the top",
    });
    await browser.$('button[aria-label="Move sample-b.mp4 down in queue"]').click();
    await browser.waitUntil(async () => (await queueNames())[0] === "sample-a.mp4", {
      timeout: 60_000,
      timeoutMsg: "The batch queue did not move sample-a.mp4 back to the top",
    });
    await browser.$('button[aria-label="Remove sample-b.mp4 from queue"]').click();
    await browser.$(".batch-queue").waitForDisplayed({ reverse: true });
    await browser.$('button[aria-label="Import videos from a folder"]').click();
    await waitForDisplayed(".batch-queue");
    await browser.waitUntil(async () => (await browser.$$(".batch-queue-name")).length === 2, {
      timeout: 60_000,
      timeoutMsg: "The batch queue did not list both imported videos",
    });

    await selectLabel("Trim from start (s)", "input").then((input) => input.setValue("0.5"));
    await selectLabel("Trim from end (s)", "input").then((input) => input.setValue("0.5"));
    const batchBefore = fileSet(outputDirectory, ".mp4");
    await startExport(batchBefore, outputDirectory, ".mp4", 2);
    const batchPaths = newOutputs(outputDirectory, batchBefore, ".mp4");
    assert.equal(batchPaths.length, 2, "Batch creates one MP4 for each selected clip");
    for (const batchPath of batchPaths) {
      const batch = assertVideoOutput(batchPath, { minDuration: 4, maxDuration: 6 });
      assert.equal(batch.video.codec_name, "h264");
    }
    console.log("Desktop E2E: batch outputs verified");

    await dismissAllToasts();
    await browser.saveScreenshot(path.join(artifactsDirectory, "desktop-e2e-success.png"));
    await browser.$('button[aria-label="Clear all videos from the queue"]').click();
    await browser.$(".batch-queue").waitForDisplayed({ reverse: true });

    const queueLayoutDirectory = path.join(outputDirectory, "queue-layout");
    mkdirSync(queueLayoutDirectory, { recursive: true });
    const queueLayoutPaths = Array.from({ length: 5 }, (_, index) => {
      const target = path.join(queueLayoutDirectory, `layout-${index + 1}.mp4`);
      copyFileSync(sampleA, target);
      return target;
    });
    await dropFiles(queueLayoutPaths);
    await browser.$(".batch-queue").waitForDisplayed({ timeout: 60_000 });
    await browser.waitUntil(
      async () =>
        await browser.$('button[aria-label="Clear all videos from the queue"]').isEnabled(),
      {
        timeout: 60_000,
        timeoutMsg: "The paged batch queue did not finish probing",
      }
    );
    await assertMainFits("paged batch queue");
    // Wait for the responsive queue's page size to settle after the window
    // changes layout, before capturing the first page and clicking Next.
    await browser.pause(1000);
    await assertMainFits("settled batch queue");
    const firstPage = await queueNames();
    await browser.$(".batch-queue .pagination button:last-child").click();
    await browser.waitUntil(async () => (await queueNames())[0] !== firstPage[0], {
      timeout: 10_000,
      timeoutMsg: "The batch queue did not advance to its next page",
    });
    await assertMainFits("next batch page");
    await browser.$('button[aria-label="Clear all videos from the queue"]').click();
    await browser.$(".batch-queue").waitForDisplayed({ reverse: true });
  });

  it("loads videos through clipboard paste and the latest-recording lookup", async function () {
    this.timeout(12 * 60 * 1000);
    const multiAudio = process.env.VIDCORD_E2E_MULTI_AUDIO;
    assert.ok(sampleA, "sample video fixture was not configured");
    assert.ok(multiAudio, "multi-track audio fixture was not configured");
    mkdirSync(outputDirectory, { recursive: true });

    // The workflow scenario ends with the queue cleared, back on the start
    // screen, where the 7.9 intake actions live inside the drop-zone card.
    await waitForDisplayed(".drop-zone");
    const pasteButton = await browser.$('button[aria-label="Paste a video from the clipboard"]');
    assert.ok(await pasteButton.isDisplayed(), "The Paste Video button is missing");
    const recordingButton = await browser.$('button[aria-label="Use the latest game recording"]');
    assert.ok(await recordingButton.isDisplayed(), "The Latest Recording button is missing");

    // Latest Recording picks the newest video in the Videos folder or one
    // of its capture subfolders, ignoring newer non-video files and older
    // recordings. Fixture mtimes are relative to now so a real recording
    // already on the machine cannot win by accident. The folder follows
    // the platform video directory the app resolves: ~/Videos on Linux
    // and Windows, ~/Movies under the runner's isolated HOME on macOS.
    const videosDirectory =
      process.platform === "darwin"
        ? path.join(process.env.VIDCORD_E2E_ROOT, "app-data", "Movies")
        : path.join(os.homedir(), "Videos");
    const capturesDirectory = path.join(videosDirectory, "Captures");
    const createdDirectories = [];
    for (const directory of [videosDirectory, capturesDirectory]) {
      if (!existsSync(directory)) {
        mkdirSync(directory, { recursive: true });
        createdDirectories.push(directory);
      }
    }
    const olderRecording = path.join(capturesDirectory, "e2e-older-recording.mp4");
    const rootRecording = path.join(videosDirectory, "e2e-root-recording.mp4");
    const newestRecording = path.join(capturesDirectory, "e2e-recording.mp4");
    const nonVideoFile = path.join(capturesDirectory, "e2e-notes.txt");
    try {
      const now = Date.now();
      copyFileSync(sampleA, olderRecording);
      copyFileSync(sampleA, rootRecording);
      copyFileSync(sampleA, newestRecording);
      writeFileSync(nonVideoFile, "not a recording");
      utimesSync(
        olderRecording,
        new Date(now - 2 * 60 * 60 * 1000),
        new Date(now - 2 * 60 * 60 * 1000)
      );
      utimesSync(rootRecording, new Date(now - 60 * 60 * 1000), new Date(now - 60 * 60 * 1000));
      utimesSync(newestRecording, new Date(now + 5 * 60 * 1000), new Date(now + 5 * 60 * 1000));
      utimesSync(nonVideoFile, new Date(now + 10 * 60 * 1000), new Date(now + 10 * 60 * 1000));

      const found = await invokeTauri("find_latest_recording");
      assert.equal(found, newestRecording);
      await recordingButton.click();
      await browser.$(".loaded-file-card").waitForDisplayed({ timeout: 60_000 });
      await browser.waitUntil(async () => await browser.$(".compress-btn").isEnabled(), {
        timeout: 60_000,
        timeoutMsg: "The latest recording did not finish probing",
      });
      assert.match(await browser.$(".loaded-file-card").getText(), /e2e-recording\.mp4/);
      console.log("Desktop E2E: latest recording loaded from the Captures folder");
    } finally {
      for (const file of [olderRecording, rootRecording, newestRecording, nonVideoFile]) {
        rmSync(file, { force: true });
      }
      for (const directory of createdDirectories.reverse()) {
        try {
          rmSync(directory, { recursive: false });
        } catch {
          // Only remove directories this scenario created and left empty.
        }
      }
    }

    // A paste event carrying a video file stages it to a temp file and
    // loads it, exactly like a drop. The synthetic event mirrors the drop
    // helper: a plain Event with clipboardData defined on it.
    const tempDirectory = os.tmpdir();
    const stagedPattern = /^pasted-video-.*\.mp4$/;
    const stagedBefore = new Set(
      readdirSync(tempDirectory).filter((name) => stagedPattern.test(name))
    );
    const sampleBase64 = readFileSync(sampleA).toString("base64");
    await browser.execute((base64) => {
      const binary = atob(base64);
      const bytes = new Uint8Array(binary.length);
      for (let index = 0; index < binary.length; index += 1) {
        bytes[index] = binary.charCodeAt(index);
      }
      const file = new File([bytes], "pasted-clip.mp4", { type: "video/mp4" });
      const pasteEvent = new Event("paste", { bubbles: true, cancelable: true });
      Object.defineProperty(pasteEvent, "clipboardData", { value: { files: [file] } });
      document.body.dispatchEvent(pasteEvent);
    }, sampleBase64);
    await browser.$(".loaded-file-card").waitForDisplayed({ timeout: 60_000 });
    await browser.waitUntil(
      async () =>
        /pasted-video-.*\.mp4/.test(
          await browser.execute(
            () => document.querySelector(".loaded-file-card")?.textContent ?? ""
          )
        ),
      { timeout: 60_000, timeoutMsg: "The pasted video was not staged and loaded" }
    );
    await browser.waitUntil(async () => await browser.$(".compress-btn").isEnabled(), {
      timeout: 60_000,
      timeoutMsg: "The pasted video did not finish probing",
    });
    const stagedNames = readdirSync(tempDirectory).filter(
      (name) => stagedPattern.test(name) && !stagedBefore.has(name)
    );
    assert.equal(stagedNames.length, 1, "The paste should stage exactly one temp file");
    const stagedPath = path.join(tempDirectory, stagedNames[0]);
    assert.ok(existsSync(stagedPath), "The staged clipboard file should exist while loaded");
    console.log("Desktop E2E: pasted video staged to a temp file and loaded");

    // Switching to another video releases the staged temp file.
    await dropFiles([multiAudio]);
    await browser.waitUntil(
      async () =>
        (
          await browser.execute(
            () => document.querySelector(".loaded-file-card")?.textContent ?? ""
          )
        ).includes("multi-audio.mp4"),
      { timeout: 60_000, timeoutMsg: "The dropped video did not replace the pasted video" }
    );
    await browser.waitUntil(async () => !existsSync(stagedPath), {
      timeout: 30_000,
      timeoutMsg: "The staged clipboard file was not cleaned up after switching videos",
    });
    console.log("Desktop E2E: staged clipboard file cleaned up after switching videos");

    // The Paste Video button with nothing usable on the clipboard explains
    // itself instead of failing silently. Return to the start screen the
    // same way the corrupt-file scenario does. Skipped on Windows: the
    // button's fallback reads the clipboard through WebView2's
    // navigator.clipboard.read(), which can pend indefinitely under
    // automation there instead of resolving empty.
    if (process.platform !== "win32") {
      const corruptPath = path.join(outputDirectory, "paste-scenario-corrupt.mp4");
      writeFileSync(corruptPath, "this is not video data, only garbage bytes");
      await dropFiles([corruptPath]);
      await browser.waitUntil(
        async () =>
          (await browser.execute(() => document.body.textContent ?? "")).includes(
            "Error loading video"
          ),
        { timeout: 60_000, timeoutMsg: "The corrupt file did not surface a load error" }
      );
      await waitForDisplayed(".drop-zone");
      await dismissAllToasts();
      // Re-query: the drop zone remounted when the corrupt load reset it.
      await browser.$('button[aria-label="Paste a video from the clipboard"]').click();
      await browser.waitUntil(
        async () =>
          await browser.execute(() =>
            [...document.querySelectorAll(".toast")].some((toast) =>
              toast.textContent?.includes("Nothing to Paste")
            )
          ),
        { timeout: 30_000, timeoutMsg: "Paste Video with an empty clipboard showed no explanation" }
      );
      await dismissAllToasts();
      console.log("Desktop E2E: Paste Video button reports an empty clipboard");
    }
  });

  it("keeps the Linux X11 session responsive during repeated window and backend activity", async function () {
    if (process.platform !== "linux") return;
    for (let iteration = 0; iteration < 20; iteration += 1) {
      await Promise.all([
        invokeTauri("probe", { path: sampleA }),
        clickMode(iteration % 2 ? "Compress" : "Advanced"),
      ]);
    }
    await assertMainFits("X11 activity stress");
    assert.ok(await browser.execute(() => Boolean(document.querySelector(".app"))));
  });

  it("imports a video through the drop handler", async function () {
    this.timeout(12 * 60 * 1000);
    assert.ok(sampleA, "sample video fixture was not configured");
    await dropFiles([sampleA]);
    await browser.$(".loaded-file-card").waitForDisplayed({ timeout: 60_000 });
    await browser.waitUntil(async () => await browser.$(".compress-btn").isEnabled(), {
      timeout: 60_000,
      timeoutMsg: "The dropped sample video did not finish probing",
    });
    assert.match(await browser.$(".loaded-file-card").getText(), /sample-a\.mp4/);
    console.log("Desktop E2E: drop handler imported and probed the sample");
  });

  it("handles keyboard shortcuts", async function () {
    this.timeout(12 * 60 * 1000);
    await browser.waitUntil(async () => await browser.$(".compress-btn").isEnabled(), {
      timeout: 60_000,
      timeoutMsg: "No probed video was ready for the keyboard shortcut scenario",
    });

    // The trim time inputs only render in Advanced/Lossless Trim mode.
    await clickMode("Advanced");

    // Ctrl/Cmd+Z undoes a trim change, Ctrl/Cmd+Shift+Z redoes it.
    await commitTrimTime('input[aria-label="Trim start time"]', "2");
    const startInput = await browser.$('input[aria-label="Trim start time"]');
    await browser.waitUntil(async () => (await startInput.getValue()).includes("2.0"), {
      timeout: 10_000,
      timeoutMsg: "The trim start control did not commit 2 seconds",
    });
    await pressShortcut({ key: "z", ctrlKey: true });
    await browser.waitUntil(async () => (await startInput.getValue()).includes("0.0"), {
      timeout: 10_000,
      timeoutMsg: "Ctrl+Z did not undo the trim change",
    });
    await pressShortcut({ key: "z", ctrlKey: true, shiftKey: true });
    await browser.waitUntil(async () => (await startInput.getValue()).includes("2.0"), {
      timeout: 10_000,
      timeoutMsg: "Ctrl+Shift+Z did not redo the trim change",
    });
    console.log("Desktop E2E: trim undo/redo keyboard shortcuts");

    // Ctrl/Cmd+Shift+S captures a snapshot through the save dialog mock.
    const snapshotPath = path.join(outputDirectory, "desktop-shortcut-snapshot.png");
    await setTauriDialogMocks([[]], [[snapshotPath]]);
    const pngBefore = fileSet(outputDirectory, ".png");
    await pressShortcut({ key: "S", ctrlKey: true, shiftKey: true });
    await browser.waitUntil(
      async () => {
        const snapshotError = await browser.$(".toast.toast-error");
        if (await snapshotError.isDisplayed()) throw new Error(await snapshotError.getText());
        return newOutputs(outputDirectory, pngBefore, ".png").length >= 1;
      },
      { timeout: 60_000, timeoutMsg: "The snapshot shortcut did not produce a PNG" }
    );
    assertPngOutput(newestOutput(outputDirectory, pngBefore, ".png"));
    console.log("Desktop E2E: snapshot keyboard shortcut");
  });

  it("keeps keyboard focus on the preview play and stop control", async function () {
    this.timeout(12 * 60 * 1000);
    // Runs after the keyboard scenario with the sample still loaded. The
    // play/stop control is a single button whose label swaps, so toggling
    // playback must not drop keyboard focus the way the old pair of
    // separate Play and Stop buttons did when one replaced the other.
    await browser.waitUntil(async () => await browser.$(".compress-btn").isEnabled(), {
      timeout: 60_000,
      timeoutMsg: "No probed video was ready for the focus scenario",
    });
    await browser.waitUntil(
      async () =>
        await browser.execute(() => {
          const video = document.querySelector("video");
          return Boolean(video) && video.readyState >= 2;
        }),
      { timeout: 60_000, timeoutMsg: "The preview video never became ready" }
    );
    // The overlay button is transparent until the pane is hovered or
    // focus-within, so focus it by script first (which is also the state
    // under test); focus-within then makes it clickable.
    const activeControlLabel = () =>
      browser.execute(() => document.activeElement?.getAttribute("aria-label"));
    await browser.execute(() => {
      document.querySelector('button[aria-label="Play trim segment"]')?.focus();
    });
    assert.equal(await activeControlLabel(), "Play trim segment");
    await browser.$('button[aria-label="Play trim segment"]').click();
    await browser.waitUntil(
      async () =>
        await browser.execute(() =>
          Boolean(document.querySelector('button[aria-label="Stop playback"]'))
        ),
      { timeout: 60_000, timeoutMsg: "Playback did not start" }
    );
    assert.equal(
      await activeControlLabel(),
      "Stop playback",
      "Focus should stay on the play/stop control when playback starts"
    );
    await browser.$('button[aria-label="Stop playback"]').click();
    await browser.waitUntil(
      async () =>
        await browser.execute(() =>
          Boolean(document.querySelector('button[aria-label="Play trim segment"]'))
        ),
      { timeout: 60_000, timeoutMsg: "Playback did not stop" }
    );
    assert.equal(
      await activeControlLabel(),
      "Play trim segment",
      "Focus should stay on the play/stop control when playback stops"
    );
    console.log("Desktop E2E: play/stop control keeps keyboard focus");
  });

  it("checks for updates against the release feed", async function () {
    this.timeout(12 * 60 * 1000);
    // The release feed needs network; retry transient failures.
    const checkForUpdates = async (currentVersion) => {
      let lastError;
      for (let attempt = 1; attempt <= 3; attempt += 1) {
        try {
          return await invokeTauri("check_for_updates", { currentVersion });
        } catch (error) {
          lastError = error;
          console.log(
            `Desktop E2E: update check attempt ${attempt} failed: ${String(error).slice(0, 120)}`
          );
          await browser.pause(2000 * attempt);
        }
      }
      throw lastError;
    };
    const outdated = await checkForUpdates("0.0.1");
    assert.equal(outdated.update_available, true);
    // E2E builds mock the release feed deterministically (see fetch_latest_release).
    assert.equal(outdated.latest_version, "v99.99.99");
    assert.equal(outdated.release_url, "https://github.com/cyroz1/vidcord/releases/tag/v99.99.99");
    assert.equal(typeof outdated.installer_available, "boolean");
    console.log("Desktop E2E: update check found", outdated.latest_version);

    const { version } = JSON.parse(
      readFileSync(new URL("../../package.json", import.meta.url), "utf8")
    );
    const current = await checkForUpdates(version);
    assert.equal(typeof current.update_available, "boolean");
    console.log("Desktop E2E: update check shape for the current version");
  });

  it("delivers a system notification command without throwing", async function () {
    this.timeout(12 * 60 * 1000);
    const delivered = await invokeTauri("send_system_notification", {
      title: "Vidcord E2E",
      body: "notification smoke test",
    });
    assert.equal(typeof delivered, "boolean");
    console.log("Desktop E2E: system notification command resolved:", delivered);
  });

  it("reports FFmpeg availability and install status", async function () {
    this.timeout(12 * 60 * 1000);
    assert.equal(await invokeTauri("check_ffmpeg_available", {}), true);
    const install = await invokeTauri("install_ffmpeg_dependency", {
      opts: { allow_privileged: false },
    });
    assert.equal(install.status, "already_available");
    const dropZoneVisible = await browser
      .$(".drop-zone")
      .isDisplayed()
      .catch(() => false);
    const cardVisible = await browser
      .$(".loaded-file-card")
      .isDisplayed()
      .catch(() => false);
    assert.ok(
      dropZoneVisible || cardVisible,
      "Expected the import UI without an FFmpeg-missing state"
    );
    console.log("Desktop E2E: FFmpeg available, no missing-binary UI");
  });

  it("syncs the native window theme", async function () {
    this.timeout(12 * 60 * 1000);
    await invokeTauri("sync_native_window_theme", { dark: true });
    await invokeTauri("sync_native_window_theme", { dark: false });
    const theme = await browser.execute(() => {
      const query = window.matchMedia("(prefers-color-scheme: dark)");
      const lightRule = Array.from(document.styleSheets).some((sheet) => {
        try {
          return Array.from(sheet.cssRules).some(
            (rule) =>
              rule instanceof CSSMediaRule &&
              rule.media.mediaText.includes("prefers-color-scheme: light") &&
              rule.cssText.includes("--bg")
          );
        } catch {
          return false;
        }
      });
      return {
        queryWorks: query.media === "(prefers-color-scheme: dark)",
        darkMatches: query.matches,
        bgVar: getComputedStyle(document.documentElement).getPropertyValue("--bg").trim(),
        lightRuleSetsBg: lightRule,
      };
    });
    assert.ok(theme.queryWorks, "The prefers-color-scheme media query is not functional");
    assert.ok(theme.bgVar.length > 0, "Expected the --bg theme variable to be set");
    assert.ok(theme.lightRuleSetsBg, "Expected a light-mode rule overriding --bg");
    console.log("Desktop E2E: native theme bridge and CSS theme wiring");
  });

  it("exercises completion-action commands", async function () {
    this.timeout(12 * 60 * 1000);
    const target = path.join(outputDirectory, "completion-action-target.txt");
    writeFileSync(target, "completion action probe");

    // Missing files are rejected with a clear validation error.
    const missingError = await invokeTauri("copy_file_to_clipboard", {
      path: path.join(outputDirectory, "does-not-exist.mp4"),
    }).then(
      () => null,
      (error) => String(error)
    );
    assert.ok(
      missingError?.includes("no longer available"),
      `Expected a validation error for a missing file, got: ${missingError}`
    );

    // A real file reaches the platform clipboard path. Whether the copy
    // succeeds depends on the CI environment providing a clipboard provider.
    const copyError = await invokeTauri("copy_file_to_clipboard", { path: target }).then(
      () => null,
      (error) => String(error)
    );
    assert.ok(
      !copyError || !copyError.includes("no longer available"),
      `Clipboard copy failed input validation unexpectedly: ${copyError}`
    );
    console.log(
      "Desktop E2E: copy-to-clipboard",
      copyError ? `unavailable in CI (${copyError})` : "succeeded"
    );

    // Revealing opens the OS file manager; the desktop command timeout bounds it.
    const revealError = await invokeTauri("show_in_file_explorer", { path: target }).then(
      () => null,
      (error) => String(error)
    );
    console.log(
      "Desktop E2E: reveal-in-explorer",
      revealError ? `returned: ${revealError}` : "succeeded"
    );
  });

  it("merges selected audio tracks into one stream on export", async function () {
    this.timeout(12 * 60 * 1000);
    const multiAudio = process.env.VIDCORD_E2E_MULTI_AUDIO;
    assert.ok(multiAudio, "multi-track audio fixture was not configured");
    mkdirSync(outputDirectory, { recursive: true });
    mkdirSync(artifactsDirectory, { recursive: true });

    await setTauriDialogMocks([outputDirectory], []);
    const outputSelect = await browser.$("#output-destination-select");
    await outputSelect.selectByAttribute("value", "custom");
    await browser.waitUntil(async () => (await outputSelect.getValue()) === "custom", {
      timeout: 60_000,
      timeoutMsg: "The output destination did not switch to the custom folder option",
    });

    await dropFiles([multiAudio]);
    await browser.$(".loaded-file-card").waitForDisplayed({ timeout: 60_000 });
    await browser.waitUntil(async () => await browser.$(".compress-btn").isEnabled(), {
      timeout: 60_000,
      timeoutMsg: "The multi-track sample did not finish probing",
    });
    assert.match(await browser.$(".loaded-file-card").getText(), /multi-audio\.mp4/);
    await clickMode("Advanced");

    // The workflow scenario leaves a 0.5 MB Advanced target size behind.
    // A capped export may legitimately fail to reach it (five audio
    // streams have a floor size that varies by encoder build, and the
    // export then produces no file), so clear it: both merge exports run
    // at the source bitrate, like the web merge test.
    await browser.execute(() => {
      const label = [...document.querySelectorAll("label")].find((candidate) =>
        candidate.textContent?.replace(/\s+/g, " ").trim().startsWith("Size (MB)")
      );
      const input = label?.querySelector("input");
      if (!input) return;
      const setter = Object.getOwnPropertyDescriptor(
        window.HTMLInputElement.prototype,
        "value"
      )?.set;
      setter?.call(input, "");
      input.dispatchEvent(new Event("input", { bubbles: true }));
      input.dispatchEvent(new Event("change", { bubbles: true }));
    });
    await browser.waitUntil(
      async () => (await browser.$(".compress-btn").getText()).includes("Compress Video"),
      { timeout: 30_000, timeoutMsg: "The Advanced target size did not clear" }
    );

    const openAudioSettings = async () => {
      await browser.$('button[aria-label$="open audio settings"]').click();
      const dialog = await browser.$('[role="dialog"][aria-label="Audio settings"]');
      await dialog.waitForDisplayed();
      return dialog;
    };

    // Select every track and merge them: the pop-up budgets one stream and
    // the export must contain exactly one audio stream.
    let audioDialog = await openAudioSettings();
    let audioChecks = await audioDialog.$$('input[type="checkbox"]');
    const selectAllLabel = await audioDialog.$(".audio-track-select-all span");
    if ((await selectAllLabel.getText()).trim() === "Select all tracks") {
      await audioChecks[3].click();
    }
    audioChecks = await audioDialog.$$('input[type="checkbox"]');
    if (!(await audioChecks[2].isSelected())) await audioChecks[2].click();
    assert.equal(await audioChecks[2].isSelected(), true);
    const mergedFooter = await browser.$(".audio-track-popup-footer").getText();
    assert.match(mergedFooter, /5 selected/);
    assert.match(mergedFooter, /merged into one track/);
    assert.match(mergedFooter, /reserves 128 kbps/);
    await browser.saveScreenshot(path.join(artifactsDirectory, "desktop-merge-audio-tracks.png"));
    await browser.$('button[aria-label="Close audio settings"]').click();

    const mergedBefore = fileSet(outputDirectory, ".mp4");
    await startExport(mergedBefore, outputDirectory, ".mp4");
    const mergedPath = newestOutput(outputDirectory, mergedBefore, ".mp4");
    const merged = assertVideoOutput(mergedPath, { minDuration: 5, maxDuration: 7 });
    assert.equal(merged.video.codec_name, "h264");
    assert.equal(merged.audio?.codec_name, "aac");
    assert.equal(merged.audioCount, 1, "Merged export should contain one audio stream");
    console.log("Desktop E2E: merged audio export verified");

    // Turning merge back off keeps the same selection as separate streams.
    audioDialog = await openAudioSettings();
    audioChecks = await audioDialog.$$('input[type="checkbox"]');
    assert.equal(await audioChecks[2].isSelected(), true);
    await audioChecks[2].click();
    audioChecks = await audioDialog.$$('input[type="checkbox"]');
    assert.equal(await audioChecks[2].isSelected(), false);
    await browser.$('button[aria-label="Close audio settings"]').click();

    const separateBefore = fileSet(outputDirectory, ".mp4");
    await startExport(separateBefore, outputDirectory, ".mp4");
    const separatePath = newestOutput(outputDirectory, separateBefore, ".mp4");
    const separate = assertVideoOutput(separatePath, { minDuration: 5, maxDuration: 7 });
    assert.equal(separate.audioCount, 5, "Separate export should keep every selected stream");
    console.log("Desktop E2E: separate audio export verified");
  });

  it("snaps lossless trims to the current file's keyframes after switching files", async function () {
    this.timeout(12 * 60 * 1000);
    assert.ok(sampleA, "sample video fixture was not configured");
    mkdirSync(outputDirectory, { recursive: true });
    mkdirSync(artifactsDirectory, { recursive: true });

    // A sparse-keyframe fixture: keyframes only at 0s, 3s, and 6s, so a
    // 1s-4s trim must snap outward to 0s-6s for a stream-copy export.
    const fixtureDirectory = path.join(outputDirectory, "keyframe-fixtures");
    mkdirSync(fixtureDirectory, { recursive: true });
    const sparsePath = path.join(fixtureDirectory, "sparse-keyframes.mp4");
    execFileSync(
      "ffmpeg",
      [
        "-hide_banner",
        "-loglevel",
        "error",
        "-y",
        "-f",
        "lavfi",
        "-i",
        "testsrc2=duration=9:size=320x180:rate=30",
        "-f",
        "lavfi",
        "-i",
        "sine=frequency=440:duration=9",
        "-map",
        "0:v:0",
        "-map",
        "1:a:0",
        "-c:v",
        "libx264",
        "-preset",
        "ultrafast",
        "-crf",
        "30",
        "-pix_fmt",
        "yuv420p",
        "-g",
        "90",
        "-keyint_min",
        "90",
        "-sc_threshold",
        "0",
        "-c:a",
        "aac",
        "-b:a",
        "64k",
        sparsePath,
      ],
      { stdio: "pipe" }
    );

    await setTauriDialogMocks([outputDirectory], []);
    const outputSelect = await browser.$("#output-destination-select");
    await outputSelect.selectByAttribute("value", "custom");
    await browser.waitUntil(async () => (await outputSelect.getValue()) === "custom", {
      timeout: 60_000,
      timeoutMsg: "The output destination did not switch to the custom folder option",
    });

    // Control: on the dense-keyframe sample (one keyframe per second) a
    // mid-GOP request snaps to the surrounding 1s and 4s keyframes. (The
    // values sit between keyframes so the snap direction is unambiguous;
    // an end time typed exactly on a keyframe is a separate pre-existing
    // rounding behavior of the slider conversion, unchanged by 7.9.)
    await dropFiles([sampleA]);
    await browser.$(".loaded-file-card").waitForDisplayed({ timeout: 60_000 });
    await browser.waitUntil(async () => await browser.$(".compress-btn").isEnabled(), {
      timeout: 60_000,
      timeoutMsg: "The sample did not finish probing",
    });
    await clickMode("Lossless Trim");
    await waitForLosslessProbe();
    console.log(
      "Desktop E2E: lossless state before trim commit:",
      JSON.stringify(
        await browser.execute(() => {
          const start = document.querySelector('input[aria-label="Trim start time"]');
          const status = document.querySelector(".trim-lossless-status");
          return {
            startDisabled: start?.disabled ?? null,
            startValue: start?.value ?? null,
            activeElement: document.activeElement?.getAttribute("aria-label") ?? null,
            statusText: status?.textContent?.trim() ?? null,
            statusTitle: status?.getAttribute("title") ?? null,
            selectionMeta:
              document.querySelector(".trim-selection-meta")?.textContent?.trim() ?? null,
          };
        })
      )
    );
    await commitTrimTimeUntil('input[aria-label="Trim start time"]', "1.2", "1.0");
    await commitTrimTimeUntil('input[aria-label="Trim end time"]', "3.5", "4.0");
    console.log("Desktop E2E: dense-keyframe trim snapped to 1s and 4s");

    // Switching files must not reuse the previous file's keyframes: a
    // 1s-4s request snaps outward to the sparse file's 0s and 6s
    // keyframes, and the export is the snapped 6s stream copy.
    await dropFiles([sparsePath]);
    await browser.waitUntil(
      async () =>
        (
          await browser.execute(
            () => document.querySelector(".loaded-file-card")?.textContent ?? ""
          )
        ).includes("sparse-keyframes.mp4"),
      { timeout: 60_000, timeoutMsg: "The sparse-keyframe file did not load" }
    );
    await browser.waitUntil(async () => await browser.$(".compress-btn").isEnabled(), {
      timeout: 60_000,
      timeoutMsg: "The sparse-keyframe file did not finish probing",
    });
    // The trim reset to the full 9s range (with the inputs enabled) proves
    // the new file's probe (and its keyframe list) landed before the trim
    // commits below are snapped.
    const sparseEndInput = await browser.$('input[aria-label="Trim end time"]');
    await browser.waitUntil(
      async () =>
        (await sparseEndInput.getValue()).includes("9.0") &&
        (await browser.execute(() => {
          const start = document.querySelector('input[aria-label="Trim start time"]');
          const end = document.querySelector('input[aria-label="Trim end time"]');
          return Boolean(start && end && !start.disabled && !end.disabled);
        })),
      { timeout: 60_000, timeoutMsg: "The trim did not reset to the sparse file's full range" }
    );
    await waitForLosslessProbe();
    await commitTrimTimeUntil('input[aria-label="Trim start time"]', "1", "0.0");
    await commitTrimTimeUntil('input[aria-label="Trim end time"]', "4", "6.0");
    console.log("Desktop E2E: lossless trim snapped to the new file's keyframes");

    const sparseBefore = fileSet(outputDirectory, ".mp4");
    await startExport(sparseBefore, outputDirectory, ".mp4");
    const snappedPath = newestOutput(outputDirectory, sparseBefore, ".mp4");
    const snapped = assertLosslessOutput(snappedPath, { minDuration: 5.5, maxDuration: 6.6 });
    assert.equal(snapped.audio?.codec_name, "aac");
    console.log("Desktop E2E: snapped lossless export verified");
  });
});

async function invokeTauri(command, args = {}) {
  return browser.execute(
    (cmd, cmdArgs) => {
      const tauri = window.__TAURI__;
      if (!tauri?.core?.invoke) throw new Error("Tauri invoke bridge is not available");
      return tauri.core.invoke(cmd, cmdArgs);
    },
    command,
    args
  );
}

export async function dropFiles(paths) {
  const target = await browser.execute((dropPaths) => {
    const zone =
      document.querySelector(".drop-zone") ?? document.querySelector(".loaded-file-card");
    if (!zone) return null;
    const files = dropPaths.map((filePath) => ({
      path: filePath,
      name: String(filePath).split(/[\\/]/).pop() ?? String(filePath),
    }));
    const dropEvent = new Event("drop", { bubbles: true, cancelable: true });
    Object.defineProperty(dropEvent, "dataTransfer", { value: { files } });
    zone.dispatchEvent(dropEvent);
    return zone.className;
  }, paths);
  assert.ok(target, "No drop target was visible for the synthetic drop");
}

async function pressShortcut(eventInit) {
  await browser.execute((init) => {
    window.dispatchEvent(
      new KeyboardEvent("keydown", { ...init, bubbles: true, cancelable: true })
    );
  }, eventInit);
}

export async function clickMode(name) {
  const buttons = await browser.$$(".workflow-mode-selector button");
  for (const button of buttons) {
    if ((await button.getText()).trim() === name) {
      await button.click();
      return;
    }
  }
  throw new Error(`Could not find export mode: ${name}`);
}

async function assertMainFits(label) {
  let lastMetrics;
  await browser
    .waitUntil(
      async () => {
        lastMetrics = await browser.execute(async () => {
          const app = document.querySelector(".app");
          const area = document.querySelector(".scroll-area");
          if (!app || !area) return null;
          const appHeight = app.getBoundingClientRect().height;
          const oldWidth = app.style.width;
          app.style.width = "min-content";
          const minimumWidth = Math.ceil(
            Math.max(app.getBoundingClientRect().width, app.scrollWidth)
          );
          app.style.width = oldWidth;
          const selectors = [
            ".file-section",
            ".workflow-mode-selector",
            ".settings-row",
            ".preview-pane",
            ".trim-section",
            ".batch-queue",
            ".batch-trim-settings",
            ".output-options",
            ".export-summary",
            ".compress-btn",
            ".progress-section",
            ".footer",
          ];
          const clippedValues = [...document.querySelectorAll(".sized-select")].flatMap(
            (wrapper) => {
              const select = wrapper.querySelector("select");
              const text = wrapper.querySelector("span");
              if (!select || !text) return [];
              const actual = getComputedStyle(select);
              const measured = getComputedStyle(text);
              return text.scrollWidth > select.clientWidth + 1 ||
                actual.fontSize !== measured.fontSize
                ? [select.selectedOptions[0]?.textContent]
                : [];
            }
          );
          const outside = selectors.flatMap((selector) =>
            [...document.querySelectorAll(selector)].flatMap((element) => {
              const rect = element.getBoundingClientRect();
              if (!rect.width || !rect.height) return [];
              return rect.left < -1 ||
                rect.top < -1 ||
                rect.right > innerWidth + 1 ||
                rect.bottom > innerHeight + 1
                ? [
                    {
                      selector,
                      left: rect.left,
                      top: rect.top,
                      right: rect.right,
                      bottom: rect.bottom,
                    },
                  ]
                : [];
            })
          );
          const clippedControls = [
            ...app.querySelectorAll("button, input, select, textarea, a[href]"),
          ]
            .filter((element) => {
              const style = getComputedStyle(element);
              const rect = element.getBoundingClientRect();
              return (
                rect.width > 0 &&
                rect.height > 0 &&
                style.visibility === "visible" &&
                Number(style.opacity) > 0 &&
                !element.closest("[hidden], [inert]")
              );
            })
            .flatMap((element) => {
              const rect = element.getBoundingClientRect();
              if (
                rect.left < -1 ||
                rect.top < -1 ||
                rect.right > innerWidth + 1 ||
                rect.bottom > innerHeight + 1
              ) {
                return [
                  element.getAttribute("aria-label") ||
                    element.textContent?.trim() ||
                    element.tagName,
                ];
              }
              for (
                let parent = element.parentElement;
                parent && parent !== app;
                parent = parent.parentElement
              ) {
                const style = getComputedStyle(parent);
                const box = parent.getBoundingClientRect();
                const clipsX = ["hidden", "clip", "scroll", "auto"].includes(style.overflowX);
                const clipsY = ["hidden", "clip", "scroll", "auto"].includes(style.overflowY);
                if (
                  (clipsX && (rect.left < box.left - 1 || rect.right > box.right + 1)) ||
                  (clipsY && (rect.top < box.top - 1 || rect.bottom > box.bottom + 1))
                ) {
                  return [
                    element.getAttribute("aria-label") ||
                      element.textContent?.trim() ||
                      element.tagName,
                  ];
                }
              }
              return [];
            });
          const overlaps = [
            ...app.querySelectorAll(".workflow-mode-selector, .pagination, .batch-queue-controls"),
          ].flatMap((group) => {
            const controls = [...group.querySelectorAll("button, input")].filter((control) => {
              const rect = control.getBoundingClientRect();
              return (
                rect.width > 0 &&
                rect.height > 0 &&
                getComputedStyle(control).visibility === "visible"
              );
            });
            return controls.flatMap((control, index) => {
              const a = control.getBoundingClientRect();
              return controls.slice(index + 1).flatMap((other) => {
                const b = other.getBoundingClientRect();
                return Math.min(a.right, b.right) - Math.max(a.left, b.left) > 1 &&
                  Math.min(a.bottom, b.bottom) - Math.max(a.top, b.top) > 1
                  ? [
                      `${control.textContent?.trim() || control.getAttribute("aria-label")} / ${other.textContent?.trim() || other.getAttribute("aria-label")}`,
                    ]
                  : [];
              });
            });
          });
          const nativeWindow = window.__TAURI__.window.getCurrentWindow();
          const [outer, position, monitor] = await Promise.all([
            nativeWindow.outerSize().catch(() => null),
            nativeWindow.outerPosition().catch(() => null),
            window.__TAURI__.window.currentMonitor().catch(() => null),
          ]);
          return {
            viewport: [innerWidth, innerHeight],
            app: [app.scrollWidth, app.scrollHeight],
            minimum: [minimumWidth, Math.ceil(appHeight)],
            area: [area.clientWidth, area.scrollWidth, area.clientHeight, area.scrollHeight],
            outside,
            clippedValues,
            clippedControls,
            overlaps,
            screen:
              outer && position && monitor ? { outer, position, workArea: monitor.workArea } : null,
          };
        });
        return Boolean(
          lastMetrics &&
          lastMetrics.outside.length === 0 &&
          lastMetrics.clippedValues.length === 0 &&
          lastMetrics.clippedControls.length === 0 &&
          lastMetrics.overlaps.length === 0 &&
          lastMetrics.app[1] <= lastMetrics.viewport[1] + 1 &&
          lastMetrics.minimum[0] <= lastMetrics.viewport[0] + 1 &&
          // Native window managers can round or enforce a slightly larger
          // client height even when every control fits without clipping.
          lastMetrics.viewport[1] - lastMetrics.minimum[1] <= 24 &&
          (!lastMetrics.screen ||
            (lastMetrics.screen.outer.width <= lastMetrics.screen.workArea.size.width &&
              lastMetrics.screen.outer.height <= lastMetrics.screen.workArea.size.height &&
              lastMetrics.screen.position.x >= lastMetrics.screen.workArea.position.x &&
              lastMetrics.screen.position.y >= lastMetrics.screen.workArea.position.y &&
              lastMetrics.screen.position.x + lastMetrics.screen.outer.width <=
                lastMetrics.screen.workArea.position.x + lastMetrics.screen.workArea.size.width &&
              lastMetrics.screen.position.y + lastMetrics.screen.outer.height <=
                lastMetrics.screen.workArea.position.y +
                  lastMetrics.screen.workArea.size.height)) &&
          lastMetrics.area[3] <= lastMetrics.area[2] + 1
        );
      },
      { timeout: 20_000, timeoutMsg: `${label} did not fit the desktop WebView` }
    )
    .catch(async (error) => {
      // Capture the two layout probes only on failure. This distinguishes an
      // undersized work area from a bad compact-layout measurement on native
      // WebViews, without adding clone work to every successful test poll.
      const probes = await browser.execute(() => {
        const app = document.querySelector(".app");
        if (!app) return null;
        const measure = (compact, width) => {
          const copy = app.cloneNode(true);
          copy.style.cssText = `position:fixed;left:-10000px;top:0;visibility:hidden;pointer-events:none;width:${width}`;
          copy.toggleAttribute("data-compact-height", compact);
          copy.toggleAttribute("data-compact-narrow", compact);
          for (const element of copy.querySelectorAll(
            "video, audio, .feedback-dialog[role=dialog], .encoders-dialog[role=dialog], .update-modal, .audio-track-popup, .trim-options-panel, .encoder-options, .toast-container"
          )) {
            if (element.matches("video, audio")) element.removeAttribute("src");
            else element.remove();
          }
          document.body.appendChild(copy);
          for (const wrapper of copy.querySelectorAll(".sized-select")) {
            const select = wrapper.querySelector("select");
            const span = wrapper.querySelector("span");
            if (!select || !span) continue;
            const style = getComputedStyle(select);
            for (const property of [
              "fontFamily",
              "fontSize",
              "fontStyle",
              "fontWeight",
              "lineHeight",
              "letterSpacing",
              "padding",
            ]) {
              span.style[property] = style[property];
            }
          }
          const rect = copy.getBoundingClientRect();
          const result = {
            width: Math.ceil(Math.max(rect.width, copy.scrollWidth)),
            height: Math.ceil(Math.max(rect.height, copy.scrollHeight)),
          };
          copy.remove();
          return result;
        };
        return {
          scale: window.devicePixelRatio,
          compact: app.hasAttribute("data-compact-narrow"),
          tight: app.hasAttribute("data-compact-tight"),
          normal: measure(false, "460px"),
          compactMinimum: measure(true, "min-content"),
          compactAtViewport: measure(true, `${window.innerWidth}px`),
        };
      });
      throw new Error(
        `${error.message}; layout: ${JSON.stringify(lastMetrics)}; probes: ${JSON.stringify(probes)}`
      );
    });
}

async function assertOverlayFits(selector) {
  let lastMetrics;
  await browser
    .waitUntil(
      async () => {
        lastMetrics = await browser.execute((query) => {
          const element = document.querySelector(query);
          if (!element) return null;
          const rect = element.getBoundingClientRect();
          return {
            left: rect.left,
            top: rect.top,
            right: rect.right,
            bottom: rect.bottom,
            width: innerWidth,
            height: innerHeight,
          };
        }, selector);
        return Boolean(
          lastMetrics &&
          lastMetrics.left >= -1 &&
          lastMetrics.top >= -1 &&
          lastMetrics.right <= lastMetrics.width + 1 &&
          lastMetrics.bottom <= lastMetrics.height + 1
        );
      },
      { timeout: 20_000, timeoutMsg: `${selector} did not fit the desktop WebView` }
    )
    .catch((error) => {
      throw new Error(`${error.message}; overlay: ${JSON.stringify(lastMetrics)}`);
    });
}

async function setTauriDialogMocks(openResults, saveResults) {
  await browser.waitUntil(
    async () => await browser.execute(() => typeof window.__VIDCORD_E2E_DIALOGS__ === "object"),
    { timeout: 30_000, timeoutMsg: "The E2E Tauri invoke bridge did not initialize" }
  );
  await browser.execute(
    ({ openResults: opens, saveResults: saves }) => {
      const openQueue = [...opens];
      const saveQueue = [...saves];
      window.__VIDCORD_E2E_DIALOGS__.openQueue = openQueue;
      window.__VIDCORD_E2E_DIALOGS__.saveQueue = saveQueue;
    },
    { openResults, saveResults }
  );
}

export async function selectedMode() {
  const active = await browser.$('.workflow-mode-selector button[aria-pressed="true"]');
  return (await active.getText()).trim();
}

async function selectLabel(labelText, selector) {
  return labeledControl(labelText, selector);
}

async function labeledControl(labelText, selector) {
  const labels = await browser.$$("label");
  for (const label of labels) {
    const text = (await label.getText()).replace(/\s+/g, " ").trim();
    if (text === labelText || text.startsWith(labelText)) return label.$(selector);
  }
  throw new Error(`Could not find ${selector} for label ${labelText}`);
}

async function setTrimRange(start, end) {
  const startInput = await browser.$('input[aria-label="Trim start time"]');
  const endInput = await browser.$('input[aria-label="Trim end time"]');
  await commitTrimTime('input[aria-label="Trim start time"]', start);
  await browser.waitUntil(async () => (await startInput.getValue()).includes(`${start}.0`), {
    timeout: 10_000,
    timeoutMsg: `The trim start control did not commit ${start} seconds`,
  });
  await commitTrimTime('input[aria-label="Trim end time"]', end);
  await browser.waitUntil(async () => (await endInput.getValue()).includes(`${end}.0`), {
    timeout: 10_000,
    timeoutMsg: `The trim end control did not commit ${end} seconds`,
  });
  const expectedDuration = (Number(end) - Number(start)).toFixed(1);
  await browser.waitUntil(
    async () => (await browser.$(".trim-selection-meta").getText()).startsWith(expectedDuration),
    {
      timeout: 10_000,
      timeoutMsg: `The trim selection did not update to ${expectedDuration} seconds`,
    }
  );
}

/**
 * Wait until the lossless keyframe probe for the current file has landed.
 * Committing a trim while the probe is in flight is fragile: interacting
 * with the trim controls can supersede the probe, and the snap only
 * exists once the keyframes arrive. The status pill reads "Finding
 * keyframes…" while probing and "Keyframe aligned" once the info lands;
 * require the aligned state to hold across several polls so the brief
 * pre-probe frame (which also reads aligned) cannot pass.
 */
async function waitForLosslessProbe(timeoutMs = 60_000) {
  const deadline = Date.now() + timeoutMs;
  let alignedPolls = 0;
  let lastStatus = "";
  while (Date.now() < deadline) {
    const status = await browser.execute(() => {
      const el = document.querySelector(".trim-lossless-status");
      return el
        ? { text: el.textContent?.trim() ?? "", title: el.getAttribute("title") ?? "" }
        : null;
    });
    if (status) {
      lastStatus = status.text;
      if (status.text === "Unavailable") {
        throw new Error(`Lossless keyframe discovery failed: ${status.title}`);
      }
      if (status.text === "Keyframe aligned") {
        alignedPolls += 1;
        if (alignedPolls >= 6) return;
      } else {
        alignedPolls = 0;
      }
    }
    await browser.pause(250);
  }
  throw new Error(`The lossless keyframe probe did not land (last status: "${lastStatus}")`);
}

/**
 * Type a trim time with real keyboard input and commit it with Enter. The
 * synthetic focus/blur commit used elsewhere never fires the input's blur
 * handler in WebView2 when the app window has not taken OS focus, leaving
 * the typed text as an uncommitted draft; real typing plus the input's own
 * Enter-to-blur path commits on every platform.
 */
async function typeTrimTime(selector, time) {
  const input = await browser.$(selector);
  await input.click();
  await input.setValue(String(time));
  // The input commits on Enter through its own keydown handler, which
  // blurs the element itself; dispatch that keydown the same way the
  // keyboard-shortcut scenario dispatches its keys.
  await browser.execute((inputSelector) => {
    const el = document.querySelector(inputSelector);
    if (!(el instanceof HTMLInputElement)) {
      throw new Error(`Missing trim time input: ${inputSelector}`);
    }
    el.dispatchEvent(
      new KeyboardEvent("keydown", { key: "Enter", code: "Enter", bubbles: true, cancelable: true })
    );
  }, selector);
  await browser.pause(250);
  // In WebView2 the dispatched Enter does not blur the input, leaving the
  // typed text as an uncommitted draft; a real click on the inert status
  // pill moves DOM focus for real and commits through the blur handler.
  try {
    await browser.$(".trim-lossless-status").click();
  } catch {
    // The settle poll in commitTrimTimeUntil reports a commit that never lands.
  }
  await browser.pause(250);
}

/**
 * Commit a trim time and keep re-committing until the value sticks. When a
 * file's lossless keyframe probe lands after the commit (slower ffprobe
 * spawns on Windows), the app resets the trim to the full range, which
 * would silently undo a commit that raced it; the snapped value only
 * settles once the probe has landed.
 */
async function commitTrimTimeUntil(selector, time, expected, timeoutMs = 90_000) {
  const input = await browser.$(selector);
  const deadline = Date.now() + timeoutMs;
  let lastValue = "";
  while (Date.now() < deadline) {
    await typeTrimTime(selector, time);
    const settleDeadline = Math.min(Date.now() + 5_000, deadline);
    while (Date.now() < settleDeadline) {
      lastValue = await input.getValue();
      if (lastValue.includes(expected)) return;
      await browser.pause(200);
    }
  }
  throw new Error(
    `Trim commit ${selector} = ${time} did not settle on "${expected}" (last value: "${lastValue}")`
  );
}

async function commitTrimTime(selector, time) {
  await browser.execute(
    (inputSelector, value) => {
      const input = document.querySelector(inputSelector);
      if (!(input instanceof HTMLInputElement)) {
        throw new Error(`Missing trim time input: ${inputSelector}`);
      }
      input.focus();
      Object.getOwnPropertyDescriptor(HTMLInputElement.prototype, "value").set.call(input, value);
      input.dispatchEvent(new Event("input", { bubbles: true }));
      input.dispatchEvent(new Event("change", { bubbles: true }));
      input.blur();
    },
    selector,
    String(time)
  );
}

async function exerciseTrimToolbar() {
  const loop = await browser.$('button[aria-label="Loop trim playback"]');
  await loop.click();
  assert.equal(await loop.getAttribute("aria-pressed"), "true");
  await loop.click();
  await browser.$('button[aria-label="Undo trim"]').click();
  await browser.$('button[aria-label="Redo trim"]').click();
  await browser.$('button[aria-label="More trim options"]').click();
  await browser.$('[role="dialog"][aria-label="More trim options"]').waitForDisplayed();
  await (
    await browser.$('select[aria-label="Timeline snap interval"]')
  ).selectByAttribute("value", "0.5");
  await browser.$('button[aria-label="Zoom timeline in"]').click();
  await browser.$('button[aria-label="Reset timeline zoom to 1x"]').click();
  const timeLabels = await browser.$(
    'button[aria-label="Show timeline times as hours, minutes, and seconds"]'
  );
  await timeLabels.click();
  assert.equal(await timeLabels.getAttribute("aria-pressed"), "true");
  await timeLabels.click();
  await browser.$("summary").click();
  await assertOverlayFits('[role="dialog"][aria-label="More trim options"]');
  await browser.$('button[aria-label="Close trim options"]').click();
}

async function startExport(before, directory, extension, expectedNewFiles = 1) {
  const exportButton = await browser.$(".compress-btn");
  await assertMainFits("export controls");
  await browser.waitUntil(async () => await exportButton.isEnabled(), {
    timeout: 60_000,
    timeoutMsg: `Export button remained disabled (${await exportButton.getAttribute(
      "data-e2e-disabled-reason"
    )})`,
  });
  console.log(
    "Desktop E2E: export button before click",
    await exportButton.getText(),
    "enabled:",
    await exportButton.isEnabled(),
    "disabled reason:",
    await exportButton.getAttribute("data-e2e-disabled-reason")
  );
  await exportButton.click();
  console.log("Desktop E2E: export button after click", await exportButton.getText());
  const action = await browser.$("button=Compress anyway");
  try {
    await browser.waitUntil(
      async () =>
        (await action.isDisplayed().catch(() => false)) ||
        newOutputs(directory, before, extension).filter((filePath) => statSync(filePath).size > 128)
          .length >= expectedNewFiles,
      { timeout: 20_000, timeoutMsg: "Export did not start or offer the Compress anyway action" }
    );
  } catch (error) {
    console.error(
      `Desktop E2E: files in expected output directory ${directory}:`,
      readdirSync(directory, { withFileTypes: true }).map((entry) => entry.name)
    );
    throw error;
  }
  if (await action.isDisplayed().catch(() => false)) await action.click();
  await browser.waitUntil(
    async () =>
      newOutputs(directory, before, extension).filter((filePath) => statSync(filePath).size > 128)
        .length >= expectedNewFiles,
    {
      timeout: 300_000,
      interval: 300,
      timeoutMsg: `Expected ${expectedNewFiles} finished ${extension} output(s)`,
    }
  );
  await browser.waitUntil(
    async () =>
      !["Cancel", "Saving Output..."].includes((await browser.$(".compress-btn").getText()).trim()),
    { timeout: 30_000, timeoutMsg: "Export UI did not return to its ready state" }
  );
}

async function waitForDisplayed(selector) {
  const element = await browser.$(selector);
  await element.waitForDisplayed({ timeout: 60_000 });
  return element;
}

async function dismissAllToasts() {
  for (let index = 0; index < 50; index += 1) {
    const dismissed = await browser.execute(() => {
      const button = document.querySelector('.toast button[aria-label^="Dismiss "]');
      if (!(button instanceof HTMLButtonElement)) return false;
      button.click();
      return true;
    });
    if (!dismissed) return;
  }
  throw new Error("The desktop UI did not dismiss all queued toast notifications");
}

function fileSet(directory, extension) {
  return new Set(
    readdirSync(directory, { withFileTypes: true })
      .filter((entry) => entry.isFile() && path.extname(entry.name).toLowerCase() === extension)
      .map((entry) => path.join(directory, entry.name))
  );
}

function newOutputs(directory, before, extension) {
  return readdirSync(directory, { withFileTypes: true })
    .filter((entry) => entry.isFile() && path.extname(entry.name).toLowerCase() === extension)
    .map((entry) => path.join(directory, entry.name))
    .filter((filePath) => !before.has(filePath))
    .sort((left, right) => statSync(left).mtimeMs - statSync(right).mtimeMs);
}

function newestOutput(directory, before, extension) {
  const outputs = newOutputs(directory, before, extension);
  assert.ok(outputs.length > 0, `No new ${extension} outputs appeared in ${directory}`);
  return outputs[outputs.length - 1];
}

async function waitForNewOutput(directory, before, extension) {
  await browser.waitUntil(
    async () => {
      if (extension === ".png") {
        const failure = await browser.execute(
          () =>
            Array.from(document.querySelectorAll(".toast")).find((toast) =>
              toast.textContent.includes("Snapshot Failed")
            )?.textContent
        );
        if (failure) throw new Error(failure);
      }
      return newOutputs(directory, before, extension).some(
        (filePath) => statSync(filePath).size > 128
      );
    },
    { timeout: 30_000, timeoutMsg: `No new ${extension} output appeared` }
  );
  return newestOutput(directory, before, extension);
}

async function queueNames() {
  const names = await browser.$$(".batch-queue-name");
  return Promise.all(names.map((name) => name.getText()));
}

function assertRatio(video, expectedRatio) {
  const ratio = video.width / video.height;
  assert.ok(
    Math.abs(ratio - expectedRatio) < 0.04,
    `Expected aspect ratio ${expectedRatio}, got ${ratio}`
  );
}

function assertFrameRate(video, expected) {
  const [numerator, denominator = "1"] = video.avg_frame_rate.split("/");
  const frameRate = Number(numerator) / Number(denominator);
  assert.ok(Math.abs(frameRate - expected) < 1, `Expected ${expected} fps, got ${frameRate}`);
}
