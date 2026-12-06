import type { VideoRoi } from "$lib/services/ocr";

export const ROI_PRESET_BOTTOM: VideoRoi = { x: 0.08, y: 0.74, width: 0.84, height: 0.20 };
export const ROI_PRESET_TOP: VideoRoi = { x: 0.08, y: 0.05, width: 0.84, height: 0.20 };
export const ROI_PRESET_FULL: VideoRoi = { x: 0.02, y: 0.02, width: 0.96, height: 0.96 };
export const MIN_ROI_SIZE = 0.04;
export const PREVIEW_STAGE_ASPECT = 21 / 9;

export type RoiResizeHandle = "n" | "s" | "e" | "w" | "nw" | "ne" | "sw" | "se";

export const ROI_HANDLES: { handle: RoiResizeHandle; className: string }[] = [
  { handle: "nw", className: "-left-1.5 -top-1.5 h-3 w-3 rounded-full border-2 cursor-nwse-resize" },
  { handle: "ne", className: "-right-1.5 -top-1.5 h-3 w-3 rounded-full border-2 cursor-nesw-resize" },
  { handle: "sw", className: "-bottom-1.5 -left-1.5 h-3 w-3 rounded-full border-2 cursor-nesw-resize" },
  { handle: "se", className: "-bottom-1.5 -right-1.5 h-3 w-3 rounded-full border-2 cursor-nwse-resize" },
  { handle: "n", className: "-top-1 left-1/2 h-2 w-8 -translate-x-1/2 rounded-full border cursor-ns-resize" },
  { handle: "s", className: "-bottom-1 left-1/2 h-2 w-8 -translate-x-1/2 rounded-full border cursor-ns-resize" },
  { handle: "w", className: "-left-1 top-1/2 h-8 w-2 -translate-y-1/2 rounded-full border cursor-ew-resize" },
  { handle: "e", className: "-right-1 top-1/2 h-8 w-2 -translate-y-1/2 rounded-full border cursor-ew-resize" },
];

export const FPS_OPTIONS = [
  { value: "1", label: "1 FPS" },
  { value: "1.5", label: "1.5 FPS" },
  { value: "2", label: "2 FPS" },
  { value: "2.5", label: "2.5 FPS" },
  { value: "3", label: "3 FPS" },
  { value: "4", label: "4 FPS" },
  { value: "5", label: "5 FPS" },
];

export interface RoiDragState {
  mode: "move" | "draw" | "resize";
  handle?: RoiResizeHandle;
  startX: number;
  startY: number;
  originRoi: VideoRoi;
}

export function roundRoiValue(value: number): number {
  return Math.round(value * 1000) / 1000;
}

export function clamp01(value: number): number {
  return Math.max(0, Math.min(1, value));
}

export function fitLockedRoiDimensions(
  targetWidth: number,
  targetHeight: number,
  maxWidth: number,
  maxHeight: number,
  ratio: number,
  primary: "width" | "height",
  minSize: number,
): { width: number; height: number } {
  const minW = Math.max(minSize, minSize * ratio);
  const minH = Math.max(minSize, minSize / ratio);
  const capW = Math.min(maxWidth, maxHeight * ratio);
  const capH = Math.min(maxHeight, maxWidth / ratio);
  if (capW < minW || capH < minH) {
    return {
      width: roundRoiValue(Math.max(minSize, Math.min(maxWidth, targetWidth))),
      height: roundRoiValue(Math.max(minSize, Math.min(maxHeight, targetHeight))),
    };
  }
  if (primary === "width") {
    const width = Math.max(minW, Math.min(capW, targetWidth));
    return { width: roundRoiValue(width), height: roundRoiValue(width / ratio) };
  }
  const height = Math.max(minH, Math.min(capH, targetHeight));
  return { width: roundRoiValue(height * ratio), height: roundRoiValue(height) };
}

