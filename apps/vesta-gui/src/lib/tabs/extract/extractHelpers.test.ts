import { beforeEach, describe, expect, it, vi } from "vitest";
import type { Tier } from "$lib/config/translationTiers";
import type { ApiKeyConfig } from "$lib/config/apiKeys";
import {
  ROI_PRESET_BOTTOM,
  applyRoiPercentUpdate,
  clamp01,
  computeFrameStageDimensions,
  computeRoiDragUpdate,
  fitLockedRoiDimensions,
  formatTimestamp,
  hardcodedOutputName,
  roundRoiValue,
} from "./extractRoiMath";
import {
  attachOcrProgressListener,
  buildLocalOcrEntry,
  isExtractableMediaPath,
  isOcrCancellationError,
  isVideoMediaPath,
  ocrLanguageForTrack,
  resolveOcrTiers,
  tiersHaveCloud,
} from "./extractOcrHelpers";

const mocks = vi.hoisted(() => ({
  listen: vi.fn(),
  loadTiers: vi.fn<() => Tier[]>(),
  loadIttTiers: vi.fn<() => Tier[]>(),
  loadAndValidateApiKeys: vi.fn<() => ApiKeyConfig[]>(),
}));

vi.mock("@tauri-apps/api/event", () => ({ listen: mocks.listen }));
vi.mock("$lib/config/translationTiers", () => ({ loadTiers: mocks.loadTiers }));
vi.mock("$lib/config/ittTiers", () => ({ loadIttTiers: mocks.loadIttTiers }));
vi.mock("$lib/config/apiKeys", async (importOriginal) => {
  const actual = await importOriginal<typeof import("$lib/config/apiKeys")>();
  return { ...actual, loadAndValidateApiKeys: mocks.loadAndValidateApiKeys };
});

describe("extractRoiMath", () => {
  it("rounds and clamps ROI coordinates", () => {
    expect(roundRoiValue(0.12349)).toBe(0.123);
    expect(clamp01(-0.5)).toBe(0);
    expect(clamp01(1.5)).toBe(1);
    expect(clamp01(0.42)).toBe(0.42);
  });

  it("fits locked dimensions and applies percent updates", () => {
    expect(fitLockedRoiDimensions(0.6, 0.2, 0.8, 0.4, 2, "width", 0.04)).toEqual({
      width: 0.6,
      height: 0.3,
    });
    const updated = applyRoiPercentUpdate({ ...ROI_PRESET_BOTTOM }, "width", 50, 2);
    expect(updated.width).toBe(0.5);
    expect(updated.height).toBe(0.25);
    expect(applyRoiPercentUpdate({ ...ROI_PRESET_BOTTOM }, "x", Number.NaN, null)).toEqual(ROI_PRESET_BOTTOM);
  });

  it("computes move, resize, and draw drag updates", () => {
    const moved = computeRoiDragUpdate(
      { mode: "move", startX: 0.2, startY: 0.2, originRoi: { x: 0.1, y: 0.1, width: 0.5, height: 0.2 } },
      { nx: 0.9, ny: 0.95 },
      null,
    );
    expect(moved).toEqual({ x: 0.5, y: 0.8, width: 0.5, height: 0.2 });

    const resizedHeightPrimary = computeRoiDragUpdate(
      { mode: "resize", handle: "se", startX: 0.5, startY: 0.3, originRoi: { x: 0.1, y: 0.1, width: 0.4, height: 0.2 } },
      { nx: 0.7, ny: 0.5 },
      2,
    );
    expect(resizedHeightPrimary).toEqual({ x: 0.1, y: 0.1, width: 0.8, height: 0.4 });

    const resizedWidthPrimary = computeRoiDragUpdate(
      { mode: "resize", handle: "se", startX: 0.5, startY: 0.3, originRoi: { x: 0.1, y: 0.1, width: 0.4, height: 0.2 } },
      { nx: 0.7, ny: 0.35 },
      2,
    );
    expect(resizedWidthPrimary).toEqual({ x: 0.1, y: 0.1, width: 0.6, height: 0.3 });

    const drawn = computeRoiDragUpdate(
      { mode: "draw", startX: 0.2, startY: 0.3, originRoi: ROI_PRESET_BOTTOM },
      { nx: 0.6, ny: 0.7 },
      null,
    );
    expect(drawn).toEqual({ x: 0.2, y: 0.3, width: 0.4, height: 0.4 });
  });

  it("computes frame stage aspect dimensions, timestamps, and hardcoded output names", () => {
    const standard = computeFrameStageDimensions({ width: 1920, height: 1080 });
    expect(standard.heightPct).toBe(100);
    expect(standard.widthPct).toBeCloseTo(((16 / 9) / (21 / 9)) * 100, 3);

    const ultrawide = computeFrameStageDimensions({ width: 3200, height: 1000 });
    expect(ultrawide.widthPct).toBe(100);
    expect(ultrawide.heightPct).toBeCloseTo(((21 / 9) / 3.2) * 100, 3);

    expect(formatTimestamp(65000)).toBe("01:05");
    expect(formatTimestamp(3661000)).toBe("1:01:01");
    expect(hardcodedOutputName("/movies/My Film?.mkv")).toBe("My_Film__hardcoded.srt");
  });
});

