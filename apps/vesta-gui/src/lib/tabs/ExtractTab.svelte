<script lang="ts">
  import { LatestRequest } from "$lib/utils/asyncControl.svelte";
  const downloadedRequests = new LatestRequest();
  const frameRequests = new LatestRequest();
  let disposed = false;
  import WorkflowWorkspace from "$lib/components/WorkflowWorkspace.svelte";
  import SettingsJumpButton from "$lib/components/SettingsJumpButton.svelte";
  import LoadingSpinner from "$lib/components/LoadingSpinner.svelte";
  import ProgressFill from "$lib/components/ProgressFill.svelte";
  import PathPickerField from "$lib/components/PathPickerField.svelte";
  import SubtitlePreviewModal from "$lib/modals/SubtitlePreviewModal.svelte";
  import ExtractEmbeddedPanel from "./extract/ExtractEmbeddedPanel.svelte";
  import ExtractHardcodedPanel from "./extract/ExtractHardcodedPanel.svelte";
  import ExtractFooterBar from "./extract/ExtractFooterBar.svelte";
  import { ROI_PRESET_BOTTOM, hardcodedOutputName } from "./extract/extractRoiMath";
  import {
    type Track,
    attachOcrProgressListener,
    isExtractableMediaPath,
    isOcrCancellationError,
    isVideoMediaPath,
    ocrLanguageForTrack,
    resolveOcrTiers,
    tiersHaveCloud,
  } from "./extract/extractOcrHelpers";
  import { setupWebviewDragDrop } from "$lib/utils/dragDrop";
  import { onMount, onDestroy, untrack } from "svelte";
  import type { UnlistenFn } from "@tauri-apps/api/event";
  import { SubtitlePreviewSession } from "$lib/utils/subtitlePreviewSession";
  import { join } from "@tauri-apps/api/path";
  import { defaultOutputDirectory } from "$lib/utils/defaultOutputDirectory";
  import { aiStore } from "$lib/stores/aiStore.svelte";
  import { guidanceStore } from "$lib/stores/guidanceStore.svelte";
  import { RequirementFeedback } from "$lib/utils/requirementFeedback.svelte";
  const requirements = new RequirementFeedback<"files">();
  import { ocrModelsStore } from "$lib/stores/ocrModelsStore.svelte";
  import { ocrHardcodedSubtitle, ocrVideoPreviewFrame, previewOcrHardcodedSubtitle, type VideoFramePreview, type VideoRoi } from "$lib/services/ocr";
  import type { TierEntryPayload } from "$lib/config/llmTiers";
  import * as vestaConfig from "$lib/config/vestaConfig";
  import { snackbar } from "$lib/stores/snackbarStore.svelte";
  import { invokeCommand as invoke } from "$lib/services/tauriClient";
  import { guardedOpen } from "$lib/utils/dialogGuard";
  import { prepareSubtitleTracks, filterPreparedSubtitleTracks, subtitleOutputName, groupSubtitleTracks, SUBTITLE_PAGE_SIZE } from "$lib/utils/subtitleTracks";
  import { locale, currentLanguage } from "$lib/i18n";
  import { errorMessage } from "$lib/utils/errorMessage";

  let { active = false, onGoToSettings }: {
    active?: boolean;
    onGoToSettings?: (section?: "overview" | "llm" | "whisper" | "itt" | "language" | "anki" | "shortcuts", highlightItemId?: string) => void;
  } = $props();

  let isDraggingOver = $state(false);
  let t = $derived($locale);
  let path = $state("");
  let isVideoMedia = $derived(isVideoMediaPath(path));
  let busy = $state(false);
  let downloadingIndex = $state<number | null>(null);
  let error = $state("");

  let tracks = $state<Track[]>([]);
  let tracksScanned = $state(false);
  let search = $state("");
  let page = $state(0);
  let hasLocalOcr = $derived(ocrModelsStore.downloadedOcrCount > 0);
  let canOcr = $derived(!aiStore.killSwitchActive || hasLocalOcr);
  let prepared = $derived(prepareSubtitleTracks(tracks, $currentLanguage));
  let filtered = $derived(filterPreparedSubtitleTracks(prepared, search));
  let groups = $derived(groupSubtitleTracks(filtered, $currentLanguage));
  let pageCount = $derived(Math.max(1, Math.ceil(groups.length / SUBTITLE_PAGE_SIZE)));
  let visible = $derived(groups.slice(page * SUBTITLE_PAGE_SIZE, (page + 1) * SUBTITLE_PAGE_SIZE));

  let outputDir = $state("");
  let downloaded = $state<number[]>([]);
  let selections = $state<Record<string, number>>({});
  let previewGroups = $derived(groupSubtitleTracks(prepared, $currentLanguage));
  let previewVariants = $derived(previewGroups.find(group => group.tracks.some(track => track.index === previewTrack?.index))?.tracks.filter(track => track.text_based || canOcr) ?? []);
  let previewPosition = $derived(previewVariants.findIndex(track => track.index === previewTrack?.index));

  let previewTrack = $state<Track | null>(null);
  let previewMode = $state<"track" | "hardcoded">("track");
  let previewOpen = $derived(Boolean(previewTrack || previewMode === "hardcoded"));
  let previewText = $state("");
  let previewError = $state("");
  let previewLoading = $state(false);
  let previewSession: SubtitlePreviewSession | null = null;
  let previewRequest = 0;

  let ocrProgress = $state<{ percentage: number; current: number; total: number; message: string } | null>(null);
  let ocrCancelling = $state(false);
  const ocrPreviewCache = new Map<number, string>();
  let ocrUnlisten: UnlistenFn | null = null;
  let ownsOcr = false;
  let activeOcrUsesCloud = false;

  let extractMode = $state<"embedded" | "hardcoded">("embedded");
  let roi = $state<VideoRoi>({ ...ROI_PRESET_BOTTOM });
  let sampleFps = $state(2.5);
  let hardcodedLanguage = $state(vestaConfig.getItem("vesta-default-transcribe-language") || "auto");
  let framePreview = $state<VideoFramePreview | null>(null);
  let frameTimeMs = $state<number | null>(null);
  let loadingFrame = $state(false);
  let extractingHardcoded = $state(false);

  $effect(() => {
    if (!active) { isDraggingOver = false; return; }
    return setupWebviewDragDrop({
      isActive: () => active && !busy && downloadingIndex === null && !extractingHardcoded && !previewOpen,
      setDraggingOver: value => isDraggingOver = value,
      onDrop: paths => {
        const media = paths.find(isExtractableMediaPath);
        if (media) void loadMedia(media);
      },
    });
  });

  $effect(() => { if (page >= pageCount) page = pageCount - 1; });
  $effect(() => { if (aiStore.killSwitchActive && extractMode !== "embedded") extractMode = "embedded"; });
  $effect(() => {
    if (aiStore.killSwitchActive && aiStore.isOcring) {
      untrack(() => {
        if (!ownsOcr || !activeOcrUsesCloud) return;
        if (isPreviewOcrActive()) closePreview();
        else void cancelOcr();
      });
    }
  });

  onMount(() => {
    void ocrModelsStore.refreshModels().catch(() => {});
    void defaultOutputDirectory().then(value => { if (!disposed && !outputDir) { outputDir = value; void refreshDownloaded(); } }).catch(e => { if (!disposed) error = errorMessage(e); });
    const refresh = () => { void refreshDownloaded(); };
    window.addEventListener("focus", refresh);
    return () => window.removeEventListener("focus", refresh);
  });

  onDestroy(() => {
    disposed = true;
    downloadedRequests.invalidate();
    frameRequests.invalidate();
    if (ocrUnlisten) {
      try { ocrUnlisten(); } catch { /* ignore */ }
      ocrUnlisten = null;
    }
    const wasPreviewOcring = isPreviewOcrActive();
    closePreview();
    if (ownsOcr) {
      if (!wasPreviewOcring) void invoke("ocr_cancel").catch(() => {});
      ownsOcr = false;
      activeOcrUsesCloud = false;
      aiStore.isOcring = false;
    }
    ocrPreviewCache.clear();
  });

  async function refreshDownloaded() {
    if (disposed) return;
    const request = downloadedRequests.begin();
    const directory = outputDir;
    const media = path;
    const candidates = tracks;
    if (!directory || !media) { downloaded = []; return; }
    try {
      const names = await invoke<string[]>("existing_subtitle_outputs", { directory, names: candidates.map(track => subtitleOutputName(media, track)) });
      if (request.isCurrent() && directory === outputDir && media === path) downloaded = candidates.filter(track => names.includes(subtitleOutputName(media, track))).map(track => track.index);
    } catch (e) {
      if (request.isCurrent() && directory === outputDir && media === path) error = errorMessage(e);
    }
  }

  async function chooseOutput() {
    if (disposed || busy || downloadingIndex !== null || extractingHardcoded) return;
    busy = true;
    try {
      const selected = await guardedOpen({ directory: true, multiple: false, defaultPath: outputDir || undefined });
      if (disposed) return;
      if (typeof selected === "string") { outputDir = selected; downloaded = []; await refreshDownloaded(); }
    } catch (e) { if (!disposed) error = errorMessage(e); }
    finally { if (!disposed) busy = false; }
  }

  function selectPreview() {
    if (previewMode === "hardcoded") { closePreview(); return; }
    const group = previewGroups.find(group => group.tracks.some(track => track.index === previewTrack?.index));
    if (group && previewTrack) selections = { ...selections, [group.key]: previewTrack.index };
    closePreview();
  }

  function requireOcrTiers(): TierEntryPayload[][] | null {
    const resolved = resolveOcrTiers(aiStore.killSwitchActive);
    if (resolved) return resolved;
    error = t("extract.ocrNoProvider");
    snackbar.show(error, "error");
    return null;
  }

  function isPreviewOcrActive(): boolean {
    return Boolean(previewLoading && (previewMode === "hardcoded" || (previewTrack && !previewTrack.text_based)));
  }

  function closePreview() {
    const cancelOcrPreview = isPreviewOcrActive();
    previewRequest += 1;
    previewSession?.close();
    previewSession = null;
    previewTrack = null;
    previewMode = "track";
    previewText = "";
    previewError = "";
    previewLoading = false;
    if (cancelOcrPreview) void invoke("ocr_cancel").catch(() => {});
  }

  async function cancelOcr() {
    if (ocrCancelling || !aiStore.isOcring) return;
    ocrCancelling = true;
    try { await invoke("ocr_cancel"); }
    catch (e) { if (!disposed) { ocrCancelling = false; snackbar.show(errorMessage(e), "error"); } }
  }

  function releaseOcrOwnership() {
    if (!ownsOcr) return;
    ownsOcr = false;
    activeOcrUsesCloud = false;
    aiStore.isOcring = false;
  }

  function reportOcrOrExtractError(e: unknown, isOcr: boolean) {
    if (disposed) return;
    if (isOcr && isOcrCancellationError(e, ocrCancelling)) {
      snackbar.show(t("extract.ocrCancelled"), "info");
    } else {
      error = errorMessage(e);
      snackbar.show(error, "error");
    }
  }

  async function runOcrPreview(
    mode: "track" | "hardcoded",
    track: Track | null,
    tiers: TierEntryPayload[][],
    fetchPreview: (media: string) => Promise<string>,
    onSuccess?: (text: string) => void,
  ) {
    error = "";
    const media = path;
    const request = ++previewRequest;
    previewMode = mode; previewTrack = track; previewText = ""; previewError = ""; previewLoading = true;
    activeOcrUsesCloud = tiersHaveCloud(tiers);
    ownsOcr = true;
    aiStore.isOcring = true;
    try {
      const text = await fetchPreview(media);
      if (!disposed && request === previewRequest && path === media) {
        onSuccess?.(text);
        previewText = text;
      }
    } catch (e) {
      if (!disposed && request === previewRequest) previewError = errorMessage(e);
    } finally {
      releaseOcrOwnership();
      if (!disposed && request === previewRequest) previewLoading = false;
      if (!disposed) ocrCancelling = false;
    }
  }

  async function preview(track: Track) {
    if (busy || !track || isPreviewOcrActive()) return;
    if (!track.text_based) {
      if (!canOcr || aiStore.isOcring) return;
      const cached = ocrPreviewCache.get(track.index);
      if (cached !== undefined) {
        error = ""; previewRequest += 1;
        previewMode = "track"; previewTrack = track; previewText = cached; previewError = ""; previewLoading = false;
        return;
      }
      const tiers = requireOcrTiers();
      if (!tiers) return;
      await runOcrPreview(
        "track", track, tiers,
        (media) => invoke<string>("preview_ocr_embedded_subtitle", { path: media, index: track.index, language: ocrLanguageForTrack(track), tiers }),
        (text) => ocrPreviewCache.set(track.index, text),
      );
      return;
    }
    if (!previewSession) {
      const media = path;
      const variants = previewGroups.find(group => group.tracks.some(variant => variant.index === track.index))?.tracks.filter(variant => variant.text_based) ?? [track];
      previewSession = new SubtitlePreviewSession(variants.map(variant => variant.index), index => invoke<string>("preview_embedded_subtitle", { path: media, index }));
    }
    const session = previewSession;
    const request = ++previewRequest;
    previewMode = "track"; previewTrack = track; previewText = ""; previewError = ""; previewLoading = true;
    try {
      const text = await session.select(track.index);
      if (request === previewRequest) previewText = text;
    } catch (e) { if (request === previewRequest) previewError = errorMessage(e); }
    finally { if (request === previewRequest) previewLoading = false; }
  }

  function resetMediaState() {
    closePreview(); ocrPreviewCache.clear(); frameRequests.invalidate();
    selections = {}; downloaded = []; tracks = []; tracksScanned = false;
    search = ""; page = 0; framePreview = null; frameTimeMs = null; loadingFrame = false;
  }

  async function resolveOutputDir(): Promise<string> {
    if (outputDir) return outputDir;
    const directory = await defaultOutputDirectory();
    if (!disposed) outputDir = directory;
    return directory;
  }

  function attachCurrentOcrProgressListener(mediaPath: string): Promise<() => void> {
    return attachOcrProgressListener({
      isActive: () => !disposed && path === mediaPath,
      onProgress: (progress) => { ocrProgress = progress; },
      onUnlistenChange: (unlistenFn) => { ocrUnlisten = unlistenFn; },
    });
  }

  async function chooseMedia() {
    if (disposed || busy || downloadingIndex !== null || extractingHardcoded) return;
    busy = true; error = "";
    try {
      const selected = await guardedOpen({ multiple: false, filters: [{ name: t("extract.media"), extensions: ["mkv", "mp4", "m4v", "avi", "mov", "webm", "ts"] }] });
      if (disposed || typeof selected !== "string") return;
      await loadMedia(selected, true);
    } catch (e) { if (!disposed) error = errorMessage(e); }
    finally { if (!disposed) busy = false; }
  }

  async function loadMedia(selected: string, fromPicker = false) {
    if (disposed || (!fromPicker && busy) || downloadingIndex !== null || extractingHardcoded) return;
    busy = true; error = ""; isDraggingOver = false;
    resetMediaState();
    path = selected;
    try {
      const loadedTracks = await invoke<Track[]>("embedded_subtitle_tracks", { path: selected });
      if (disposed) return;
      tracks = loadedTracks;
      tracksScanned = true;
      await refreshDownloaded();
      if (!disposed && extractMode === "hardcoded" && isVideoMediaPath(selected)) void loadPreviewFrame();
    } catch (e) { if (!disposed) error = errorMessage(e); }
    finally { if (!disposed) busy = false; }
  }

  async function runSaveTask(options: {
    outputFileName: string;
    tiers: TierEntryPayload[][] | null;
    isOcr: boolean;
    execute: (outputPath: string) => Promise<void>;
    onSaved?: () => Promise<void>;
    onFinally: () => void;
  }) {
    error = ""; ocrProgress = null; ocrCancelling = false;
    let detachListener: (() => void) | null = null;
    if (options.isOcr && options.tiers) {
      activeOcrUsesCloud = tiersHaveCloud(options.tiers);
      ownsOcr = true;
      aiStore.isOcring = true;
    }
    try {
      const directory = await resolveOutputDir();
      if (disposed) return;
      const outputPath = await join(directory, options.outputFileName);
      if (disposed) return;
      if (options.isOcr) {
        detachListener = await attachCurrentOcrProgressListener(path);
        if (disposed) return;
        if (ocrCancelling) { snackbar.show(t("extract.ocrCancelled"), "info"); return; }
      }
      await options.execute(outputPath);
      if (disposed) return;
      if (options.isOcr && ocrCancelling) { snackbar.show(t("extract.ocrCancelled"), "info"); return; }
      if (options.onSaved) {
        await options.onSaved();
        if (disposed) return;
      }
      snackbar.show(`${t("extract.saved")} ${outputPath}`, "success");
    } catch (e) {
      reportOcrOrExtractError(e, options.isOcr);
    } finally {
      detachListener?.();
      releaseOcrOwnership();
      if (!disposed) {
        options.onFinally();
        ocrProgress = null;
        ocrCancelling = false;
      }
    }
  }

  async function extract(track: Track) {
    if (disposed || busy || downloadingIndex !== null || extractingHardcoded) return;
    let tiers: TierEntryPayload[][] | null = null;
    if (!track.text_based) {
      if (!canOcr || aiStore.isOcring) return;
      tiers = requireOcrTiers();
      if (!tiers) return;
    }
    downloadingIndex = track.index;
    await runSaveTask({
      outputFileName: subtitleOutputName(path, track),
      tiers,
      isOcr: !track.text_based,
      execute: (outputPath) => !track.text_based
        ? invoke("ocr_embedded_subtitle", { path, index: track.index, outputPath, language: ocrLanguageForTrack(track), tiers })
        : invoke("extract_embedded_subtitle", { path, index: track.index, outputPath }),
      onSaved: refreshDownloaded,
      onFinally: () => { downloadingIndex = null; },
    });
  }

  function handleOcrBlocked() {
    if (aiStore.killSwitchActive) return;
    snackbar.show(t("extract.ocrNoProvider"), "error", undefined, "settings");
    guidanceStore.guideToSettings({ sourceTab: "extract", section: "itt", targetId: "ocr-models" });
  }

  function handleBlockedHardcoded() {
    if (busy || extractingHardcoded || downloadingIndex !== null || aiStore.killSwitchActive) return;
    if (!isVideoMedia) {
      requirements.pulse(["files"]);
      snackbar.show(t("extract.hardcodedVideoRequired"), "info");
      return;
    }
    if (!canOcr) handleOcrBlocked();
  }

  async function loadPreviewFrame(timeMs?: number | null) {
    if (disposed || !path || !isVideoMedia) return;
    const media = path;
    const requestedTime = timeMs === undefined ? frameTimeMs : timeMs;
    const request = frameRequests.begin();
    loadingFrame = true;
    try {
      const frame = await ocrVideoPreviewFrame(media, requestedTime);
      if (disposed || !request.isCurrent() || path !== media) return;
      framePreview = frame;
      if (frameTimeMs === null || timeMs !== undefined) frameTimeMs = frame.time_ms;
    } catch (e) {
      if (!disposed && request.isCurrent() && path === media) snackbar.show(errorMessage(e), "error");
    } finally {
      if (!disposed && request.isCurrent()) loadingFrame = false;
    }
  }

  function setExtractMode(mode: "embedded" | "hardcoded") {
    extractMode = mode;
    if (mode === "hardcoded" && isVideoMedia && framePreview === null && !loadingFrame) void loadPreviewFrame();
  }

  function seekPreviewFrame(deltaMs: number) {
    if (!framePreview || loadingFrame || !path) return;
    const base = frameTimeMs ?? framePreview.time_ms;
    const max = framePreview.duration_ms > 0 ? framePreview.duration_ms : base + deltaMs;
    const target = Math.max(0, Math.min(max, base + deltaMs));
    frameTimeMs = target;
    void loadPreviewFrame(target);
  }

  function effectiveHardcodedLanguage(): string | null {
    return hardcodedLanguage && hardcodedLanguage !== "auto" ? hardcodedLanguage : null;
  }

  async function previewHardcoded() {
    if (disposed || busy || extractingHardcoded || downloadingIndex !== null || !isVideoMedia || !canOcr || aiStore.isOcring || isPreviewOcrActive()) return;
    const tiers = requireOcrTiers();
    if (!tiers) return;
    await runOcrPreview("hardcoded", null, tiers, (media) =>
      previewOcrHardcodedSubtitle({ path: media, roi: { ...roi }, sampleFps, language: effectiveHardcodedLanguage(), tiers }),
    );
  }

  async function extractHardcoded() {
    if (disposed || busy || extractingHardcoded || downloadingIndex !== null || !isVideoMedia || !canOcr || aiStore.isOcring) return;
    const tiers = requireOcrTiers();
    if (!tiers) return;
    extractingHardcoded = true;
    await runSaveTask({
      outputFileName: hardcodedOutputName(path),
      tiers,
      isOcr: true,
      execute: (outputPath) => ocrHardcodedSubtitle({ path, outputPath, roi: { ...roi }, sampleFps, language: effectiveHardcodedLanguage(), tiers }),
      onFinally: () => { extractingHardcoded = false; },
    });
  }