export function applyRoiPercentUpdate(
  roi: VideoRoi,
  field: keyof VideoRoi,
  percent: number,
  lockedRoiRatio: number | null,
): VideoRoi {
  if (!Number.isFinite(percent)) return roi;
  const value = clamp01(percent / 100);
  if (field === "x") {
    const x = Math.min(value, 1 - 0.02);
    const maxWidth = 1 - x;
    if (roi.width <= maxWidth) {
      return { ...roi, x: roundRoiValue(x) };
    }
    if (lockedRoiRatio !== null && lockedRoiRatio > 0) {
      const { width, height } = fitLockedRoiDimensions(maxWidth, roi.height, maxWidth, Math.max(0.02, 1 - roi.y), lockedRoiRatio, "width", 0.02);
      return { ...roi, x: roundRoiValue(x), width, height };
    }
    return { ...roi, x: roundRoiValue(x), width: roundRoiValue(Math.max(0.02, maxWidth)) };
  }
  if (field === "y") {
    const y = Math.min(value, 1 - 0.02);
    const maxHeight = 1 - y;
    if (roi.height <= maxHeight) {
      return { ...roi, y: roundRoiValue(y) };
    }
    if (lockedRoiRatio !== null && lockedRoiRatio > 0) {
      const { width, height } = fitLockedRoiDimensions(roi.width, maxHeight, Math.max(0.02, 1 - roi.x), maxHeight, lockedRoiRatio, "height", 0.02);
      return { ...roi, y: roundRoiValue(y), width, height };
    }
    return { ...roi, y: roundRoiValue(y), height: roundRoiValue(Math.max(0.02, maxHeight)) };
  }
  if (field === "width") {
    const maxWidth = Math.max(0.02, 1 - roi.x);
    if (lockedRoiRatio !== null && lockedRoiRatio > 0) {
      const { width, height } = fitLockedRoiDimensions(value, roi.height, maxWidth, Math.max(0.02, 1 - roi.y), lockedRoiRatio, "width", 0.02);
      return { ...roi, width, height };
    }
    const width = Math.max(0.02, Math.min(maxWidth, value));
    return { ...roi, width: roundRoiValue(width) };
  }
  const maxHeight = Math.max(0.02, 1 - roi.y);
  if (lockedRoiRatio !== null && lockedRoiRatio > 0) {
    const { width, height } = fitLockedRoiDimensions(roi.width, value, Math.max(0.02, 1 - roi.x), maxHeight, lockedRoiRatio, "height", 0.02);
    return { ...roi, width, height };
  }
  const height = Math.max(0.02, Math.min(maxHeight, value));
  return { ...roi, height: roundRoiValue(height) };
}

export function computeRoiDragUpdate(
  drag: RoiDragState,
  coords: { nx: number; ny: number },
  lockedRoiRatio: number | null,
): VideoRoi {
  if (drag.mode === "move") {
    const dx = coords.nx - drag.startX;
    const dy = coords.ny - drag.startY;
    const x = Math.max(0, Math.min(1 - drag.originRoi.width, drag.originRoi.x + dx));
    const y = Math.max(0, Math.min(1 - drag.originRoi.height, drag.originRoi.y + dy));
    return { ...drag.originRoi, x: roundRoiValue(x), y: roundRoiValue(y) };
  }
  if (drag.mode === "resize" && drag.handle) {
    const orig = drag.originRoi;
    const h = drag.handle;
    if (lockedRoiRatio !== null && lockedRoiRatio > 0) {
      if (h.length === 2) {
        const fromWest = h.includes("w");
        const fromNorth = h.includes("n");
        const anchorX = fromWest ? orig.x + orig.width : orig.x;
        const anchorY = fromNorth ? orig.y + orig.height : orig.y;
        const maxW = Math.max(MIN_ROI_SIZE, fromWest ? anchorX : 1 - anchorX);
        const maxH = Math.max(MIN_ROI_SIZE, fromNorth ? anchorY : 1 - anchorY);
        const rawW = Math.max(MIN_ROI_SIZE, fromWest ? anchorX - coords.nx : coords.nx - anchorX);
        const rawH = Math.max(MIN_ROI_SIZE, fromNorth ? anchorY - coords.ny : coords.ny - anchorY);
        const primary =
          Math.abs(rawW - orig.width) / Math.max(MIN_ROI_SIZE, orig.width) >=
          Math.abs(rawH - orig.height) / Math.max(MIN_ROI_SIZE, orig.height)
            ? "width"
            : "height";
        const { width, height } = fitLockedRoiDimensions(rawW, rawH, maxW, maxH, lockedRoiRatio, primary, MIN_ROI_SIZE);
        const x = Math.max(0, Math.min(1 - width, fromWest ? anchorX - width : anchorX));
        const y = Math.max(0, Math.min(1 - height, fromNorth ? anchorY - height : anchorY));
        return { x: roundRoiValue(x), y: roundRoiValue(y), width, height };
      }
      if (h === "e" || h === "w") {
        const fromWest = h === "w";
        const anchorX = fromWest ? orig.x + orig.width : orig.x;
        const maxW = Math.max(MIN_ROI_SIZE, fromWest ? anchorX : 1 - anchorX);
        const rawW = Math.max(MIN_ROI_SIZE, fromWest ? anchorX - coords.nx : coords.nx - anchorX);
        const { width, height } = fitLockedRoiDimensions(rawW, orig.height, maxW, 1, lockedRoiRatio, "width", MIN_ROI_SIZE);
        const x = Math.max(0, Math.min(1 - width, fromWest ? anchorX - width : anchorX));
        const y = Math.max(0, Math.min(1 - height, orig.y + orig.height / 2 - height / 2));
        return { x: roundRoiValue(x), y: roundRoiValue(y), width, height };
      }
      const fromNorth = h === "n";
      const anchorY = fromNorth ? orig.y + orig.height : orig.y;
      const maxH = Math.max(MIN_ROI_SIZE, fromNorth ? anchorY : 1 - anchorY);
      const rawH = Math.max(MIN_ROI_SIZE, fromNorth ? anchorY - coords.ny : coords.ny - anchorY);
      const { width, height } = fitLockedRoiDimensions(orig.width, rawH, 1, maxH, lockedRoiRatio, "height", MIN_ROI_SIZE);
      const y = Math.max(0, Math.min(1 - height, fromNorth ? anchorY - height : anchorY));
      const x = Math.max(0, Math.min(1 - width, orig.x + orig.width / 2 - width / 2));
      return { x: roundRoiValue(x), y: roundRoiValue(y), width, height };
    }
    let left = orig.x;
    let top = orig.y;
    let right = orig.x + orig.width;
    let bottom = orig.y + orig.height;
    if (h.includes("w")) left = clamp01(Math.min(coords.nx, right - MIN_ROI_SIZE));
    if (h.includes("e")) right = clamp01(Math.max(coords.nx, left + MIN_ROI_SIZE));
    if (h.includes("n")) top = clamp01(Math.min(coords.ny, bottom - MIN_ROI_SIZE));
    if (h.includes("s")) bottom = clamp01(Math.max(coords.ny, top + MIN_ROI_SIZE));
    return {
      x: roundRoiValue(left),
      y: roundRoiValue(top),
      width: roundRoiValue(right - left),
      height: roundRoiValue(bottom - top),
    };
  }
  if (lockedRoiRatio !== null && lockedRoiRatio > 0) {
    const dx = coords.nx - drag.startX;
    const dy = coords.ny - drag.startY;
    const goingLeft = dx < 0;
    const goingUp = dy < 0;
    const maxW = Math.max(MIN_ROI_SIZE, goingLeft ? drag.startX : 1 - drag.startX);
    const maxH = Math.max(MIN_ROI_SIZE, goingUp ? drag.startY : 1 - drag.startY);
    const rawW = Math.abs(dx);
    const rawH = Math.abs(dy);
    const primary = rawW >= rawH * lockedRoiRatio ? "width" : "height";
    const { width, height } = fitLockedRoiDimensions(rawW, rawH, maxW, maxH, lockedRoiRatio, primary, MIN_ROI_SIZE);
    const x = Math.max(0, Math.min(1 - width, goingLeft ? drag.startX - width : drag.startX));
    const y = Math.max(0, Math.min(1 - height, goingUp ? drag.startY - height : drag.startY));
    return { x: roundRoiValue(x), y: roundRoiValue(y), width, height };
  }
  const x = Math.min(drag.startX, coords.nx);
  const y = Math.min(drag.startY, coords.ny);
  const width = Math.max(MIN_ROI_SIZE, Math.min(1 - x, Math.abs(coords.nx - drag.startX)));
  const height = Math.max(MIN_ROI_SIZE, Math.min(1 - y, Math.abs(coords.ny - drag.startY)));
  return {
    x: roundRoiValue(x),
    y: roundRoiValue(y),
    width: roundRoiValue(width),
    height: roundRoiValue(height),
  };
}

