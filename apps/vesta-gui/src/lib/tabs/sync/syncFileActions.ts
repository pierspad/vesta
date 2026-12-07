import { invokeCommand as invoke } from "$lib/services/tauriClient";
import { autoSyncStore } from "$lib/stores/autoSyncStore.svelte";
import { guardedOpen, guardedSave } from "$lib/utils/dialogGuard";
import { errorMessage } from "$lib/utils/errorMessage";
import { getFileName } from "$lib/utils/models";
import {
  SYNC_MEDIA_EXTENSIONS,
  isSyncMediaFile,
  isSyncSrtFile,
  type AnchorInfo,
  type SyncStatus,
} from "./syncFormatters";

export type SyncTranslateFn = (key: string, params?: Record<string, string | number>) => string;
export type SyncSnackbarFn = (
  message: string,
  level?: "success" | "info" | "warning" | "error",
) => void;

export interface SyncFileHost {
  readonly isPreparingMedia: boolean;
  readonly syncEditBusy: boolean;
  readonly status: SyncStatus | null;
  setStatus: (status: SyncStatus) => void;
  attachMediaFile: (filePath: string) => Promise<void>;
  resetLocalSessionState: (clearCollections: boolean) => void;
  loadSubtitles: () => Promise<void>;
  loadAnchors: () => Promise<AnchorInfo[] | null>;
  setWizardHistory: (ids: number[]) => void;
  setShowSaveSuggestion: (value: boolean) => void;
  computeNextCheckpoint: () => number | null;
  goToCheckpoint: (
    id: number,
    options?: { updateList?: boolean; scrollList?: boolean; autoplay?: boolean },
  ) => Promise<void>;
  advanceWizard: () => Promise<void>;
  openSubtitleFile: (path: string, videoPath?: string) => Promise<void>;
  showSnackbar: SyncSnackbarFn;
  readonly t: SyncTranslateFn;
  debug: (message: string, payload?: Record<string, unknown>) => void;
}

/** Query downloaded Whisper models so auto-sync UI can check availability. */
export async function checkWhisperModelsForAutoSync(): Promise<void> {
  try {
    const models = await invoke<Array<{ id: string; downloaded: boolean }>>(
      "transcribe_list_models",
    );
    autoSyncStore.whisperModelsAvailable = models
      .filter((m) => m.downloaded)
      .map((m) => m.id);
  } catch {
    autoSyncStore.whisperModelsAvailable = [];
  }
}

/** Ask the backend for a matching video/audio file beside the loaded SRT and attach it. */
export async function suggestAutoMediaForSrt(
  srtPath: string,
  ctx: Pick<SyncFileHost, "attachMediaFile" | "showSnackbar" | "t" | "debug">,
): Promise<void> {
  try {
    const suggestedPath = await invoke<string | null>("sync_suggest_media_for_srt", {
      srtPath,
    });
    if (!suggestedPath) return;

    await ctx.attachMediaFile(suggestedPath);
    ctx.showSnackbar(
      `${ctx.t("sync.inputMediaFile")} · ${getFileName(suggestedPath)}`,
      "success",
    );
  } catch (e) {
    ctx.debug("auto-media-suggestion-failed", { error: String(e) });
  }
}

/** Load an SRT file, reset workspace state, populate checkpoints, and attach or suggest media. */
export async function openSyncSubtitleFile(
  path: string,
  videoPath: string,
  ctx: SyncFileHost,
): Promise<void> {
  ctx.setStatus(await invoke<SyncStatus>("sync_load_srt", { path }));
  ctx.resetLocalSessionState(false);
  await ctx.loadSubtitles();
  await ctx.loadAnchors();
  ctx.setWizardHistory([]);
  ctx.setShowSaveSuggestion(false);
  const nextId = ctx.computeNextCheckpoint();
  if (nextId !== null) {
    await ctx.goToCheckpoint(nextId, { updateList: false, scrollList: false, autoplay: false });
  }
  if (videoPath) {
    try {
      await ctx.attachMediaFile(videoPath);
    } catch (error) {
      ctx.showSnackbar(`${ctx.t("sync.errorLoadingAudio")} ${errorMessage(error)}`, "error");
    }
  } else {
    await suggestAutoMediaForSrt(path, ctx);
  }
}

/** Open a file picker for an SRT file and load it into the sync workspace. */
export async function pickSrtFile(
  ctx: Pick<SyncFileHost, "isPreparingMedia" | "openSubtitleFile" | "showSnackbar" | "t">,
): Promise<void> {
  if (ctx.isPreparingMedia) return;
  try {
    const selected = await guardedOpen({
      multiple: false,
      filters: [{ name: ctx.t("sync.inputSrtFile"), extensions: ["srt"] }],
    });
    if (selected) {
      await ctx.openSubtitleFile(selected as string);
    }
  } catch (e) {
    ctx.showSnackbar(`${ctx.t("sync.errorLoadingSrt")} ${errorMessage(e)}`, "error");
  }
}

/** Open a file picker for an audio/video file and attach it to the sync session. */
export async function pickSyncMediaFile(
  ctx: Pick<SyncFileHost, "isPreparingMedia" | "attachMediaFile" | "showSnackbar" | "t">,
): Promise<void> {
  if (ctx.isPreparingMedia) return;
  try {
    const selected = await guardedOpen({
      multiple: false,
      filters: [
        {
          name: ctx.t("flashcards.mediaFiles"),
          extensions: SYNC_MEDIA_EXTENSIONS,
        },
      ],
    });
    if (selected) {
      await ctx.attachMediaFile(selected as string);
    }
  } catch (e) {
    ctx.showSnackbar(`${ctx.t("sync.errorLoadingAudio")} ${errorMessage(e)}`, "error");
  }
}

