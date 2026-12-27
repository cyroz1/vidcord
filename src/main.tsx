import React from "react";
import ReactDOM from "react-dom/client";
import { lazy, Suspense } from "react";
import ErrorBoundary from "./ErrorBoundary";
import "./index.css";

const RootApp = lazy(() => import("./web/WebApp"));

ReactDOM.createRoot(document.getElementById("root")!).render(
  <React.StrictMode>
    <ErrorBoundary>
      <Suspense fallback={<div className="app-boot-screen">Loading vidcord…</div>}>
        <RootApp />
      </Suspense>
    </ErrorBoundary>
  </React.StrictMode>
);
