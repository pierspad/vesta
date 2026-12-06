import { listen, type UnlistenFn } from "@tauri-apps/api/event";
import { loadTiers } from "$lib/config/translationTiers";
import { loadIttTiers } from "$lib/config/ittTiers";
import { loadAndValidateApiKeys } from "$lib/config/apiKeys";
import { buildTiersPayload, type TierEntryPayload } from "$lib/config/llmTiers";
import { ocrModelsStore } from "$lib/stores/ocrModelsStore.svelte";
import type { OcrModel } from "$lib/services/ocr";
import { describeSubtitleTrack } from "$lib/utils/subtitleTracks";
import { errorMessage } from "$lib/utils/errorMessage";

export interface Track {
  index: number;
  codec: string;
  language: string;
  title: string;
  text_based: boolean;
}

export interface OcrProgressPayload {
  stage: string;
  message: string;
  percentage: number;
  current: number;
  total: number;
}

const VIDEO_MEDIA_RE = /\.(mkv|mp4|m4v|avi|mov|webm|ts)$/i;
const EXTRACTABLE_MEDIA_RE = /\.(mkv|mp4|m4v|avi|mov|webm|ts|mp3|flac|m4a|wav|ogg|aac)$/i;

export function isVideoMediaPath(mediaPath: string): boolean {
  return VIDEO_MEDIA_RE.test(mediaPath);
}

export function isExtractableMediaPath(mediaPath: string): boolean {
  return EXTRACTABLE_MEDIA_RE.test(mediaPath);
}

export function ocrLanguageForTrack(track: Track): string | null {
  return describeSubtitleTrack(track).code ?? (track.language && track.language !== "und" ? track.language : null);
}

export function buildLocalOcrEntry(
  models: OcrModel[] = ocrModelsStore.ocrModels,
  defaultOcrModel: string = ocrModelsStore.defaultOcrModel,
): TierEntryPayload | null {
  const localModel =
    models.find((model) => model.id === defaultOcrModel && model.downloaded) ??
    models.find((model) => model.downloaded);
  if (!localModel) return null;
  return {
    provider: "local_ocr",
    model: localModel.id,
    api_key: null,
    api_url: null,
    rpm: null,
    max_requests: null,
  };
}

export function tiersHaveCloud(tiers: TierEntryPayload[][]): boolean {
  return tiers.some((tier) => tier.some((entry) => entry.provider !== "local_ocr"));
}

export function resolveOcrTiers(
  killSwitchActive: boolean,
  localEntry: TierEntryPayload | null = buildLocalOcrEntry(),
): TierEntryPayload[][] | null {
  if (killSwitchActive) {
    return localEntry ? [[localEntry]] : null;
  }
  const keys = loadAndValidateApiKeys();
  const ittTiers = buildTiersPayload(loadIttTiers(), keys, "itt");
  const visionTiers = ittTiers ?? buildTiersPayload(loadTiers(), keys, "llm");
  const alreadyHasLocal = visionTiers?.some((tier) => tier.some((entry) => entry.provider === "local_ocr")) ?? false;
  if (visionTiers && localEntry && !alreadyHasLocal) return [...visionTiers, [localEntry]];
  if (visionTiers) return visionTiers;
  if (localEntry) return [[localEntry]];
  return null;
}

export function isOcrCancellationError(error: unknown, cancelling: boolean): boolean {
  return cancelling || /\bcancel(?:l?(?:ed|ing))?\b/i.test(errorMessage(error, ""));
}

export async function attachOcrProgressListener(options: {
  isActive: () => boolean;
  onProgress: (progress: { percentage: number; current: number; total: number; message: string }) => void;
  onUnlistenChange?: (unlisten: UnlistenFn | null) => void;
}): Promise<() => void> {
  let localUnlisten: UnlistenFn | null = null;
  try {
    const unlistenFn = await listen<OcrProgressPayload>("ocr-progress", (event) => {
      if (!options.isActive()) return;
      const payload = event?.payload;
      if (!payload) return;
      options.onProgress({
        percentage: payload.percentage,
        current: payload.current,
        total: payload.total,
        message: payload.message,
      });
    });
    if (typeof unlistenFn === "function") {
      if (!options.isActive()) {
        unlistenFn();
      } else {
        localUnlisten = unlistenFn;
        options.onUnlistenChange?.(unlistenFn);
      }
    }
  } catch {
    // Ignore listener registration errors in mocked or non-Tauri environments.
  }
  return () => {
    if (localUnlisten) {
      try {
        localUnlisten();
      } catch {
        /* ignore */
      }
      options.onUnlistenChange?.(null);
      localUnlisten = null;
    }
  };
}
