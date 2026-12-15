<script lang="ts">
  import { anchorOffsetSpread } from "$lib/workflows/syncAssessment";
  import { SyncOffsetAdjustment } from "$lib/workflows/syncOffsetAdjustment.svelte";
  import PluginSlot from "$lib/components/PluginSlot.svelte";
  import WorkflowWorkspace from "$lib/components/WorkflowWorkspace.svelte";
  import { localWhisperOperation } from "$lib/utils/asyncControl.svelte";
  import { invokeCommand as invoke } from "$lib/services/tauriClient";
  import { setupWebviewDragDrop } from "$lib/utils/dragDrop";
  import { createSnackbarNotifier } from "$lib/stores/snackbarStore.svelte";
  import { onMount, untrack } from "svelte";
  import { locale } from "$lib/i18n";
  import { aiStore } from "$lib/stores/aiStore.svelte";
  import { RequirementFeedback } from "$lib/utils/requirementFeedback.svelte";
  import { autoSyncStore } from "$lib/stores/autoSyncStore.svelte";
  import FilesPanel from "$lib/panels/FilesPanel.svelte";
  import SyncStatusPanel from "$lib/panels/SyncStatusPanel.svelte";
  import SubtitleListPanel from "$lib/panels/SubtitleListPanel.svelte";
  import type { TranscribeTierEntry } from "$lib/config/transcribeTiers";
  import WizardCheckpoint from "$lib/components/WizardCheckpoint.svelte";
  import { errorMessage } from "$lib/utils/errorMessage";
  import { whisperModelsStore as modelStore } from "$lib/stores/whisperModelsStore.svelte";
  import {
    type SubtitleInfo,
    type SyncStatus,
    type AnchorInfo,
    formatSyncTime as formatTime,
    formatSyncOffset as formatOffset,
    computeNextSyncCheckpoint,
  } from "./sync/syncFormatters";
  import {
    cancelSyncAutoSync,
    notifyBlockedAutoSync,
    startSyncAutoSync,
  } from "./sync/syncAutoRunner";
  import { handleSyncKeydown } from "./sync/syncKeyboard";
  import { prepareSyncMediaUrl, playSyncMediaElement } from "./sync/syncMediaPlayback";
  import {
    checkWhisperModelsForAutoSync,
    openSyncSubtitleFile,
    pickSrtFile,
    pickSyncMediaFile,
    saveSyncedSrtFile,
    saveSyncSessionFile,
    loadSyncSessionFile,
    resetSyncWorkspace,
    processDroppedSyncPaths,
    type SyncFileHost,
  } from "./sync/syncFileActions";
  import {
    loadSubtitlePage,
    fetchSyncAnchors,
    focusSyncSubtitle,
    navigateToSyncCheckpoint,
    advanceSyncWizard,
    confirmCheckpointAnchor,
    removeCheckpointAnchor,
    stepSyncHistory,
    type SyncAnchorHost,
  } from "./sync/syncAnchorActions";
  import SyncFooterBar from "./sync/SyncFooterBar.svelte";
  import SyncMediaElement from "./sync/SyncMediaElement.svelte";
  import SyncOverlays from "./sync/SyncOverlays.svelte";

  interface Props {
    active?: boolean;
    pluginHandoff?: { nonce: number; videoPath: string; subtitlePath: string } | null;
  }

  let { active = true, pluginHandoff = null }: Props = $props();
  const requirements = new RequirementFeedback<"files">();
  const showSnackbar = createSnackbarNotifier();
  const PAGE_SIZE = 50;

  let t = $derived($locale);
  let selectedEngine = $state<TranscribeTierEntry | null | undefined>(undefined);
  let audioElement = $state<HTMLMediaElement | null>(null);
  let status = $state<SyncStatus | null>(null);
  let subtitles = $state<SubtitleInfo[]>([]);
  let anchors = $state<AnchorInfo[]>([]);
  let currentVideoTime = $state(0);
  let isPlaying = $state(false);
  let audioSrc = $state<string | null>(null);
  let audioError = $state<string | null>(null);
  let hasAutoPaused = $state(false);
  let isPreparingMedia = $state(false);
  let preparingMediaPath = $state<string | null>(null);
  let showResetModal = $state(false);
  let wizardSubtitle = $state<SubtitleInfo | null>(null);
  const offset = new SyncOffsetAdjustment();
  let offsetAdjustment = $derived(offset.value);
  const updateOffset = (delta: number) => offset.update(delta);
  const resetOffset = () => offset.reset();

  let wizardHistory = $state<number[]>([]);
  let showSaveSuggestion = $state(false);
  let currentPage = $state(1);
  let subtitleListElement = $state<HTMLDivElement | null>(null);
  let isDraggingOver = $state(false);
  let audioDuration = $state(0);
  let subtitleContextMenu = $state<{ x: number; y: number; sub: SubtitleInfo } | null>(null);
  let isNavigating = $state(false);
  let isStartingPlayback = $state(false);
  let isConfirmingCheckpoint = $state(false);
  let isChangingHistory = $state(false);
  let expandedPathField = $state<"srt" | "media" | null>(null);
  let singleClickTimer: ReturnType<typeof setTimeout> | null = null;
  let lastPluginHandoff = 0;
  let loadingPluginHandoff = $state(false);
  let pendingPluginHandoff = $state<Props["pluginHandoff"]>(null);

  let offsetSpread = $derived(anchorOffsetSpread(anchors));
  let totalPages = $derived(status?.total_subtitles ? Math.ceil(status.total_subtitles / PAGE_SIZE) : 0);
  let hasAudio = $derived(!!audioSrc && !audioError);
  let manualAnchors = $derived(anchors.filter((a) => a.is_manual));
  let syncEditBusy = $derived(isChangingHistory || isConfirmingCheckpoint || autoSyncStore.isAutoSyncing);

  type SyncPanelId = "files" | "wizard" | "status" | "subtitleList";

  function syncDebug(message: string, payload?: Record<string, unknown>) {
    if (payload) console.info(`[SyncTab] ${message}`, payload);
    else console.info(`[SyncTab] ${message}`);
  }

  function resetLocalSessionState(clearCollections = false) {
    if (audioElement) {
      audioElement.pause();
      if (clearCollections) audioElement.src = "";
    }
    isPlaying = false;
    audioSrc = null;
    audioError = null;
    audioDuration = 0;
    currentVideoTime = 0;
    currentPage = 1;
    wizardSubtitle = null;
    wizardHistory = [];
    showSaveSuggestion = false;
    resetOffset();
    if (clearCollections) {
      subtitles = [];
      anchors = [];
    }
  }

  function clearSingleClickTimer() {
    if (singleClickTimer) {
      clearTimeout(singleClickTimer);
      singleClickTimer = null;
    }
  }

  // ─── Auto-Sync with Whisper ────────────────────────────
  const cancelAutoSync = () => cancelSyncAutoSync(showSnackbar, t);
  const handleBlockedAutoSync = () =>
    notifyBlockedAutoSync({
      selectedEngine,
      isLoaded: !!status?.is_loaded,
      hasAudio,
      pulseFiles: () => requirements.pulse(["files"]),
      showSnackbar,
      t,
    });

  function handleBlockedSave() {
    if (!status?.is_loaded) {
      requirements.pulse(["files"]);
      showSnackbar(t("sync.dropSrtFirst"), "info");
    }
  }

  const startAutoSync = (quick = false) =>
    startSyncAutoSync({
      quick,
      isLoaded: !!status?.is_loaded,
      hasMedia: !!(status?.video_path || audioSrc),
      selectedEngine,
      checkWhisperModels: checkWhisperModelsForAutoSync,
      onStatus: (nextStatus) => { status = nextStatus; },
      refreshAfterSync: async () => {
        await refreshCurrentSubtitles();
        await loadAnchors();
      },
      showSnackbar,
      t,
    });

  // ─── Media & Playback ──────────────────────────────────
  async function attachMediaFile(filePath: string) {
    audioError = null;
    audioSrc = null;
    preparingMediaPath = filePath;
    try {
      audioSrc = await prepareSyncMediaUrl(filePath, {
        setPreparing: (value) => { isPreparingMedia = value; },
        setAudioError: (message) => { audioError = message; },
        showSnackbar,
        t,
      });
      status = await invoke<SyncStatus>("sync_set_video", { path: filePath });
    } finally {
      preparingMediaPath = null;
    }
  }

  async function safePlayAudio(source: string): Promise<boolean> {
    if (!active) return false;
    return playSyncMediaElement(audioElement, {
      source,
      hasAudio,
      audioError,
      isStartingPlayback,
      setStartingPlayback: (value) => { isStartingPlayback = value; },
      debug: syncDebug,
      showSnackbar,
      t,
    });
  }

  function openSubtitleContextMenu(e: MouseEvent, sub: SubtitleInfo) {
    e.preventDefault();
    subtitleContextMenu = { x: e.clientX, y: e.clientY, sub };
  }

  function closeSubtitleContextMenu() {
    subtitleContextMenu = null;
  }

  function seekToSubtitleStart(sub: SubtitleInfo) {
    if (!audioElement) return;
    audioElement.currentTime = Math.max(0, (sub.synced_start_ms + offsetAdjustment) / 1000);
    hasAutoPaused = false;
  }

  function replayCurrentSubtitle() {
    if (!wizardSubtitle || !audioElement) return;
    seekToSubtitleStart(wizardSubtitle);
    void safePlayAudio("replayCurrentSubtitle");
  }

  function scrollToSubtitle(subtitleId: number) {
    subtitleListElement?.querySelector(`[data-subtitle-id="${subtitleId}"]`)
      ?.scrollIntoView({ behavior: "smooth", block: "center" });
  }

  const playSubtitleFromList = (sub: SubtitleInfo) => focusSyncSubtitle(sub, anchorHost, true);
  const goToSubtitleManual = (sub: SubtitleInfo) => focusSyncSubtitle(sub, anchorHost, false);

  // ─── Action Hosts (Pagination, Anchors, History, Files) ─
  const anchorHost: SyncAnchorHost = {
    get active() { return active; },
    get syncEditBusy() { return syncEditBusy; },
    get showResetModal() { return showResetModal; },
    get status() { return status; },
    get totalPages() { return totalPages; },
    pageSize: PAGE_SIZE,
    get currentPage() { return currentPage; },
    get anchors() { return anchors; },
    get manualAnchors() { return manualAnchors; },
    get wizardSubtitle() { return wizardSubtitle; },
    get wizardHistory() { return wizardHistory; },
    get hasPlayableAudio() { return !!audioSrc && !audioError; },
    get offsetAdjustment() { return offsetAdjustment; },
    get isNavigating() { return isNavigating; },
    get subtitleListElement() { return subtitleListElement; },
    setStatus: (v) => { status = v; },
    setCurrentPage: (v) => { currentPage = v; },
    setSubtitles: (v) => { subtitles = v; },
    setAnchors: (v) => { anchors = v; },
    setWizardSubtitle: (v) => { wizardSubtitle = v; },
    setWizardHistory: (v) => { wizardHistory = v; },
    setShowSaveSuggestion: (v) => { showSaveSuggestion = v; },
    setConfirming: (v) => { isConfirmingCheckpoint = v; },
    setChangingHistory: (v) => { isChangingHistory = v; },
    setNavigating: (v) => { isNavigating = v; },
    resetOffset,
    seekToSubtitleStart,
    scrollToSubtitle,
    safePlayAudio,
    pauseMedia: () => { audioElement?.pause(); },
    closeContextMenu: closeSubtitleContextMenu,
    clearSingleClickTimer,
    showSnackbar,
    get t() { return t; },
    debug: syncDebug,
  };

  const loadPage = (page: number) => loadSubtitlePage(page, anchorHost);
  const loadSubtitles = () => { console.debug("[SyncTab] loadSubtitles"); return loadPage(1); };
  const refreshCurrentSubtitles = () => {
    console.debug(`[SyncTab] refreshCurrentSubtitles (page ${currentPage})`);
    return loadPage(currentPage);
  };
  const loadAnchors = () => fetchSyncAnchors(anchorHost);
  const goToCheckpoint = (
    id: number,
    options: { updateList?: boolean; scrollList?: boolean; autoplay?: boolean } = {},
  ) => navigateToSyncCheckpoint(id, anchorHost, options);
  const advanceWizard = () => advanceSyncWizard(anchorHost);
  const confirmCurrentCheckpoint = () => confirmCheckpointAnchor(anchorHost);
  const removeAnchor = (subtitleId: number) => removeCheckpointAnchor(subtitleId, anchorHost);
  const changeSyncHistory = (direction: "undo" | "redo") => stepSyncHistory(direction, anchorHost);
  const computeNextCheckpoint = () => computeNextSyncCheckpoint(status, wizardHistory, manualAnchors);

  async function skipCheckpoint() {
    if (wizardSubtitle && !wizardHistory.includes(wizardSubtitle.id)) {
      wizardHistory = [...wizardHistory, wizardSubtitle.id];
    }
    await advanceWizard();
  }

  const fileHost: SyncFileHost = {
    get isPreparingMedia() { return isPreparingMedia; },
    get syncEditBusy() { return syncEditBusy; },
    get status() { return status; },
    setStatus: (v) => { status = v; },
    attachMediaFile,
    resetLocalSessionState,
    loadSubtitles,
    loadAnchors,
    setWizardHistory: (ids) => { wizardHistory = ids; },
    setShowSaveSuggestion: (v) => { showSaveSuggestion = v; },
    computeNextCheckpoint,
    goToCheckpoint,
    advanceWizard,
    openSubtitleFile: (path, videoPath = "") => openSyncSubtitleFile(path, videoPath, fileHost),
    showSnackbar,
    get t() { return t; },
    debug: syncDebug,
  };

  const selectSrtFile = () => pickSrtFile(fileHost);
  const selectAudioFile = () => pickSyncMediaFile(fileHost);
  const saveFile = () => saveSyncedSrtFile(fileHost);
  const saveSession = () => saveSyncSessionFile(fileHost);
  const loadSession = () => loadSyncSessionFile(fileHost);
  const confirmReset = () => resetSyncWorkspace(fileHost, () => { showResetModal = false; });
  const handleDroppedPaths = (paths: string[]) => processDroppedSyncPaths(paths, fileHost);

  async function applyPluginHandoff(handoff: NonNullable<Props["pluginHandoff"]>) {
    pendingPluginHandoff = null;
    loadingPluginHandoff = true;
    try {
      await fileHost.openSubtitleFile(handoff.subtitlePath, handoff.videoPath);
    } catch (error) {
      showSnackbar(`${t("sync.errorLoadingSrt")} ${errorMessage(error)}`, "error");
    } finally {
      loadingPluginHandoff = false;
    }
  }

  $effect(() => {
    const handoff = pluginHandoff;
    if (!active || !handoff || handoff.nonce === lastPluginHandoff || loadingPluginHandoff || isPreparingMedia || syncEditBusy) return;
    lastPluginHandoff = handoff.nonce;
    untrack(() => {
      if (status?.is_loaded) pendingPluginHandoff = handoff;
      else void applyPluginHandoff(handoff);
    });
  });

  function handleKeydown(e: KeyboardEvent) {
    if (!active) return;
    handleSyncKeydown(e, {
      active,
      showResetModal: showResetModal || !!pendingPluginHandoff,
      expandedPathField,
      subtitleContextMenu,
      canStartAutoSync:
        !!selectedEngine &&
        !!status?.is_loaded &&
        hasAudio &&
        !localWhisperOperation.busy &&
        !aiStore.killSwitchActive &&
        !syncEditBusy,
      canReset: !syncEditBusy,
      syncEditBusy,
      hasAudio,
      isLoaded: !!status?.is_loaded,
      hasMediaSrc: !!audioSrc,
      isPlaying,
      wizardSubtitleId: wizardSubtitle?.id ?? null,
      totalSubtitles: status?.total_subtitles ?? 0,
      anchorIds: anchors.map((anchor) => anchor.subtitle_id),
      onCloseContextMenu: closeSubtitleContextMenu,
      onPlaySub: (sub) => { void playSubtitleFromList(sub); },
      onGoToSub: (sub) => { void goToSubtitleManual(sub); },
      onHistory: (direction) => { void changeSyncHistory(direction); },
      onSelectSrt: () => { void selectSrtFile(); },
      onStartAutoSync: () => { void startAutoSync(autoSyncStore.selectedMode === "quick"); },
      onRequestReset: () => { if (!syncEditBusy) showResetModal = true; },
      onLoadSession: () => { void loadSession(); },
      onSaveSession: () => { void saveSession(); },
      onSaveFile: () => { void saveFile(); },
      onTogglePlay: () => {
        if (!audioElement) return;
        if (isPlaying) audioElement.pause();
        else void safePlayAudio("keyboard-play");
      },
      onReplaySubtitle: replayCurrentSubtitle,
      onSeekBy: (seconds) => { if (audioElement) audioElement.currentTime += seconds; },
      onAdjustOffset: (deltaMs) => {
        if (!wizardSubtitle) return;
        updateOffset(deltaMs);
        seekToSubtitleStart(wizardSubtitle);
      },
      onConfirmAnchor: () => { void confirmCurrentCheckpoint(); },
      onGoToSuggested: () => { void advanceWizard(); },
      onGoToCheckpoint: (id) => {
        showSaveSuggestion = false;
        void goToCheckpoint(id);
      },
    });
  }

  function handleSubtitleClick(sub: SubtitleInfo) {
    clearSingleClickTimer();
    singleClickTimer = setTimeout(() => {
      singleClickTimer = null;
      void goToSubtitleManual(sub);
    }, 200);
  }

  function handleSubtitleDblClick(sub: SubtitleInfo) {
    clearSingleClickTimer();
    void playSubtitleFromList(sub);
  }

  $effect(() => {
    if (!active && audioElement && !audioElement.paused) audioElement.pause();
  });

  onMount(() => {
    syncDebug("mount", { active });
    window.addEventListener("keydown", handleKeydown);
    void modelStore.refreshModels();
    void checkWhisperModelsForAutoSync();

    const onWhisperUpdated = () => { void checkWhisperModelsForAutoSync(); };
    window.addEventListener("whisper-model-updated", onWhisperUpdated);
    window.addEventListener("vesta-whisper-models-updated", onWhisperUpdated);

    const cleanupDragDrop = setupWebviewDragDrop({
      isActive: () => active && !syncEditBusy && !isPreparingMedia,
      setDraggingOver: (v) => (isDraggingOver = syncEditBusy || isPreparingMedia ? false : v),
      onDrop: (paths) => {
        if (syncEditBusy || isPreparingMedia) return;
        syncDebug("file-drop", { count: paths.length });
        void handleDroppedPaths(paths);
      },
    });

    return () => {
      cleanupDragDrop();
      offset.dispose();
      syncDebug("unmount");
      window.removeEventListener("keydown", handleKeydown);
      window.removeEventListener("whisper-model-updated", onWhisperUpdated);
      window.removeEventListener("vesta-whisper-models-updated", onWhisperUpdated);
      clearSingleClickTimer();
    };
  });
