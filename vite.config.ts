import { defineConfig } from "vite";
import react from "@vitejs/plugin-react";

export default defineConfig(async () => ({
  plugins: [react()],
  clearScreen: false,
  server: {
    port: 5173,
    strictPort: true,
    watch: {
      ignored: ["**/native/**"],
    },
  },
  build: {
    target: "es2022",
    minify: "esbuild",
    // The multithreaded FFmpeg core spawns pthread workers from its
    // workerURL, and browsers refuse data: URL workers. Keep that one
    // script a real file instead of letting the inline limit fold it
    // into a data URL; every other asset keeps the default behavior.
    assetsInlineLimit: (filePath) =>
      filePath.endsWith("ffmpeg-core.worker.js") ? false : undefined,
    rollupOptions: {
      output: {
        manualChunks: (id) => {
          if (id.includes("node_modules/react") || id.includes("node_modules/react-dom")) {
            return "react";
          }
        },
      },
    },
  },
}));
