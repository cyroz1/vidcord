import React from "react";
import ReactDOM from "react-dom/client";
import { lazy, Suspense } from "react";
import ErrorBoundary from "./ErrorBoundary";
import "./index.css";

const systemDarkMode = window.matchMedia("(prefers-color-scheme: dark)");
const isTauri = "__TAURI_INTERNALS__" in window;
const NativeApp = lazy(() => import("./App"));
const RootApp =
  import.meta.env.DESKTOP_ONLY || isTauri ? NativeApp : lazy(() => import("./web/WebApp"));

function applyNativeWindowTheme(): void {
  if (!isTauri) return;
  void import("./ipc")
    .then(({ syncNativeWindowTheme }) => syncNativeWindowTheme(systemDarkMode.matches))
    .catch((error: unknown) => console.warn("Unable to sync the native window theme", error));
}

applyNativeWindowTheme();
systemDarkMode.addEventListener("change", applyNativeWindowTheme);

async function mountApplication(): Promise<void> {
  if (import.meta.env.VITE_VIDCORD_E2E === "1") {
    const { initializeE2EDialogMocks } = await import("./e2eDialog");
    initializeE2EDialogMocks();
  }

  ReactDOM.createRoot(document.getElementById("root")!).render(
    <React.StrictMode>
      <ErrorBoundary>
        <Suspense fallback={<div className="app-boot-screen">Loading vidcord…</div>}>
          <RootApp />
        </Suspense>
      </ErrorBoundary>
    </React.StrictMode>
  );
}

void mountApplication().catch((error: unknown) => {
  // Mounting failed before the ErrorBoundary could render (for example the
  // e2e-mock import failed). Show a static fallback instead of a blank page.
  console.error("Unable to start vidcord", error);
  const root = document.getElementById("root");
  if (root) {
    root.textContent = "vidcord failed to start. Please restart the app.";
    root.className = "app-boot-screen";
  }
});
