import { createReadStream, existsSync, readFileSync, statSync } from "node:fs";
import { createServer } from "node:http";
import path from "node:path";
import { fileURLToPath } from "node:url";

const repository = path.resolve(path.dirname(fileURLToPath(import.meta.url)), "../..");
const root = path.join(repository, "site");
const sectionPaths = new Set(
  readFileSync(path.join(root, "_redirects"), "utf8")
    .split("\n")
    .map((line) => line.trim().split(/\s+/))
    .filter(
      ([source, target, status]) => source.startsWith("/") && target === "/" && status === "200"
    )
    .map(([source]) => source)
);
const mimeTypes = {
  ".css": "text/css; charset=utf-8",
  ".html": "text/html; charset=utf-8",
  ".ico": "image/x-icon",
  ".jpeg": "image/jpeg",
  ".jpg": "image/jpeg",
  ".js": "text/javascript; charset=utf-8",
  ".json": "application/json; charset=utf-8",
  ".png": "image/png",
  ".svg": "image/svg+xml",
  ".wasm": "application/wasm",
  ".webp": "image/webp",
  ".woff2": "font/woff2",
  ".gz": "application/gzip",
  ".xml": "application/xml; charset=utf-8",
};

createServer((request, response) => {
  let pathname;
  try {
    pathname = decodeURIComponent(new URL(request.url || "/", "http://localhost").pathname);
  } catch {
    response.writeHead(400).end("Bad request");
    return;
  }

  const servesHome = pathname === "/" || sectionPaths.has(pathname);
  const candidate = path.resolve(root, `.${servesHome ? "/index.html" : pathname}`);
  if (
    !candidate.startsWith(`${root}${path.sep}`) ||
    !existsSync(candidate) ||
    !statSync(candidate).isFile()
  ) {
    response.writeHead(404).end("Not found");
    return;
  }

  response.writeHead(200, {
    "Content-Type": mimeTypes[path.extname(candidate)] || "application/octet-stream",
    "Cache-Control": "no-store",
    "Cross-Origin-Opener-Policy": "same-origin",
    "Cross-Origin-Embedder-Policy": "require-corp",
  });
  createReadStream(candidate).pipe(response);
}).listen(Number(process.env.PORT || 4174), "127.0.0.1");
