// Windows baseline. Build the Tauri E2E release before running this script.
const fs = require("node:fs"),
  path = require("node:path"),
  os = require("node:os");
const { spawn, execFileSync } = require("node:child_process");
const { Builder, Capabilities } = require("selenium-webdriver");
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
const exe = path.resolve(__dirname, "../src-tauri/target/release/vidcord.exe");
async function run() {
  const dir = fs.mkdtempSync(path.join(os.tmpdir(), "vidcord-baseline-"));
  const port = 32000 + Math.floor(Math.random() * 10000);
  fs.mkdirSync(path.join(dir, "vidcord"));
  fs.writeFileSync(
    path.join(dir, "vidcord/settings.json"),
    JSON.stringify({
      update_last_check: Date.now() / 1000,
      advanced_mode: false,
      audio_normalize: false,
      completion_action: "none",
      output_destination: "custom",
      custom_output_directory: dir,
    })
  );
  const clips = Array.from({ length: 4 }, (_, i) => path.join(dir, "clip-" + i + ".mp4"));
  if (process.argv[3] !== "startup") clips.forEach((p) => fs.copyFileSync(process.argv[2], p));
  const env = {
    ...process.env,
    VIDCORD_E2E_DATA_DIR: dir,
    WEBVIEW2_USER_DATA_FOLDER: path.join(dir, "wv"),
    TAURI_WEBDRIVER_PORT: String(port),
  };
  const start = Date.now();
  const app = spawn(exe, [], { env, stdio: "ignore" });
  console.log(dir, app.pid);
  const url = "http://127.0.0.1:" + port;
  const phases = {};
  const mark = (name) => {
    phases[name] = Date.now();
    console.log(name, Date.now() - start);
  };
  const sampler = spawn("python", [path.join(__dirname, "sample.py"), String(app.pid)], {
    stdio: ["ignore", fs.openSync(path.join(dir, "samples"), "w"), "inherit"],
  });
  let driver;
  try {
    for (let i = 0; i < 500; i++) {
      if (app.exitCode !== null) throw Error("app exited");
      try {
        if ((await fetch(url + "/status")).ok) break;
      } catch {}
      await sleep(10);
    }
    driver = await new Builder()
      .usingServer(url)
      .withCapabilities(new Capabilities().setBrowserName("tauri"))
      .build();
    const js = (f, ...a) => driver.executeScript(f, ...a),
      until = (f) => driver.wait(() => js(f), 30000, "timeout", 10);
    await until(() => !!document.querySelector(".compress-btn"));
    mark("ready");
    if (process.argv[3] === "startup") return;
    await sleep(6500);
    mark("idle");
    await sleep(1800);
    mark("import");
    spawn(exe, [clips[0]], { env, stdio: "ignore" });
    await until(() => document.querySelector(".preview-pane video")?.readyState >= 2);
    mark("preview");
    await sleep(1000);
    mark("play");
    await js(() => {
      const v = document.querySelector(".preview-pane video");
      window.metrics = { start: performance.now(), q: v.getVideoPlaybackQuality() };
      v.requestVideoFrameCallback(
        () => (window.metrics.first = performance.now() - window.metrics.start)
      );
      document.querySelector('[aria-label="Play trim segment"]').click();
    });
    await sleep(8000);
    console.log(
      "playback",
      await js(() => {
        const v = document.querySelector(".preview-pane video"),
          m = window.metrics,
          q = v.getVideoPlaybackQuality();
        document.querySelector('[aria-label="Stop playback"]').click();
        return [
          m.first,
          v.currentTime,
          q.totalVideoFrames - m.q.totalVideoFrames,
          q.droppedVideoFrames - m.q.droppedVideoFrames,
        ];
      })
    );
    mark("pause");
    await js(() => {
      const t = document.querySelector(".trim-dual-wrap"),
        v = document.querySelector(".preview-pane video"),
        h = t.querySelector(".trim-playhead"),
        { left, width } = t.getBoundingClientRect();
      const send = (target, type, f) =>
        target.dispatchEvent(new MouseEvent(type, { bubbles: true, clientX: left + width * f }));
      window.times = [];
      function seek() {
        const n = window.times.length,
          end = n < 20 ? (n % 2 ? 0.72 : 0.28) : 0.03 + ((n * 37) % 97) / 105;
        const start = performance.now();
        send(h, "mousedown", end);
        send(window, "mouseup", end);
        function settle() {
          if (v.seeking || v.readyState < 2 || Math.abs(v.currentTime - end * v.duration) > 0.15) {
            if (performance.now() - start > 3000) {
              window.failed = [v.currentTime, end * v.duration];
              return;
            }
            return requestAnimationFrame(settle);
          }
          window.times.push(performance.now() - start);
          if (n < 39) setTimeout(seek, 120);
        }
        requestAnimationFrame(settle);
      }
      seek();
    });
    await until(() => window.times.length === 40 || !!window.failed);
    const [times, failed] = await js(() => [window.times, window.failed || null]);
    if (failed || times.length !== 40) throw Error("Seek failed " + JSON.stringify(failed));
    console.log("seek", JSON.stringify([times, failed]));
    for (let i = 1; i <= 3; i++) {
      await js((file) => {
        window.flow = {};
        const button = document.querySelector(".compress-btn");
        function check() {
          if (document.body.innerText.includes(file) && !button.disabled) {
            window.flow.click = Date.now();
            button.click();
            requestAnimationFrame(done);
          } else requestAnimationFrame(check);
        }
        function done() {
          if (/Cancel|Saving Output/.test(button.innerText)) window.flow.running = true;
          if (window.flow.running && !/Cancel|Saving Output/.test(button.innerText))
            window.flow.end = Date.now();
          else requestAnimationFrame(done);
        }
        check();
      }, path.basename(clips[i]));
      mark("load" + i);
      spawn(exe, [clips[i]], { env, stdio: "ignore" });
      await until(() => !!window.flow.end);
      const flow = await js(() => window.flow);
      const file = clips[i].replace(".mp4", "-vidcord.mp4");
      console.log(
        "finished",
        flow.click - phases["load" + i],
        flow.end - phases["load" + i],
        fs.statSync(file).size,
        execFileSync("ffprobe", [
          "-v",
          "error",
          "-show_entries",
          "stream=codec_name,width,height,nb_frames:stream_tags=encoder",
          "-of",
          "csv=p=0",
          file,
        ]).toString()
      );
    }
    mark("end");
  } finally {
    fs.writeFileSync(path.join(dir, "phases"), JSON.stringify(phases));
    if (driver)
      await driver
        .executeScript(() => {
          setTimeout(() => window.__TAURI_INTERNALS__.invoke("exit_app"), 100);
          return true;
        })
        .catch(() => {});
    await sleep(1000);
    if (app.exitCode === null) app.kill();
    sampler.kill();
  }
}
run().catch((e) => {
  console.error(e);
  process.exitCode = 1;
});