describe("extractOcrHelpers", () => {
  beforeEach(() => {
    mocks.listen.mockReset();
    mocks.loadTiers.mockReturnValue([]);
    mocks.loadIttTiers.mockReturnValue([]);
    mocks.loadAndValidateApiKeys.mockReturnValue([]);
  });

  it("classifies media paths and resolves track OCR language", () => {
    expect(isVideoMediaPath("/tmp/clip.mkv")).toBe(true);
    expect(isVideoMediaPath("/tmp/audio.mp3")).toBe(false);
    expect(isExtractableMediaPath("/tmp/audio.mp3")).toBe(true);
    expect(ocrLanguageForTrack({ index: 0, codec: "pgs", language: "eng", title: "", text_based: false })).toBe("en");
    expect(ocrLanguageForTrack({ index: 1, codec: "pgs", language: "und", title: "", text_based: false })).toBeNull();
  });

  it("builds local OCR tier and resolves cloud vs kill-switch tiers", () => {
    const local = buildLocalOcrEntry(
      [
        { id: "m1", name: "M1", size: "10MB", downloaded: false },
        { id: "m2", name: "M2", size: "10MB", downloaded: true },
      ],
      "m1",
    );
    expect(local?.provider).toBe("local_ocr");
    expect(local?.model).toBe("m2");

    expect(resolveOcrTiers(true, null)).toBeNull();
    expect(resolveOcrTiers(true, local)).toEqual([[local]]);

    mocks.loadTiers.mockReturnValue([
      { id: "t1", entries: [{ id: "e1", provider: "google", apiKeyId: "k1", model: "gemini-2.5-flash" }] },
    ]);
    mocks.loadAndValidateApiKeys.mockReturnValue([
      { id: "k1", name: "Google", apiType: "google", apiKey: "AIza-key", capabilities: ["llm"] },
    ]);
    const tiers = resolveOcrTiers(false, local);
    expect(tiers).toHaveLength(2);
    expect(tiersHaveCloud(tiers!)).toBe(true);
    expect(tiersHaveCloud([[local!]])).toBe(false);
  });

  it("detects OCR cancellation errors and attaches/cleans up progress listener", async () => {
    expect(isOcrCancellationError(new Error("boom"), true)).toBe(true);
    expect(isOcrCancellationError(new Error("Task cancelled by user"), false)).toBe(true);
    expect(isOcrCancellationError(new Error("Network timeout"), false)).toBe(false);

    const unlisten = vi.fn();
    let handler: ((event: { payload?: unknown }) => void) | null = null;
    mocks.listen.mockImplementation(async (_event, cb) => {
      handler = cb;
      return unlisten;
    });
    const progress = vi.fn();
    const unlistenChange = vi.fn();
    const detach = await attachOcrProgressListener({
      isActive: () => true,
      onProgress: progress,
      onUnlistenChange: unlistenChange,
    });
    expect(unlistenChange).toHaveBeenCalledWith(unlisten);
    handler!({ payload: { stage: "ocr", message: "step", percentage: 50, current: 1, total: 2 } });
    expect(progress).toHaveBeenCalledWith({ percentage: 50, current: 1, total: 2, message: "step" });
    detach();
    expect(unlisten).toHaveBeenCalledOnce();
    expect(unlistenChange).toHaveBeenLastCalledWith(null);
  });
});
