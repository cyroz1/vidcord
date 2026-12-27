import { oneClick } from "./one-click.mjs";
// Use the locked CLI only as an installer generator. Keep its inputs isolated
// from Tauri builds, including when both are built on a developer machine.
import { execFileSync } from "node:child_process";
import { chmodSync, copyFileSync, existsSync, mkdirSync, readFileSync } from "node:fs";
import { join, resolve } from "node:path";

const target = process.argv[2];
const triples = {
  win32: ["x86_64-pc-windows-msvc", "aarch64-pc-windows-msvc"],
  linux: ["x86_64-unknown-linux-gnu", "aarch64-unknown-linux-gnu"],
  darwin: ["universal-apple-darwin"],
};
if (!triples[process.platform]?.includes(target)) throw new Error("Unsupported native target");
const windows = process.platform === "win32";
const mac = process.platform === "darwin";
const root = resolve("native/target");
const staging = join(root, "installer");
const dir = join(staging, target, "release");
const exe = join(dir, windows ? "vidcord.exe" : "vidcord");
const run = (cmd, args, extra = {}) =>
  execFileSync(cmd, args, {
    stdio: "inherit",
    cwd: extra.CARGO_TARGET_DIR === staging ? resolve("native") : process.cwd(),
    env: { ...process.env, ...extra },
  });
run(process.execPath, ["scripts/check-version.mjs"]);
mkdirSync(dir, { recursive: true });
const inputs = (mac ? ["aarch64-apple-darwin", "x86_64-apple-darwin"] : [target]).map((arch) => {
  run(
    "cargo",
    ["build", "--manifest-path", "native/Cargo.toml", "--locked", "--release", "--target", arch],
    { CARGO_TARGET_DIR: root }
  );
  return join(root, arch, "release", windows ? "vidcord-native.exe" : "vidcord-native");
});
if (mac) {
  run("lipo", ["-create", ...inputs, "-output", exe]);
  run("lipo", [exe, "-verify_arch", "x86_64", "arm64"]);
} else {
  copyFileSync(inputs[0], exe);
}
if (!windows) chmodSync(exe, 0o755);
const config = {
  bundle: {
    windows: { webviewInstallMode: { type: "skip" } },
    linux: {
      appimage: { bundleMediaFramework: false },
      deb: {
        depends: [
          "ffmpeg",
          "libasound2 | libasound2t64",
          "libxkbcommon0",
          "libxkbcommon-x11-0",
          "libxcb1",
          "libwayland-client0",
          "xdg-utils",
        ],
      },
      rpm: {
        depends: ["ffmpeg", "alsa-lib", "libxkbcommon", "libxkbcommon-x11", "libxcb", "wayland", "xdg-utils"],
      },
    },
  },
};
run(
  process.execPath,
  [
    resolve("tools/tauri-cli/node_modules/@tauri-apps/cli/tauri.js"),
    "bundle",
    "--ci",
    "--target",
    target,
    "--bundles",
    windows ? "nsis" : mac ? "app,dmg" : "appimage,deb,rpm",
    "--config",
    JSON.stringify(config),
  ],
  { CARGO_TARGET_DIR: staging }
);
if (mac) {
  const app = join(dir, "bundle/macos/vidcord.app");
  run("codesign", ["--verify", "--deep", "--strict", app]);
  run("lipo", [join(app, "Contents/MacOS/vidcord"), "-verify_arch", "x86_64", "arm64"]);
} else if (!existsSync(exe) || !readFileSync(exe).equals(readFileSync(inputs[0]))) {
  throw new Error("Unexpected changes to the native payload");
}

if (windows) oneClick(dir, target);
