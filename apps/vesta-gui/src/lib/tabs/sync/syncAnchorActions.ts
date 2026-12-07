import { invokeCommand as invoke } from "$lib/services/tauriClient";
import { errorMessage } from "$lib/utils/errorMessage";
import {
  computeNextSyncCheckpoint,
  type AnchorInfo,
  type SubtitleInfo,
  type SyncStatus,
} from "./syncFormatters";
import type { SyncSnackbarFn, SyncTranslateFn } from "./syncFileActions";

export interface SyncAnchorHost {
  readonly active: boolean;
  readonly syncEditBusy: boolean;
  readonly showResetModal: boolean;
  readonly status: SyncStatus | null;
  readonly totalPages: number;
  readonly pageSize: number;
  readonly currentPage: number;
  readonly anchors: AnchorInfo[];
  readonly manualAnchors: AnchorInfo[];
  readonly wizardSubtitle: SubtitleInfo | null;
  readonly wizardHistory: number[];
  readonly hasPlayableAudio: boolean;
  readonly offsetAdjustment: number;
  readonly isNavigating: boolean;
  readonly subtitleListElement: HTMLDivElement | null;
  setStatus: (status: SyncStatus) => void;
  setCurrentPage: (page: number) => void;
  setSubtitles: (subtitles: SubtitleInfo[]) => void;
  setAnchors: (anchors: AnchorInfo[]) => void;
  setWizardSubtitle: (sub: SubtitleInfo | null) => void;
  setWizardHistory: (ids: number[]) => void;
  setShowSaveSuggestion: (value: boolean) => void;
  setConfirming: (value: boolean) => void;
  setChangingHistory: (value: boolean) => void;
  setNavigating: (value: boolean) => void;
  resetOffset: () => void;
  seekToSubtitleStart: (sub: SubtitleInfo) => void;
  scrollToSubtitle: (id: number) => void;
  safePlayAudio: (source: string) => Promise<boolean>;
  pauseMedia: () => void;
  closeContextMenu: () => void;
  clearSingleClickTimer: () => void;
  showSnackbar: SyncSnackbarFn;
  readonly t: SyncTranslateFn;
  debug: (message: string, payload?: Record<string, unknown>) => void;
}

const pendingScrollTimers = new Set<ReturnType<typeof setTimeout>>();

/** Clears any pending scroll-to-subtitle timers scheduled by sync anchor actions. */
export function clearPendingSyncAnchorTimers(): void {
  for (const timer of pendingScrollTimers) {
    clearTimeout(timer);
  }
  pendingScrollTimers.clear();
}

function scheduleScrollToSubtitle(
  ctx: Pick<SyncAnchorHost, "active" | "scrollToSubtitle">,
  id: number,
): void {
  clearPendingSyncAnchorTimers();
  if (!ctx.active) return;
  const timer = setTimeout(() => {
    pendingScrollTimers.delete(timer);
    if (ctx.active) ctx.scrollToSubtitle(id);
  }, 50);
  pendingScrollTimers.add(timer);
}

/** Load one paginated slice of subtitles and scroll the subtitle list panel to top. */
export async function loadSubtitlePage(
  page: number,
  ctx: Pick<
    SyncAnchorHost,
    | "status"
    | "pageSize"
    | "totalPages"
    | "setCurrentPage"
    | "setSubtitles"
    | "subtitleListElement"
    | "showSnackbar"
    | "t"
  >,
): Promise<void> {
  if (!ctx.status || ctx.status.total_subtitles === 0) return;
  let targetPage = page;
  if (targetPage < 1) targetPage = 1;
  if (targetPage > ctx.totalPages) targetPage = ctx.totalPages;
  ctx.setCurrentPage(targetPage);
  const startId = (targetPage - 1) * ctx.pageSize + 1;
  try {
    const items = await invoke<SubtitleInfo[]>("sync_get_subtitles_range", {
      startId,
      count: ctx.pageSize,
    });
    ctx.setSubtitles(items);
    if (ctx.subtitleListElement) {
      ctx.subtitleListElement.closest(".glass-card")?.scrollIntoView({ block: "start" });
    }
  } catch (e) {
    ctx.showSnackbar(`${ctx.t("sync.errorLoadingSrt")} ${errorMessage(e)}`, "error");
  }
}

/** Fetch the current sync anchors from the backend and update state. */
export async function fetchSyncAnchors(
  ctx: Pick<SyncAnchorHost, "setAnchors" | "showSnackbar" | "t">,
): Promise<AnchorInfo[] | null> {
  console.debug("[SyncTab] loadAnchors");
  try {
    const items = await invoke<AnchorInfo[]>("sync_get_anchors");
    ctx.setAnchors(items);
    return items;
  } catch (e) {
    ctx.showSnackbar(`${ctx.t("sync.errorAddingAnchor")} ${errorMessage(e)}`, "error");
    return null;
  }
}

