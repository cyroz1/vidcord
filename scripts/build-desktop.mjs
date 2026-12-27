import { build } from "vite";

// Preserve production mode and its .env files. Only Tauri builds can
// exclude the browser route before Vite traverses its FFmpeg imports.
await build({ define: { "import.meta.env.DESKTOP_ONLY": "true" } });
await import("./prune-desktop-dist.mjs");
