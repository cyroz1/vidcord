import { forwardRef, memo, useImperativeHandle, useState } from "react";
import { formatFileSize } from "./webMedia";

/**
 * Imperative updates for the export progress cluster. The export loop runs
 * outside React's render cycle and pushes progress through this handle so
 * a 10 Hz progress stream re-renders only this panel, never the editor
 * body (trim timeline, settings, queue) behind it.
 */
export type WebExportProgressHandle = {
  setProgress: (update: number | ((previous: number) => number)) => void;
  setStatus: (status: string) => void;
  setEta: (eta: string) => void;
  setDetail: (detail: string) => void;
  setMeasured: (measured: boolean) => void;
  setEncoderLoad: (percent: number | null) => void;
  /** Back to the idle labels resetExportFeedback restores. */
  reset: () => void;
};

type WebExportProgressProps = {
  exporting: boolean;
  loading: boolean;
  preloading: boolean;
  lastExport: { name: string; bytes: number } | null;
};

function CheckIcon() {
  return (
    <svg
      width={15}
      height={15}
      viewBox="0 0 24 24"
      fill="none"
      stroke="currentColor"
      strokeWidth={1.8}
      strokeLinecap="round"
      strokeLinejoin="round"
      aria-hidden
    >
      <path d="m5 12 4 4L19 6" />
    </svg>
  );
}

export const WebExportProgress = memo(
  forwardRef<WebExportProgressHandle, WebExportProgressProps>(function WebExportProgress(
    { exporting, loading, preloading, lastExport },
    ref
  ) {
    const [progress, setProgress] = useState(0);
    const [status, setStatus] = useState("Ready");
    const [eta, setEta] = useState("Ready");
    const [detail, setDetail] = useState("");
    const [measured, setMeasured] = useState(false);
    const [encoderLoad, setEncoderLoad] = useState<number | null>(null);

    useImperativeHandle(
      ref,
      () => ({
        setProgress,
        setStatus,
        setEta,
        setDetail,
        setMeasured,
        setEncoderLoad,
        reset: () => {
          setProgress(0);
          setStatus("Ready");
          setEta("Ready");
          setDetail("");
          setMeasured(false);
        },
      }),
      []
    );

    const encoderLoading = loading || preloading;
    if (!exporting && !encoderLoading && progress <= 0 && !lastExport) return null;

    const displayedProgress = encoderLoading ? (encoderLoad ?? 0) : progress;
    const displayedPercent = Math.floor(Math.max(0, Math.min(100, displayedProgress)));
    const progressStatus = preloading ? "Preparing the local browser encoder…" : status;
    const indeterminateProgress = encoderLoading ? encoderLoad === null : exporting && !measured;

    return (
      <div className="web-progress-panel">
        <div className="web-progress-line">
          <span role="status">{progressStatus}</span>
          <strong>{indeterminateProgress ? "…" : `${displayedPercent}%`}</strong>
        </div>
        <div
          className={`web-progress-track${indeterminateProgress ? " indeterminate" : ""}`}
          role="progressbar"
          aria-label={encoderLoading ? "Browser encoder loading" : "Export progress"}
          aria-valuemin={0}
          aria-valuemax={100}
          aria-valuenow={indeterminateProgress ? undefined : displayedPercent}
          aria-valuetext={[
            progressStatus,
            indeterminateProgress ? "" : `${displayedPercent}% complete`,
            !preloading ? eta : "",
            exporting && !encoderLoading ? detail : "",
          ]
            .filter(Boolean)
            .join(", ")}
        >
          <span
            style={{
              width: indeterminateProgress
                ? undefined
                : `${Math.max(0, Math.min(100, displayedProgress))}%`,
            }}
          />
        </div>
        <span className="web-progress-eta">
          {preloading ? "Preparing on this device…" : eta}
          {exporting && !encoderLoading && detail && ` · ${detail}`}
        </span>
        {lastExport && !exporting && (
          <span className="web-last-export">
            <CheckIcon />
            {lastExport.name} · {formatFileSize(lastExport.bytes)}
          </span>
        )}
      </div>
    );
  })
);