/** Focus a subtitle in the wizard and list, optionally starting media playback. */
export async function focusSyncSubtitle(
  sub: SubtitleInfo,
  ctx: SyncAnchorHost,
  autoplay: boolean,
): Promise<void> {
  if (ctx.isNavigating) return;
  ctx.setNavigating(true);
  try {
    if (autoplay) ctx.debug("playSubtitleFromList", { subtitleId: sub.id });
    ctx.setWizardSubtitle(sub);
    ctx.resetOffset();
    ctx.setShowSaveSuggestion(false);
    if (!ctx.wizardHistory.includes(sub.id)) {
      ctx.setWizardHistory([...ctx.wizardHistory, sub.id]);
    }
    ctx.seekToSubtitleStart(sub);
    ctx.scrollToSubtitle(sub.id);
    if (autoplay) await ctx.safePlayAudio("playSubtitleFromList");
  } finally {
    ctx.setNavigating(false);
  }
}

/** Load a checkpoint subtitle by ID, update wizard focus, optionally reload the list, and autoplay. */
export async function navigateToSyncCheckpoint(
  id: number,
  ctx: SyncAnchorHost,
  options: { updateList?: boolean; scrollList?: boolean; autoplay?: boolean } = {},
): Promise<void> {
  console.debug(`[SyncTab] goToCheckpoint(${id}) called, isNavigating=${ctx.isNavigating}`);
  if (ctx.isNavigating) return;
  const { updateList = true, scrollList = true, autoplay = true } = options;
  ctx.setNavigating(true);
  try {
    const sub = await invoke<SubtitleInfo>("sync_get_subtitle", { id });
    if (!ctx.active) return;
    ctx.setWizardSubtitle(sub);
    ctx.resetOffset();
    if (!ctx.wizardHistory.includes(id)) {
      ctx.setWizardHistory([...ctx.wizardHistory, id]);
    }
    ctx.seekToSubtitleStart(sub);
    if (updateList) {
      console.debug(`[SyncTab] loadSubtitlesAround(${id})`);
      await loadSubtitlePage(Math.ceil(id / ctx.pageSize), ctx);
      if (!ctx.active) return;
    }
    if (scrollList) {
      scheduleScrollToSubtitle(ctx, id);
    } else if (ctx.subtitleListElement) {
      ctx.subtitleListElement.closest(".glass-card")?.scrollIntoView({ block: "start" });
    }
    if (autoplay && ctx.active) {
      void ctx.safePlayAudio("goToCheckpoint");
    }
  } catch (e) {
    ctx.showSnackbar(`${ctx.t("sync.subtitleLoadFailed")} — ${errorMessage(e)}`, "error");
  } finally {
    ctx.setNavigating(false);
  }
}

/** Advance the sync wizard to the next suggested checkpoint or show the save prompt when done. */
export async function advanceSyncWizard(ctx: SyncAnchorHost): Promise<void> {
  console.debug("[SyncTab] advanceWizard called");
  const nextId = computeNextSyncCheckpoint(ctx.status, ctx.wizardHistory, ctx.manualAnchors);
  if (nextId === null) {
    ctx.setShowSaveSuggestion(true);
    ctx.setWizardSubtitle(null);
    ctx.pauseMedia();
    return;
  }
  ctx.setShowSaveSuggestion(false);
  await navigateToSyncCheckpoint(nextId, ctx);
}

/** Commit the active wizard checkpoint offset as a manual anchor and advance the wizard. */
export async function confirmCheckpointAnchor(ctx: SyncAnchorHost): Promise<void> {
  console.debug("[SyncTab] confirmCurrentCheckpoint called");
  if (ctx.syncEditBusy) {
    ctx.debug("confirmCurrentCheckpoint ignored (already running)");
    return;
  }
  if (!ctx.status?.is_loaded || ctx.showResetModal || !ctx.wizardSubtitle) return;
  if (!ctx.hasPlayableAudio) {
    ctx.showSnackbar(ctx.t("sync.needAudioForAnchor"), "warning");
    return;
  }

  const subtitleId = ctx.wizardSubtitle.id;
  const correctedTime = ctx.wizardSubtitle.synced_start_ms + ctx.offsetAdjustment;
  ctx.setConfirming(true);

  try {
    ctx.debug("confirmCurrentCheckpoint start", {
      subtitleId,
      correctedTime: Math.round(correctedTime),
      offsetAdjustment: ctx.offsetAdjustment,
    });
    ctx.setStatus(
      await invoke<SyncStatus>("sync_add_anchor", {
        subtitleId,
        correctedTimeMs: Math.round(correctedTime),
      }),
    );
    await loadSubtitlePage(ctx.currentPage, ctx);
    await fetchSyncAnchors(ctx);

    const updated = await invoke<SubtitleInfo>("sync_get_subtitle", {
      id: subtitleId,
    });
    if (!ctx.active || !ctx.wizardSubtitle) return;
    ctx.setWizardSubtitle(updated);

    ctx.resetOffset();
    await advanceSyncWizard(ctx);
    ctx.debug("confirmCurrentCheckpoint completed", {
      subtitleId: updated.id,
    });
  } catch (e) {
    ctx.showSnackbar(`${ctx.t("sync.errorAddingAnchor")} ${errorMessage(e)}`, "error");
    ctx.debug("confirmCurrentCheckpoint failed", { error: String(e) });
  } finally {
    ctx.setConfirming(false);
  }
}