</script>

<div
  class="h-full flex flex-col bg-gray-900 relative overflow-hidden"
  role="application"
  ondrop={(e) => {
    e.preventDefault();
    if (e.dataTransfer?.types.includes("Files")) isDraggingOver = false;
  }}
  ondragover={(e) => {
    e.preventDefault();
    if (e.dataTransfer?.types.includes("Files")) isDraggingOver = !(syncEditBusy || isPreparingMedia);
  }}
  ondragleave={(e) => {
    const rt = e.relatedTarget as HTMLElement | null;
    const ct = e.currentTarget as HTMLElement;
    if (rt && ct.contains(rt)) return;
    if (e.dataTransfer?.types.includes("Files")) isDraggingOver = false;
  }}
>
  <SyncMediaElement
    bind:element={audioElement}
    src={audioSrc}
    {wizardSubtitle}
    {offsetAdjustment}
    bind:hasAutoPaused
    bind:currentVideoTime
    bind:isPlaying
    bind:audioDuration
    bind:audioError
    onDebug={syncDebug}
  />

  {#snippet panelContent(panelId: SyncPanelId)}
    {#if panelId === "files"}
      <FilesPanel
        srtPath={status?.srt_path ?? null}
        mediaPath={preparingMediaPath ?? status?.video_path ?? null}
        srtLoaded={!!status?.is_loaded}
        {isPreparingMedia}
        highlightClass={requirements.classFor("files")}
        onExpandSrt={() => (expandedPathField = "srt")}
        onExpandMedia={() => (expandedPathField = "media")}
        onBrowseSrt={selectSrtFile}
        onBrowseMedia={selectAudioFile}
      />
    {:else if panelId === "wizard"}
      <WizardCheckpoint
        srtLoaded={!!status?.is_loaded}
        totalSubtitles={status?.total_subtitles || 0}
        {showSaveSuggestion}
        {wizardSubtitle}
        {audioSrc}
        {audioError}
        {isPreparingMedia}
        bind:currentVideoTime
        {audioDuration}
        {audioElement}
        {isPlaying}
        {hasAudio}
        {offsetAdjustment}
        {formatTime}
        {formatOffset}
        onSaveFile={saveFile}
        onContinueChecking={() => (showSaveSuggestion = false)}
        onRetryAudio={() => { audioError = null; audioSrc = null; void selectAudioFile(); }}
        onTogglePlay={() =>
          hasAudio && audioElement && (isPlaying ? audioElement.pause() : void safePlayAudio("wizard-play-button"))}
        onReplay={replayCurrentSubtitle}
        onAdjustOffset={(delta) => { updateOffset(delta); replayCurrentSubtitle(); }}
        canUndo={!!status?.can_undo && !syncEditBusy}
        canRedo={!!status?.can_redo && !syncEditBusy}
        onHistory={changeSyncHistory}
        onSkip={skipCheckpoint}
        onConfirm={confirmCurrentCheckpoint}
      />
    {:else if panelId === "status"}
      <SyncStatusPanel {status} {offsetSpread} {formatOffset} />
    {:else if panelId === "subtitleList"}
      <SubtitleListPanel
        pageSize={PAGE_SIZE}
        {subtitles}
        isLoaded={!!status?.is_loaded}
        {currentPage}
        {totalPages}
        activeSubtitleId={wizardSubtitle?.id ?? null}
        {formatTime}
        {formatOffset}
        bind:listElement={subtitleListElement}
        onPageChange={loadPage}
        onClickSub={handleSubtitleClick}
        onDblClickSub={handleSubtitleDblClick}
        onContextMenu={openSubtitleContextMenu}
        onRemoveAnchor={removeAnchor}
        editDisabled={syncEditBusy}
      />
    {/if}
  {/snippet}

  <div class="flex flex-1 flex-col overflow-hidden p-6 min-h-0">
    <WorkflowWorkspace fillViewport>
      {#snippet files()}{@render panelContent("files")}{/snippet}
      <div class="grid grid-cols-1 gap-6 xl:flex-1 xl:min-h-0 xl:grid-cols-2 xl:items-stretch">
        <div class="flex min-h-0 min-w-0 flex-col gap-3">
          {@render panelContent("status")}
          <PluginSlot point="synchronize.panel" {active} />
          {@render panelContent("wizard")}
        </div>
        <div class="flex min-h-0 min-w-0 flex-col xl:relative xl:self-stretch" role="region">
          <div class="flex max-h-[42rem] min-h-0 flex-1 flex-col xl:absolute xl:inset-0 xl:max-h-none">
            {@render panelContent("subtitleList")}
          </div>
        </div>
      </div>
    </WorkflowWorkspace>
  </div>

  <SyncFooterBar
    {active}
    canReset={!!(status?.is_loaded || audioSrc) && !syncEditBusy}
    canSave={!!status?.is_loaded}
    canAutoSync={!!selectedEngine && !!status?.is_loaded && hasAudio && !localWhisperOperation.busy && !aiStore.killSwitchActive}
    bind:selectedEngine
    onLoadSession={loadSession}
    onStartAutoSync={() => startAutoSync(autoSyncStore.selectedMode === "quick")}
    onBlockedAutoSync={handleBlockedAutoSync}
    onRequestReset={() => { if (!syncEditBusy) showResetModal = true; }}
    onSaveFile={saveFile}
    onBlockedSave={handleBlockedSave}
  />

  <SyncOverlays
    {isDraggingOver}
    {subtitleContextMenu}
    {syncEditBusy}
    showPluginHandoffConfirm={!!pendingPluginHandoff}
    {showResetModal}
    {expandedPathField}
    srtPath={status?.srt_path || ""}
    videoPath={status?.video_path || ""}
    onCancelAutoSync={cancelAutoSync}
    onCloseContextMenu={closeSubtitleContextMenu}
    onRemoveAnchor={(id) => { void removeAnchor(id); }}
    onPlaySub={(sub) => { void playSubtitleFromList(sub); }}
    onGoToSub={(sub) => { void goToSubtitleManual(sub); }}
    onCancelPluginHandoff={() => (pendingPluginHandoff = null)}
    onConfirmPluginHandoff={() => {
      if (pendingPluginHandoff && !syncEditBusy && !isPreparingMedia) {
        void applyPluginHandoff(pendingPluginHandoff);
      }
    }}
    onCancelReset={() => (showResetModal = false)}
    onConfirmReset={confirmReset}
    onClosePathPreview={() => (expandedPathField = null)}
  />
</div>
