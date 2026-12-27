import { getCenteredCropRect } from "./videoMetadata";

/** Capture the currently decoded video frame at preview size for a pause overlay. */
export function drawPausedFrame(video: HTMLVideoElement, canvas: HTMLCanvasElement): void {
  const { videoWidth: width, videoHeight: height } = video;
  canvas.hidden = true;
  if (video.seeking || video.readyState < 2 || !width || !height) return;
  const scale = Math.min(1, 960 / Math.max(width, height));
  const w = Math.max(1, Math.round(width * scale));
  const h = Math.max(1, Math.round(height * scale));
  // Assigning even the same size resets the backing store on every seek.
  if (canvas.width !== w) canvas.width = w;
  if (canvas.height !== h) canvas.height = h;
  try {
    const context = canvas.getContext("2d");
    if (!context) return;
    context.drawImage(video, 0, 0, w, h);
    canvas.hidden = false;
  } catch {
    // Leave the native player visible if the decoder dropped the frame.
  }
}

export async function capturePreviewFramePng(
  video: HTMLVideoElement | null,
  cropAspectRatio = "off",
  isTargetSettled = () => true
): Promise<Uint8Array> {
  if (!video) {
    throw new Error("The preview frame is not ready yet.");
  }
  await waitForPreviewFrame(video, isTargetSettled);

  const crop = getCenteredCropRect(video.videoWidth, video.videoHeight, cropAspectRatio);
  const canvas = document.createElement("canvas");
  canvas.width = crop.width;
  canvas.height = crop.height;
  const context = canvas.getContext("2d");
  if (!context) throw new Error("The app could not create a snapshot canvas.");

  let blob: Blob | null;
  try {
    context.drawImage(
      video,
      crop.x,
      crop.y,
      crop.width,
      crop.height,
      0,
      0,
      crop.width,
      crop.height
    );
    blob = await new Promise<Blob | null>((resolve) => canvas.toBlob(resolve, "image/png"));
  } catch {
    throw new Error("The app could not encode the snapshot.");
  }
  if (!blob) throw new Error("The app could not encode the snapshot.");
  return new Uint8Array(await blob.arrayBuffer());
}

/** WebKit can temporarily discard its decoded frame while a paused seek completes. */
function waitForPreviewFrame(
  video: HTMLVideoElement,
  isTargetSettled: () => boolean
): Promise<void> {
  const source = video.currentSrc || video.src;
  const ready = () =>
    isTargetSettled() &&
    !video.seeking &&
    video.readyState >= 2 &&
    video.videoWidth > 0 &&
    video.videoHeight > 0;
  if (video.error || !source) return Promise.reject(new Error("The preview frame is unavailable."));
  if (ready()) return Promise.resolve();

  return new Promise((resolve, reject) => {
    const events = ["loadeddata", "canplay", "seeked", "error", "emptied"];
    let scheduledCheck: ReturnType<typeof setTimeout> | undefined;
    const cleanup = () => {
      clearTimeout(timeout);
      clearTimeout(scheduledCheck);
      events.forEach((event) => video.removeEventListener(event, afterMediaEvent));
    };
    const fail = () => {
      cleanup();
      reject(new Error("The preview frame is not ready yet."));
    };
    const check = () => {
      if (video.error || (video.currentSrc || video.src) !== source) {
        fail();
      } else if (ready()) {
        cleanup();
        resolve();
      }
    };
    // A React seeked handler can submit the queued exact seek after this
    // element listener runs. Check readiness after the event has propagated.
    const afterMediaEvent = () => {
      clearTimeout(scheduledCheck);
      scheduledCheck = setTimeout(check, 0);
    };
    const timeout = setTimeout(fail, 5000);
    events.forEach((event) => video.addEventListener(event, afterMediaEvent));
    check();
  });
}