/** Prompt for an output path and write the synced SRT file. */
export async function saveSyncedSrtFile(
  ctx: Pick<SyncFileHost, "status" | "showSnackbar" | "t">,
): Promise<void> {
  console.debug("[SyncTab] saveFile");
  try {
    const selected = await guardedSave({
      filters: [{ name: ctx.t("sync.inputSrtFile"), extensions: ["srt"] }],
      defaultPath: ctx.status?.srt_path?.replace(/\.srt$/i, ".synced.srt"),
    });
    if (selected) {
      await invoke<string>("sync_save_file", { outputPath: selected });
      ctx.showSnackbar(`${ctx.t("sync.fileSaved")} ${selected}`, "success");
    }
  } catch (e) {
    ctx.showSnackbar(`${ctx.t("sync.errorSaving")} ${errorMessage(e)}`, "error");
  }
}

/** Prompt for a path and save the current sync session JSON. */
export async function saveSyncSessionFile(
  ctx: Pick<SyncFileHost, "showSnackbar" | "t">,
): Promise<void> {
  console.debug("[SyncTab] saveSession");
  try {
    const selected = await guardedSave({
      filters: [{ name: ctx.t("sync.sessionFiles"), extensions: ["json"] }],
    });
    if (selected) {
      await invoke<string>("sync_save_session", { sessionPath: selected });
      ctx.showSnackbar(`${ctx.t("sync.sessionSaved")} ${selected}`, "success");
    }
  } catch (e) {
    ctx.showSnackbar(`${ctx.t("sync.errorSaving")} ${errorMessage(e)}`, "error");
  }
}

/** Prompt for a saved sync session JSON and restore subtitles, anchors, and checkpoint position. */
export async function loadSyncSessionFile(
  ctx: Pick<
    SyncFileHost,
    | "setStatus"
    | "loadSubtitles"
    | "loadAnchors"
    | "setWizardHistory"
    | "computeNextCheckpoint"
    | "goToCheckpoint"
    | "showSnackbar"
    | "t"
  >,
): Promise<void> {
  console.debug("[SyncTab] loadSession");
  try {
    const selected = await guardedOpen({
      filters: [{ name: ctx.t("sync.sessionFiles"), extensions: ["json"] }],
    });
    if (selected) {
      ctx.setStatus(
        await invoke<SyncStatus>("sync_load_session", {
          sessionPath: selected as string,
        }),
      );
      await ctx.loadSubtitles();
      const loadedAnchors = (await ctx.loadAnchors()) ?? [];
      ctx.setWizardHistory(loadedAnchors.map((a) => a.subtitle_id));
      const nextId = ctx.computeNextCheckpoint();
      if (nextId !== null) {
        await ctx.goToCheckpoint(nextId, {
          updateList: false,
          scrollList: false,
          autoplay: false,
        });
      }
    }
  } catch (e) {
    ctx.showSnackbar(`${ctx.t("sync.errorLoadingSrt")} ${errorMessage(e)}`, "error");
  }
}

/** Reset the backend sync state and clear all local subtitles, anchors, and media playback. */
export async function resetSyncWorkspace(
  ctx: Pick<SyncFileHost, "syncEditBusy" | "setStatus" | "resetLocalSessionState" | "showSnackbar" | "t">,
  closeResetModal: () => void,
): Promise<void> {
  if (ctx.syncEditBusy) return;
  closeResetModal();
  console.debug("[SyncTab] confirmReset");
  try {
    ctx.setStatus(await invoke<SyncStatus>("sync_reset"));
    ctx.resetLocalSessionState(true);
  } catch (e) {
    ctx.showSnackbar(`${ctx.t("sync.errorSaving")} ${errorMessage(e)}`, "error");
  }
}

/** Handle files dropped onto the Sync workspace, loading SRTs before media files. */
export async function processDroppedSyncPaths(
  paths: string[],
  ctx: SyncFileHost,
): Promise<void> {
  if (paths.length === 0 || ctx.isPreparingMedia || ctx.syncEditBusy) return;

  // Sort paths so SRT files are processed first
  const sortedPaths = [...paths].sort((a, b) => {
    const isASrt = isSyncSrtFile(a);
    const isBSrt = isSyncSrtFile(b);
    if (isASrt && !isBSrt) return -1;
    if (!isASrt && isBSrt) return 1;
    return 0;
  });

  const hasDroppedMedia = sortedPaths.some((filePath) => isSyncMediaFile(getFileName(filePath)));

  for (const filePath of sortedPaths) {
    const fileName = getFileName(filePath);
    if (isSyncSrtFile(fileName)) {
      try {
        ctx.setStatus(
          await invoke<SyncStatus>("sync_load_srt", {
            path: filePath,
          }),
        );
        ctx.resetLocalSessionState(false);
        await ctx.loadSubtitles();
        await ctx.loadAnchors();
        ctx.setWizardHistory([]);
        ctx.setShowSaveSuggestion(false);
        await ctx.advanceWizard();
        if (!hasDroppedMedia) {
          await suggestAutoMediaForSrt(filePath, ctx);
        }
      } catch (e) {
        ctx.showSnackbar(`${ctx.t("sync.errorLoadingSrt")} ${errorMessage(e)}`, "error");
      }
    } else if (isSyncMediaFile(fileName)) {
      if (!ctx.status?.is_loaded) {
        ctx.showSnackbar(ctx.t("sync.dropSrtFirst"), "warning");
        return;
      }
      try {
        await ctx.attachMediaFile(filePath);
      } catch (e) {
        ctx.showSnackbar(`${ctx.t("sync.errorLoadingAudio")} ${errorMessage(e)}`, "error");
      }
    }
  }
}