</script>

<div class="h-full flex flex-col bg-gray-900 overflow-hidden">
  <div class="flex flex-1 flex-col overflow-hidden p-6 min-h-0 text-gray-100">
    <WorkflowWorkspace fillViewport>
      {#snippet files()}
      <div class="glass-card p-5 {requirements.classFor('files')}" class:ring-2={isDraggingOver} class:ring-teal-400={isDraggingOver}>
        <h3 class="mb-4 text-lg font-semibold panel-title-files-output flex items-center gap-2">
          <svg aria-hidden="true" class="w-5 h-5" fill="none" stroke="currentColor" viewBox="0 0 24 24"><path stroke-linecap="round" stroke-linejoin="round" stroke-width="2" d="M7 21h10a2 2 0 002-2V9.414a1 1 0 00-.293-.707l-5.414-5.414A1 1 0 0012.586 3H7a2 2 0 00-2 2v14a2 2 0 002 2z" /></svg>
          {t("common.filesAndOutput")}
        </h3>
        <div class="grid grid-cols-1 gap-4 md:grid-cols-2 md:items-end">
          <PathPickerField labelIcon="M15 10l5-3v10l-5-3M4 5h9a2 2 0 0 1 2 2v10a2 2 0 0 1-2 2H4a2 2 0 0 1-2-2V7a2 2 0 0 1 2-2Z" label={t("flashcards.mediaFile")} value={path} placeholder={t("extract.choose")}
            browseTitle={t("flashcards.browse")} browseLabel={t("flashcards.browse")} onbrowse={chooseMedia}
            disabled={busy || downloadingIndex !== null || extractingHardcoded} onclear={() => { resetMediaState(); path = ""; error = ""; }} />
          <PathPickerField label={t("flashcards.outputDir")} labelIcon="M3 7v10a2 2 0 0 0 2 2h14a2 2 0 0 0 2-2V9a2 2 0 0 0-2-2h-6l-2-2H5a2 2 0 0 0-2 2Z" value={outputDir} placeholder={t("flashcards.outputDir")} browseTitle={t("flashcards.browse")} browseLabel={t("flashcards.browse")} onbrowse={chooseOutput} disabled={busy || downloadingIndex !== null || extractingHardcoded} />
        </div>
      </div>
      {/snippet}

      <div class="glass-card perf-scroll-card p-5 flex-1 min-h-[280px] flex flex-col overflow-hidden">
        <div role="status" aria-live="polite" class="shrink-0">
          {#if error || busy || ((downloadingIndex !== null || extractingHardcoded) && (ocrProgress || ocrCancelling || aiStore.isOcring))}
            <div class="mb-3 flex flex-col gap-2 text-sm">
              {#if error}
                <div class="flex flex-wrap items-center justify-between gap-2 min-h-5">
                  <span class="text-red-300">{error}</span>
                  {#if onGoToSettings && error === t("extract.ocrNoProvider")}
                    <SettingsJumpButton label={t("settings.section.itt")} section="itt" onjump={onGoToSettings} variant="cyan" />
                  {/if}
                </div>
              {:else if busy}
                <div class="flex min-h-5 items-center"><span class="inline-flex" aria-label={t("extract.working")}><LoadingSpinner /></span></div>
              {/if}
              {#if (downloadingIndex !== null || extractingHardcoded) && (ocrProgress || ocrCancelling || aiStore.isOcring)}
                <div class="relative flex items-center justify-between gap-3 overflow-hidden rounded-lg border border-cyan-400/20 bg-cyan-500/5 px-3 py-2">
                  <ProgressFill value={ocrProgress?.percentage ?? 0} />
                  <div class="relative z-10 flex min-w-0 items-center gap-2 text-xs text-cyan-200">
                    <span class="truncate font-medium">
                      {#if ocrProgress && ocrProgress.total > 0}
                        {t("extract.ocrInProgress", { current: ocrProgress.current, total: ocrProgress.total })}
                      {:else}
                        {t("extract.working")}
                      {/if}
                    </span>
                    {#if ocrProgress?.message}
                      <span class="truncate text-cyan-300/80">· {ocrProgress.message}</span>
                    {/if}
                  </div>
                  <button
                    type="button"
                    class="relative z-10 inline-flex shrink-0 items-center gap-1.5 rounded-md border border-red-400/35 bg-red-500/20 px-2.5 py-1 text-xs font-medium text-red-200 transition-colors hover:bg-red-500/30 disabled:cursor-not-allowed disabled:opacity-50 cursor-pointer"
                    disabled={ocrCancelling}
                    onclick={cancelOcr}
                  >
                    <svg aria-hidden="true" class="h-3.5 w-3.5" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2"><rect x="6" y="6" width="12" height="12" rx="1.5" /></svg>
                    {ocrCancelling ? t("refine.btn.stopping") : t("extract.ocrCancel")}
                  </button>
                </div>
              {/if}
            </div>
          {/if}
        </div>

        {#if extractMode === "embedded"}
          <ExtractEmbeddedPanel
            {path}
            {busy}
            {extractingHardcoded}
            {tracksScanned}
            tracksCount={tracks.length}
            filteredCount={filtered.length}
            groupCount={groups.length}
            {pageCount}
            {visible}
            {downloaded}
            {downloadingIndex}
            {selections}
            {canOcr}
            bind:search
            bind:page
            onSelectTrack={(groupKey, index) => { selections = { ...selections, [groupKey]: index }; }}
            onDownload={extract}
            onPreview={preview}
            onOcrBlocked={handleOcrBlocked}
          />
        {:else}
          <ExtractHardcodedPanel
            {path}
            {isVideoMedia}
            bind:roi
            bind:sampleFps
            bind:hardcodedLanguage
            {framePreview}
            bind:frameTimeMs
            {loadingFrame}
            onLoadPreviewFrame={loadPreviewFrame}
            onSeekPreviewFrame={seekPreviewFrame}
          />
        {/if}
      </div>
    </WorkflowWorkspace>
  </div>

  <ExtractFooterBar
    {extractMode}
    killSwitchActive={aiStore.killSwitchActive}
    isOcring={aiStore.isOcring}
    {busy}
    {downloadingIndex}
    {extractingHardcoded}
    {ocrProgress}
    {ocrCancelling}
    {isVideoMedia}
    {canOcr}
    {tracksScanned}
    tracksCount={tracks.length}
    onSetExtractMode={setExtractMode}
    onCancelOcr={cancelOcr}
    onBlockedHardcoded={handleBlockedHardcoded}
    onPreviewHardcoded={() => void previewHardcoded()}
    onExtractHardcoded={() => void extractHardcoded()}
    {onGoToSettings}
  />
</div>

{#if previewOpen}
  <SubtitlePreviewModal
    title={previewMode === "hardcoded" ? `${t("extract.preview")} · ${t("extract.hardcodedTitle")}` : `${t("extract.preview")} · #${previewTrack!.index} · ${previewTrack!.title || previewTrack!.language}`}
    text={previewText}
    error={previewError}
    loading={previewLoading}
    saving={downloadingIndex !== null || extractingHardcoded}
    hasPrevious={previewMode === "track" && previewPosition > 0}
    hasNext={previewMode === "track" && previewPosition + 1 < previewVariants.length}
    onprevious={() => { if (previewMode === "track") void preview(previewVariants[previewPosition - 1]); }}
    onnext={() => { if (previewMode === "track") void preview(previewVariants[previewPosition + 1]); }}
    onselect={selectPreview}
    ondownload={() => {
      const mode = previewMode;
      const track = previewTrack;
      if (mode === "hardcoded") {
        closePreview();
        void extractHardcoded();
      } else if (track) {
        if (!track.text_based) closePreview();
        void extract(track);
      }
    }}
    onclose={closePreview}
  />
{/if}