/** Remove an existing anchor for a subtitle and focus that checkpoint without autoplay. */
export async function removeCheckpointAnchor(
  subtitleId: number,
  ctx: SyncAnchorHost,
): Promise<void> {
  if (ctx.syncEditBusy) return;
  ctx.setChangingHistory(true);
  try {
    ctx.setStatus(await invoke<SyncStatus>("sync_remove_anchor", { subtitleId }));
    await loadSubtitlePage(ctx.currentPage, ctx);
    await fetchSyncAnchors(ctx);
    ctx.setWizardHistory(ctx.wizardHistory.filter((id) => id !== subtitleId));
    ctx.setShowSaveSuggestion(false);
    await navigateToSyncCheckpoint(subtitleId, ctx, { autoplay: false });
  } catch (e) {
    ctx.showSnackbar(`${ctx.t("sync.errorRemovingAnchor")} ${errorMessage(e)}`, "error");
  } finally {
    ctx.setChangingHistory(false);
  }
}

/** Look up a subtitle by numeric ID and navigate the wizard and list to it. */
export async function lookupSubtitleById(
  rawId: string,
  ctx: SyncAnchorHost & {
    goToSubtitleManual: (sub: SubtitleInfo) => Promise<void>;
    clearInput: () => void;
  },
): Promise<void> {
  const id = parseInt(rawId);
  if (isNaN(id) || id < 1) return;
  try {
    const sub = await invoke<SubtitleInfo>("sync_get_subtitle", { id });
    if (!ctx.active) return;
    await ctx.goToSubtitleManual(sub);
    if (!ctx.active) return;
    await loadSubtitlePage(Math.ceil(id / ctx.pageSize), ctx);
    if (!ctx.active) return;
    scheduleScrollToSubtitle(ctx, id);
    ctx.clearInput();
  } catch {
    if (ctx.active) {
      ctx.showSnackbar(ctx.t("sync.subtitleNotFound", { id }), "warning");
    }
  }
}

/** Return the first subtitle ID whose anchor timing or manual status changed across history steps. */
export function findChangedAnchorId(
  previous: AnchorInfo[],
  nextAnchors: AnchorInfo[],
): number | null {
  const changed = [...previous, ...nextAnchors].find((anchor) => {
    const old = previous.find((a) => a.subtitle_id === anchor.subtitle_id);
    const next = nextAnchors.find((a) => a.subtitle_id === anchor.subtitle_id);
    return (
      old?.corrected_time_ms !== next?.corrected_time_ms ||
      old?.is_manual !== next?.is_manual
    );
  });
  return changed?.subtitle_id ?? null;
}

/** Execute a sync undo or redo step and refocus the affected checkpoint. */
export async function stepSyncHistory(
  direction: "undo" | "redo",
  ctx: SyncAnchorHost,
): Promise<void> {
  if (ctx.syncEditBusy || !ctx.status?.[direction === "undo" ? "can_undo" : "can_redo"]) return;
  ctx.setChangingHistory(true);
  ctx.pauseMedia();
  ctx.closeContextMenu();
  ctx.clearSingleClickTimer();
  const previousAnchors = ctx.anchors;
  try {
    ctx.setStatus(
      direction === "undo"
        ? await invoke<SyncStatus>("sync_undo")
        : await invoke<SyncStatus>("sync_redo"),
    );
    const loadedAnchors = (await fetchSyncAnchors(ctx)) ?? [];
    await loadSubtitlePage(ctx.currentPage, ctx);
    ctx.setWizardHistory(
      loadedAnchors.filter((anchor) => anchor.is_manual).map((anchor) => anchor.subtitle_id),
    );
    ctx.setShowSaveSuggestion(false);
    const changedId = findChangedAnchorId(previousAnchors, loadedAnchors);
    if (changedId !== null) {
      await navigateToSyncCheckpoint(changedId, ctx, { autoplay: false });
    } else if (ctx.wizardSubtitle) {
      await navigateToSyncCheckpoint(ctx.wizardSubtitle.id, ctx, { autoplay: false });
    }
  } catch (error) {
    ctx.showSnackbar(errorMessage(error), "error");
  } finally {
    ctx.setChangingHistory(false);
  }
}
