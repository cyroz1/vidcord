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
function verifyUniversal(binary) {
  // Some Command Line Tools versions accept just one arch per invocation.
  for (const arch of ["x86_64", "arm64"]) run("lipo", [binary, "-verify_arch", arch]);
}
if (mac) {
  run("lipo", ["-create", ...inputs, "-output", exe]);
  verifyUniversal(exe);
} else {
  copyFileSync(inputs[0], exe);
}
if (!windows) chmodSync(exe, 0o755);
if (process.platform === "linux") {
  run("bash", ["scripts/package-linux.sh", exe]);
  process.exit(0);
}
const config = { bundle: { windows: { webviewInstallMode: { type: "skip" } } } };
run(
  process.execPath,
  [
    resolve("tools/tauri-cli/node_modules/@tauri-apps/cli/tauri.js"),
    "bundle",
    "--ci",
    "--target",
    target,
    "--bundles",
    windows ? "nsis" : "app,dmg",
    "--config",
    JSON.stringify(config),
  ],
  { CARGO_TARGET_DIR: staging }
);
if (mac) {
  const app = join(dir, "bundle/macos/vidcord.app");
  run("codesign", ["--verify", "--deep", "--strict", app]);
  verifyUniversal(join(app, "Contents/MacOS/vidcord"));
} else if (!existsSync(exe) || !readFileSync(exe).equals(readFileSync(inputs[0]))) {
  throw new Error("Unexpected changes to the native payload");
}

if (windows) oneClick(dir, target);