export function computeFrameStageDimensions(framePreview: { width: number; height: number } | null): {
  aspectRatio: number;
  widthPct: number;
  heightPct: number;
} {
  const aspectRatio =
    framePreview && framePreview.width > 0 && framePreview.height > 0
      ? framePreview.width / framePreview.height
      : 16 / 9;
  const widthPct = aspectRatio <= PREVIEW_STAGE_ASPECT ? (aspectRatio / PREVIEW_STAGE_ASPECT) * 100 : 100;
  const heightPct = aspectRatio > PREVIEW_STAGE_ASPECT ? (PREVIEW_STAGE_ASPECT / aspectRatio) * 100 : 100;
  return { aspectRatio, widthPct, heightPct };
}

export function formatTimestamp(ms: number): string {
  const totalSeconds = Math.max(0, Math.floor(ms / 1000));
  const hours = Math.floor(totalSeconds / 3600);
  const minutes = Math.floor((totalSeconds % 3600) / 60);
  const seconds = totalSeconds % 60;
  const pad = (n: number) => String(n).padStart(2, "0");
  return hours > 0 ? `${hours}:${pad(minutes)}:${pad(seconds)}` : `${pad(minutes)}:${pad(seconds)}`;
}

export function hardcodedOutputName(mediaPath: string): string {
  const basename = mediaPath.split(/[\\/]/).pop() || "film";
  const stem =
    basename
      .replace(/\.[^.]+$/, "")
      .replace(/[<>:"/\\|?*\x00-\x1f]/g, "_")
      .replace(/\s+/g, "_")
      .replace(/[. ]+$/, "") || "film";
  return `${stem}_hardcoded.srt`;
}
