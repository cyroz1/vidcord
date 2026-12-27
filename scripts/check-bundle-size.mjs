import fs from "node:fs";
import path from "node:path";
import zlib from "node:zlib";

const assetDir = path.join("dist", "assets");
const files = fs.readdirSync(assetDir);
if (
  !files.some((file) => /^WebApp-.*\.js$/.test(file)) ||
  files.some((file) => /^(App|tauri)-/.test(file))
)
  throw new Error("Expected the browser-only application");
for (const [ext, budget] of [
  [".js", 165],
  [".css", 18.5],
]) {
  const size = files
    .filter((f) => f.endsWith(ext))
    .reduce(
      (total, file) => total + zlib.gzipSync(fs.readFileSync(path.join(assetDir, file))).length,
      0
    );
  console.log(ext, size, "bytes gzipped");
  if (size > budget * 1024) throw new Error("Bundle exceeds budget for " + ext);
}
