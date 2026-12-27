import fs from "node:fs";
import path from "node:path";
import zlib from "node:zlib";

const assetDir = path.join("dist", "assets");
const limits = {
  // Total uncompressed JS. The pre-8.0 cap (526 KiB) was calibrated to the
  // pruned desktop dist, which excluded the browser chunks and the FFmpeg
  // loader entirely; the 8.0 browser bundle ships both FFmpeg core loaders,
  // so the cap is re-based on the measured 8.0 bundle (545.5 KiB raw) with
  // the same kind of small explicit margin the old budget carried.
  javascriptRaw: 550 * 1024,
  // gzip output varies slightly between the supported Node/zlib versions
  // used locally and in CI; the totals below keep the pre-8.0 values.
  javascriptGzip: 165 * 1024,
  cssGzip: 18.5 * 1024,
  // The entry chunk is what a visitor downloads before the editor can
  // start; the deferred editor, export, and FFmpeg chunks load on demand.
  // This restores the pre-8.0 entry budget (111 KiB gzip, formerly the
  // desktop entry) as a per-entry guard, so a single bloated entry chunk
  // cannot pass on the strength of the totals alone.
  entryGzip: 111 * 1024,
};

if (!fs.existsSync(assetDir)) {
  throw new Error("dist/assets is missing; run npm run build before bundle:check");
}

const files = fs.readdirSync(assetDir);
if (
  !files.some((file) => /^WebApp-.*\.js$/.test(file)) ||
  files.some((file) => /^(App|tauri)-/.test(file))
)
  throw new Error("Expected the browser-only application");

function total(ext, gzip) {
  return files
    .filter((f) => f.endsWith(ext))
    .reduce((sum, file) => {
      const bytes = fs.readFileSync(path.join(assetDir, file));
      return sum + (gzip ? zlib.gzipSync(bytes).length : bytes.length);
    }, 0);
}

for (const [label, size, budget] of [
  ["js raw", total(".js", false), limits.javascriptRaw],
  ["js gzip", total(".js", true), limits.javascriptGzip],
  ["css gzip", total(".css", true), limits.cssGzip],
]) {
  console.log(label, size, "bytes");
  if (size > budget) throw new Error(`Bundle exceeds budget for ${label}: ${size} > ${budget}`);
}

const entry = files.find((file) => /^WebApp-.*\.js$/.test(file));
const entrySize = zlib.gzipSync(fs.readFileSync(path.join(assetDir, entry))).length;
console.log("entry gzip", entrySize, "bytes");
if (entrySize > limits.entryGzip)
  throw new Error(`Entry chunk exceeds budget: ${entrySize} > ${limits.entryGzip}`);
