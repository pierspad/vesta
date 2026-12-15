<script lang="ts">
  import { FlashcardAudioSelection } from "$lib/workflows/flashcardAudioSelection.svelte";
  import { RequirementFeedback } from "$lib/utils/requirementFeedback.svelte";
  import { FlashcardPreviewController } from "$lib/workflows/flashcardPreview";
  import { invokeCommand as invoke } from "$lib/services/tauriClient";
  import { setupWebviewDragDrop } from "$lib/utils/dragDrop";
  import { onDestroy, onMount, untrack, type Component } from "svelte";
  import { locale } from "$lib/i18n";
  import type { EpisodeEntry } from "$lib/utils/seriesFileMatching";
  import { saveActiveNoteTypeId } from "$lib/types/noteTypes";
  import { snackbar, createSnackbarNotifier } from "$lib/stores/snackbarStore.svelte";
  import { smartMatchingStore } from "$lib/stores/smartMatchingStore.svelte";
  import { uiMode } from "$lib/stores/uiModeStore.svelte";
  import { fontStore } from "$lib/stores/fontStore.svelte";
  import { previewStore, type PreviewLine } from "$lib/stores/previewStore.svelte";
  import { mediaForMode } from "$lib/types/flashcardMediaTypes";
  import type { AudioTrackInfo } from "$lib/types/flashcardMediaTypes";
  import { ankiStore } from "$lib/stores/ankiStore.svelte";
  import PluginSlot from "$lib/components/PluginSlot.svelte";
  import SentenceOptions from "$lib/panels/SentenceOptions.svelte";
  import CardFiltersPanel from "$lib/panels/CardFiltersPanel.svelte";
  import AudioClipsPanel from "$lib/panels/AudioClipsPanel.svelte";
  import SnapshotsPanel from "$lib/panels/SnapshotsPanel.svelte";
  import VideoClipsPanel from "$lib/panels/VideoClipsPanel.svelte";
  import FilesOutputPanel from "$lib/panels/FilesOutputPanel.svelte";
  import { generationStore, SERIES_OUTPUT_MODE_KEY } from "$lib/stores/generationStore.svelte";
  import FlashcardsWorkspace from "./flashcards/FlashcardsWorkspace.svelte";
  import { type PanelId, computeEffectiveColumnCount } from "$lib/utils/flashcardLayout";
  import * as vestaConfig from "$lib/config/vestaConfig";
  import { errorMessage } from "$lib/utils/errorMessage";
  import FlashcardsFooterBar from "./flashcards/FlashcardsFooterBar.svelte";
  import FlashcardsBanners from "./flashcards/FlashcardsBanners.svelte";
  import FlashcardsOverlays from "./flashcards/FlashcardsOverlays.svelte";
  import { handleFlashcardsKeydown } from "./flashcards/flashcardsKeyboard";
  import {
    buildFirstEpisodeFlashcardConfig,
    cancelFlashcardsGeneration,
    checkFfmpegAvailable,
    exportDuelingForEpisode,
    loadInitialFlashcardsCpuCores,
    loadInitialFlashcardsOutputDir,
    runFlashcardsGenerationFlow,
    selectFlashcardsOutputDir,
    setupFlashcardsWindowSubscriptions,
    subscribeFlashcardProgressEvents,
  } from "./flashcards/flashcardsRunner";
  import { pickAudioTrackIndexForEpisode } from "./flashcards/flashcardsEpisodeActions";
  import {
    DEFAULT_FLASHCARDS_LANGUAGE_KEY,
    FlashcardsSettingsState,
    computeGenerationRequirements,
  } from "./flashcards/flashcardsSettingsState.svelte";
  import { FlashcardsEpisodeController } from "./flashcards/flashcardsEpisodeController.svelte";

  interface Props {
    active?: boolean;
    onGoToSettings?: (section?: "overview" | "llm" | "whisper" | "language" | "anki" | "shortcuts", highlightItemId?: string) => void;
    pluginHandoff?: { nonce: number; videoPath: string; subtitlePath: string; subtitleLanguage?: string } | null;
  }

  let { active = true, onGoToSettings, pluginHandoff = null }: Props = $props();

  // The tab stays mounted while hidden; its preview dialog is visibility-bound
  // and should not keep keyboard or playback ownership in the background.
  $effect(() => {
    if (!active) previewStore.close();
  });

  let t = $derived($locale);
  let dropMediaHint = $derived(t("flashcards.dropMediaHint"));
  let dropSubtitleHint = $derived(t("flashcards.dropSubtitleHint"));
  let HINT_LOAD_TARGET_FIRST = $derived(t("flashcards.hintLoadTargetFirst"));
  let HINT_LOAD_MEDIA_FIRST = $derived(t("flashcards.hintLoadMediaFirst"));
  let HINT_LOAD_VIDEO_FIRST = $derived(t("flashcards.hintLoadVideoFirst"));

  let outputDir = $state("");
  let seriesCurrentEpisode = $state(0);
  let seriesTotalEpisodes = $state(0);
  let ffmpegAvailable = $state<boolean | null>(null);
  let expandedPathField = $state<string | null>(null);
  let exportingDueling = $state(false);
  let audioClipsPanel: AudioClipsPanel | undefined = $state();
  let layoutHostEl = $state<HTMLElement | null>(null);
  let layoutWidth = $state(typeof window !== "undefined" ? window.innerWidth : 1700);
  let generationPromptOpen = $state(false);
  let unlisten: (() => void) | null = null;
  let removeWindowSubscriptions: (() => void) | null = null;
  let activeListener = true;
  let loadedAudioMedia: string | undefined;
  let lastAppliedHandoffNonce = 0;
  let cancelRequested = false;
  let previewModal = $state<Component<any> | null>(null);

  $effect(() => {
    if (previewStore.visible && !previewModal) {
      void import("$lib/modals/FlashcardsPreviewModal.svelte")
        .then(({ default: component }) => {
          previewModal = component;
        })
        .catch((error) => {
          console.error("Failed to load FlashcardsPreviewModal", error);
        });
    }
  });

  const showSnackbar = createSnackbarNotifier();
  const requirementFeedback = new RequirementFeedback<"files">();

  const settings: FlashcardsSettingsState = new FlashcardsSettingsState(
    (): EpisodeEntry[] => episodeCtrl.episodes,
    () => showSnackbar(t("flashcards.dontShowAgain")),
  );
  settings.mountEffects(() => generationStore.effectiveExportFormat);

  const episodeCtrl: FlashcardsEpisodeController = new FlashcardsEpisodeController({
    settings,
    t: () => t,
    showSnackbar,
    smartFileMatchingEnabled: () => uiMode.easyMode || smartMatchingStore.enabled,
    smartMatchingRules: () => smartMatchingStore.rules,
    dropMediaHint: () => dropMediaHint,
    dropSubtitleHint: () => dropSubtitleHint,
  });

  const audioSelection = new FlashcardAudioSelection(
    (path) => invoke<AudioTrackInfo[]>("flashcard_list_audio_tracks", { path }),
    () => settings.getStudiedLanguagePreference(),
    (index) => { settings.mediaSettings.audioTrackIndex = index; },
    (error) => generationStore.addLog(`${t("flashcards.audioTracksError")}: ${errorMessage(error)}`, "warning"),
  );

  $effect(() => {
    try { vestaConfig.setItem(SERIES_OUTPUT_MODE_KEY, generationStore.seriesOutputMode); } catch {}
  });

  $effect(() => { audioSelection.updateLanguage(); });

  $effect(() => {
    const firstMedia = episodeCtrl.episodes[0]?.mediaPath;
    if (firstMedia === loadedAudioMedia) return;
    loadedAudioMedia = firstMedia;
    untrack(() => { void audioSelection.load(firstMedia || ""); });
  });

  $effect(() => {
    if (active) {
      const cleanupDragDrop = setupWebviewDragDrop({
        setDraggingOver: (v) =>
          (episodeCtrl.isDraggingOver = episodeCtrl.editingEpisode || generationStore.isBusy ? false : v),
        onDrop: (paths, position) => {
          if (generationStore.isBusy) return;
          // A drop while the editor is open always belongs to the modal. It
          // either replaces the explicitly hovered field or is ignored; it
          // must never leak through and append a new Files & Output row.
          if (episodeCtrl.editingEpisode) {
            episodeCtrl.replaceEpisodeFileFromDrop(paths, position);
            return;
          }
          void episodeCtrl.handleFileDrop(paths);
        },
        onError: (e) => console.warn("Failed to set up drag-drop listener in FlashcardsTab:", e),
      });

      return () => {
        cleanupDragDrop();
      };
    }
  });

  $effect(() => {
    const handoff = pluginHandoff;
    if (!handoff || handoff.nonce === lastAppliedHandoffNonce) return;
    if (generationStore.isBusy) return;
    lastAppliedHandoffNonce = handoff.nonce;
    untrack(() =>
      episodeCtrl.applyPluginHandoff(handoff, audioSelection, (path) => {
        loadedAudioMedia = path;
      }),
    );
  });

  let easyMode = $derived(uiMode.easyMode);
  let effectiveColumnCount = $derived(computeEffectiveColumnCount(layoutWidth));
  let hasMedia = $derived(episodeCtrl.episodes.some((ep) => ep.mediaType !== "none"));
  let hasVideo = $derived(episodeCtrl.episodes.some((ep) => ep.mediaType === "video"));
  let hasAudio = $derived(hasMedia);
  let hasAnyFiles = $derived(episodeCtrl.episodes.length > 0);
  let proactiveLang = $derived(settings.getStudiedLanguagePreference());
  let proactiveFont = $derived(fontStore.getFontForLanguage(proactiveLang));
  let selectedNoteTypeId = $derived(episodeCtrl.episodes[0]?.noteTypeId || "default");
  let automaticNoteType = $derived(!episodeCtrl.episodes[0]?.noteTypeId);
  let activeNoteType = $derived(settings.getEpisodeNoteType(episodeCtrl.episodes[0] || { targetSubsPath: "" }));
  let automaticEpisodeNoteType = $derived(
    settings.getEpisodeNoteType({
      ...episodeCtrl.episodes[0],
      targetSubsPath: episodeCtrl.episodes[0]?.targetSubsPath || "",
      noteTypeId: undefined,
    }),
  );
  let noteTypeOptions = $derived(settings.buildNoteTypeOptions(automaticEpisodeNoteType, t));
  let previewMediaPath = $derived(episodeCtrl.episodes[0]?.mediaPath ?? "");
  let previewMediaType = $derived(episodeCtrl.episodes[0]?.mediaType ?? "none");
  let canRunFlashcards = $derived(
    episodeCtrl.episodes.length > 0 && episodeCtrl.episodes.every((ep) => ep.targetSubsPath) && Boolean(outputDir),
  );
  let isApkgSwitchEnabled = $derived(
    episodeCtrl.episodes.length > 1 &&
      generationStore.effectiveExportFormat === "apkg" &&
      !generationStore.isBusy &&
      !generationStore.result,
  );
  let generationRequirements = $derived(computeGenerationRequirements(episodeCtrl.episodes, outputDir, t));
  let generationRequirementsText = $derived(generationRequirements.map((item) => item.label).join(", "));

  function selectNoteType(id: string) {
    if (episodeCtrl.episodes.length === 1) episodeCtrl.setEpisodeNoteType(0, id);
    else saveActiveNoteTypeId(id);
  }

  async function previewEpisodeAudio(idx: number) {
    episodeCtrl.closeEpisodeContextMenu();
    await audioClipsPanel?.previewEpisode(idx);
  }

  function promptMissingGenerationRequirements() {
    if (canRunFlashcards) return;
    generationPromptOpen = true;
    requirementFeedback.pulse(generationRequirements.map((item) => item.panel));
  }

  function closeGenerationPrompt() {
    generationPromptOpen = false;
  }

  const handleCpuCoresChanged = (e: Event) => {
    generationStore.cpuCores = (e as CustomEvent<number>).detail;
  };
  const handleFfmpegUpdated = () => {
    invoke<boolean>("flashcard_check_deps")
      .then((ok) => (ffmpegAvailable = ok))
      .catch(() => {});
  };

  onMount(async () => {
    settings.refreshNoteTypes();
    removeWindowSubscriptions = setupFlashcardsWindowSubscriptions({
      defaultLanguageKey: DEFAULT_FLASHCARDS_LANGUAGE_KEY,
      getLayoutHost: () => layoutHostEl,
      onNoteTypesChanged: settings.refreshNoteTypes,
      onLanguageDefaultChanged: (code) => { settings.noteTypeLanguage = code; },
      onLayoutWidthChanged: (width) => { layoutWidth = width; },
    });

    settings.loadInitialNoteTypeLanguage();
    outputDir = await loadInitialFlashcardsOutputDir();
    ffmpegAvailable = await checkFfmpegAvailable();
    await loadInitialFlashcardsCpuCores();

    // This async onMount can resume after its component has been destroyed.
    // Keep the progress subscription's late-resolution guard consistent with
    // these window listeners so teardown cannot be followed by a fresh leak.
    if (activeListener) {
      window.addEventListener("vesta-cpu-cores-changed", handleCpuCoresChanged);
      window.addEventListener("vesta-ffmpeg-updated", handleFfmpegUpdated);
    }

    subscribeFlashcardProgressEvents({
      isActive: () => activeListener,
      isCancelled: () => cancelRequested,
      getSeriesProgress: () => ({ current: seriesCurrentEpisode, total: seriesTotalEpisodes }),
      translate: (key, params) => t(key, params),
    })
      .then((fn) => { unlisten = fn; })
      .catch(console.error);
  });

  onDestroy(() => {
    flashcardPreview.dispose();
    audioSelection.dispose();
    activeListener = false;
    window.removeEventListener("vesta-cpu-cores-changed", handleCpuCoresChanged);
    window.removeEventListener("vesta-ffmpeg-updated", handleFfmpegUpdated);
    unlisten?.();
    removeWindowSubscriptions?.();
    requirementFeedback.clear();
  });

  function buildConfig(index = 0) {
    return buildFirstEpisodeFlashcardConfig({
      ep: episodeCtrl.episodes[index],
      outputDir,
      cardFilters: settings.cardFilters,
      mediaSettings: mediaForMode(settings.mediaSettings, easyMode),
      videoHwAccel: settings.videoHwAccel,
      activeNoteType,
      getEpisodeNoteType: settings.getEpisodeNoteType,
      targetLanguage: settings.getStudiedLanguagePreference(),
    });
  }

  // Only a confirmed offline state can bypass the requested collection check.
  const useAnkiSentences = $derived(settings.cardFilters.excludeInAnki && ankiStore.status !== "offline");

  function exportFilters() {
    return { ...$state.snapshot(settings.cardFilters), excludeInAnki: useAnkiSentences };
  }

  // Share one collection snapshot per expression field for this preview only.
  let previewSession = { checkAnki: false, hashes: new Map<string, string[]>() };

  $effect(() => {
    if (!previewStore.visible) previewSession.hashes.clear();
  });

  async function preparePreview(config: ReturnType<typeof buildConfig>, session: typeof previewSession) {
    if (!session.checkAnki) return;
    const field = config.field_names.expression;
    const hashes = session.hashes.get(field) ?? await ankiStore.sentenceHashes(field);
    session.hashes.set(field, hashes);
    config.filters.excluded_sentence_hashes = hashes;
  }

  async function loadFile(index: number) {
    const config = buildConfig(index);
    await preparePreview(config, previewSession);
    return invoke<PreviewLine[]>("flashcard_preview", { config });
  }

  const flashcardPreview = new FlashcardPreviewController({
    isBusy: () => generationStore.isBusy,
    canPreview: () => canRunFlashcards,
    isLoading: () => previewStore.loading,
    buildConfig,
    load: (config, onLoaded) => {
      const session = { checkAnki: !!useAnkiSentences, hashes: new Map<string, string[]>() };
      previewSession = session;
      return previewStore.load(config, onLoaded, () => preparePreview(config, session));
    },
    close: () => previewStore.close(),
    setError: (message) => {
      generationStore.error = message;
      if (message) snackbar.show(message, "error");
    },
    missingRequirementsMessage: () => t("flashcards.requiredFieldsMissing"),
    addLog: (message, level) => generationStore.addLog(message, level),
  });

  async function selectOutputDir() {
    try {
      const dir = await selectFlashcardsOutputDir(t);
      if (dir) outputDir = dir;
    } catch (e) {
      generationStore.error = `${t("flashcards.errorSelectingDir")}: ${errorMessage(e)}`;
    }
  }

  function handleExportDueling(ep: EpisodeEntry | undefined, fromPreview = false) {
    return exportDuelingForEpisode({
      ep,
      fromPreview,
      outputDir,
      cardFilters: exportFilters(),
      mediaSettings: $state.snapshot(settings.mediaSettings),
      easyMode,
      videoHwAccel: settings.videoHwAccel,
      activeNoteType,
      getEpisodeNoteType: settings.getEpisodeNoteType,
      targetLanguage: settings.getStudiedLanguagePreference(),
      t,
      isExporting: () => exportingDueling,
      setExporting: (value) => { exportingDueling = value; },
    });
  }

  function startGeneration() {
    return runFlashcardsGenerationFlow({
      episodes: $state.snapshot(episodeCtrl.episodes),
      subtitleLanguages: settings.subtitleLanguages,
      outputDir,
      cardFilters: exportFilters(),
      mediaSettings: $state.snapshot(settings.mediaSettings),
      easyMode,
      videoHwAccel: settings.videoHwAccel,
      activeNoteType,
      automaticNoteType,
      getEpisodeNoteType: settings.getEpisodeNoteType,
      detectEpisodeLanguage: settings.detectEpisodeLanguage,
      getPreferredAudioLanguageCodeForEpisode: settings.getPreferredAudioLanguageCodeForEpisode,
      getStudiedLanguagePreference: settings.getStudiedLanguagePreference,
      pickAudioTrackIndex: (ep, language) =>
        pickAudioTrackIndexForEpisode(ep, language, (error, fileName) => {
          generationStore.addLog(
            `${t("flashcards.audioTracksError")}: ${errorMessage(error)}`,
            "warning",
            fileName,
          );
        }),
      t,
      isCancelled: () => cancelRequested,
      resetCancel: () => { cancelRequested = false; },
      canRunFlashcards,
      onMissingRequirements: promptMissingGenerationRequirements,
      setEpisodeProgress: (current, total) => {
        seriesCurrentEpisode = current;
        seriesTotalEpisodes = total;
      },
    });
  }

  function cancelGeneration() {
    return cancelFlashcardsGeneration((value) => { cancelRequested = value; }, t);
  }

  function resetGeneration() {
    if (generationStore.isBusy) return;
    generationStore.resetRun();

    // Clear files so the user can insert new ones
    audioSelection.reset();
    episodeCtrl.episodes = [];
    generationStore.deckName = "";
  }

  function handleGlobalKeydown(e: KeyboardEvent) {
    handleFlashcardsKeydown(e, {
      active,
      bottomContextMenuOpen: !!episodeCtrl.bottomContextMenu,
      episodeContextMenuIdx: episodeCtrl.episodeContextMenu?.idx ?? null,
      episodeHasMedia: episodeCtrl.episodeContextMenu
        ? Boolean(episodeCtrl.episodes[episodeCtrl.episodeContextMenu.idx]?.mediaPath)
        : false,
      previewVisible: previewStore.visible,
      canRunFlashcards,
      isBusy: generationStore.isBusy,
      isPreviewLoading: previewStore.loading,
      onCloseBottomMenu: episodeCtrl.closeBottomContextMenu,
      onCloseEpisodeMenu: episodeCtrl.closeEpisodeContextMenu,
      onEditContextEpisode: () => { void episodeCtrl.editContextEpisode(); },
      onOpenEpisodeMediaSettings: episodeCtrl.openEpisodeMediaSettings,
      onRemoveEpisode: episodeCtrl.removeEpisode,
      onStartGeneration: () => { void startGeneration(); },
      onCancelGeneration: () => { void cancelGeneration(); },
      onLoadPreview: () => { void flashcardPreview.load(); },
    });
  }
</script>

<svelte:window onkeydown={handleGlobalKeydown} />

<!-- svelte-ignore a11y_no_static_element_interactions -->
<div
  class="h-full flex flex-col bg-gray-900 relative overflow-hidden"
  ondragover={(e) => {
    e.preventDefault();
    if (generationStore.isBusy) {
      if (e.dataTransfer) {
        e.dataTransfer.dropEffect = 'none';
      }
      episodeCtrl.isDraggingOver = false;
      return;
    }
    if (e.dataTransfer) {
      e.dataTransfer.dropEffect = 'copy';
    }
    episodeCtrl.isDraggingOver = episodeCtrl.editingEpisode ? false : true;
  }}
  ondrop={episodeCtrl.handleHtmlDrop}
  ondragleave={(e) => {
    const rt = e.relatedTarget as HTMLElement | null;
    const ct = e.currentTarget as HTMLElement;
    if (rt && ct.contains(rt)) return;
    episodeCtrl.isDraggingOver = false;
  }}
>
  <div class="flex-1 overflow-hidden overflow-x-hidden p-6 flashcards-scroll min-h-0 flex flex-col {generationStore.isBusy ? 'pointer-events-none opacity-60 select-none' : ''}">
  {#if episodeCtrl.isDraggingOver && !episodeCtrl.editingEpisode}
    <div
      class="absolute inset-0 z-50 bg-violet-500/10 border-violet-400/80 text-violet-400 border-2 border-dashed rounded-2xl flex items-center justify-center pointer-events-none"
    >
      <div class="text-center">
        <svg
          class="w-16 h-16 mx-auto mb-3 text-violet-400"
          fill="none"
          stroke="currentColor"
          viewBox="0 0 24 24"
        >
          <path
            stroke-linecap="round"
            stroke-linejoin="round"
            stroke-width="2"
            d="M7 16a4 4 0 01-.88-7.903A5 5 0 1115.9 6L16 6a5 5 0 011 9.9M15 13l-3-3m0 0l-3 3m3-3v12"
          />
        </svg>
        <p class="text-lg font-medium text-violet-300">
          {t("flashcards.dropFileHere")}
        </p>
        <p class="text-sm text-gray-400 mt-1">{t("flashcards.dropFileHint")}</p>
      </div>
    </div>
  {/if}
  <FlashcardsBanners
    {ffmpegAvailable}
    {hasAnyFiles}
    {proactiveLang}
    {proactiveFont}
    isFontBannerDismissed={settings.isFontBannerDismissed}
    onFfmpegInstalled={(ok) => (ffmpegAvailable = ok)}
    onDismissFontBanner={settings.dismissFontBanner}
  />

  {#if previewStore.visible && previewModal}
    {@const FlashcardsPreviewModal = previewModal}
    <FlashcardsPreviewModal
      files={episodeCtrl.episodes.length}
      {loadFile}
      mediaPath={previewMediaPath}
      mediaType={previewMediaType}
      nativeSubsPath={episodeCtrl.episodes[0]?.nativeSubsPath || ""}
      {active}
      {exportingDueling}
      onExportDueling={() => void handleExportDueling(episodeCtrl.episodes[0], true)}
    />
  {/if}

  {#snippet panelContent(panelId: PanelId)}
    {#if panelId === "files"}
      <FilesOutputPanel
        highlightClass={requirementFeedback.classFor('files')}
        episodes={episodeCtrl.episodes}
        getEpisodeNoteType={settings.getEpisodeNoteType}
        {noteTypeOptions}
        contextTarget={episodeCtrl.episodeContextMenu}
        onAddFiles={episodeCtrl.addSeriesMultipleFiles}
        onClearAll={episodeCtrl.clearAllEpisodes}
        {showSnackbar}
        onSwapAll={episodeCtrl.swapAllEpisodesSubs}
        onSwap={episodeCtrl.swapEpisodeSubs}
        onEdit={episodeCtrl.openEpisodeEditor}
        onMediaSettings={episodeCtrl.openEpisodeMediaSettings}
        onRemove={episodeCtrl.removeEpisode}
        onContextMenu={episodeCtrl.openEpisodeContextMenu}
        {outputDir}
        onExpand={(field) => (expandedPathField = field)}
        onSelectOutput={selectOutputDir}
        onClearField={(field) => { if (field === "output") outputDir = ""; }}
      />
    {:else if panelId === "audioClips"}
      <AudioClipsPanel
        bind:this={audioClipsPanel}
        bind:settings={settings.mediaSettings}
        {active}
        {hasAudio}
        mediaType={previewMediaType}
        audioTracks={audioSelection.tracks}
        audioTracksLoading={audioSelection.loading}
        hintLoadMediaFirst={HINT_LOAD_MEDIA_FIRST}
        firstEpisodeMediaPath={episodeCtrl.episodes[0]?.mediaPath || ""}
        firstEpisodeSubsPath={episodeCtrl.episodes[0]?.targetSubsPath || ""}
        episodes={episodeCtrl.episodes}
        onTrackPicked={() => (audioSelection.automatic = false)}
      />
    {:else if panelId === "snapshots"}
      <SnapshotsPanel
        bind:settings={settings.mediaSettings}
        {hasVideo}
        effectiveExportFormat={generationStore.effectiveExportFormat}
        hintLoadVideoFirst={HINT_LOAD_VIDEO_FIRST}
      />
    {:else if panelId === "videoClips"}
      <VideoClipsPanel
        bind:settings={settings.mediaSettings}
        {hasVideo}
        effectiveExportFormat={generationStore.effectiveExportFormat}
        hintLoadVideoFirst={HINT_LOAD_VIDEO_FIRST}
      />
    {:else if panelId === "cardFilters"}
      <div class="space-y-4">
        <PluginSlot point="flashcards.panel" {active} />
        <CardFiltersPanel
          {active}
          bind:filters={settings.cardFilters}
          {hasAnyFiles}
          hintLoadTargetFirst={HINT_LOAD_TARGET_FIRST}
        />
      </div>
    {/if}
  {/snippet}

  <div bind:this={layoutHostEl} class="flex min-h-0 flex-1 flex-col">
    <FlashcardsWorkspace columns={effectiveColumnCount} {easyMode} panel={panelContent}>
      {#snippet sentences()}
        <SentenceOptions multiple={episodeCtrl.episodes.length > 1} {hasAnyFiles} bind:filters={settings.cardFilters} />
      {/snippet}
      {#snippet files()}{@render panelContent("files")}{/snippet}
    </FlashcardsWorkspace>
  </div>

  <FlashcardsOverlays
    episodes={episodeCtrl.episodes}
    {outputDir}
    episodeContextMenu={episodeCtrl.episodeContextMenu}
    bottomContextMenu={episodeCtrl.bottomContextMenu}
    inspectedMatch={episodeCtrl.inspectedMatch}
    inspectedMatchPath={episodeCtrl.inspectedMatchPath}
    editingEpisode={episodeCtrl.editingEpisode}
    editingEpisodeIndex={episodeCtrl.editingEpisodeIndex}
    editingEpisodeField={episodeCtrl.editingEpisodeField}
    {expandedPathField}
    {noteTypeOptions}
    {activeNoteType}
    {dropMediaHint}
    {dropSubtitleHint}
    generateAudio={settings.mediaSettings.generateAudio}
    bind:mediaNoteTypeId={episodeCtrl.mediaNoteTypeId}
    initialMediaNoteTypeId={episodeCtrl.initialMediaNoteTypeId}
    getEpisodeNoteType={settings.getEpisodeNoteType}
    mediaOverrideClass={settings.mediaOverrideClass}
    onCloseEpisodeContextMenu={episodeCtrl.closeEpisodeContextMenu}
    onInspectMatch={episodeCtrl.inspectMatch}
    onCloseInspectMatch={episodeCtrl.closeInspectMatch}
    onEditContextEpisode={episodeCtrl.editContextEpisode}
    onOpenEpisodeMediaSettings={episodeCtrl.openEpisodeMediaSettings}
    onPreviewEpisodeAudio={previewEpisodeAudio}
    onExportDuelingEpisode={(idx) => void handleExportDueling(episodeCtrl.episodes[idx], false)}
    onRemoveEpisode={episodeCtrl.removeEpisode}
    onCloseBottomContextMenu={episodeCtrl.closeBottomContextMenu}
    {onGoToSettings}
    onUpdateEditingNoteType={episodeCtrl.updateEditingNoteType}
    onCloseEpisodeEditor={episodeCtrl.closeEpisodeEditor}
    onRevertEpisodeEditor={episodeCtrl.revertEpisodeEditor}
    onSelectEpisodeFile={episodeCtrl.selectEpisodeFile}
    onClearEpisodeField={episodeCtrl.clearEpisodeField}
    onExpandPathField={(field) => (expandedPathField = field)}
    onSaveEpisodeMediaSettings={episodeCtrl.saveEpisodeMediaSettings}
    onResetEpisodeMediaSettings={episodeCtrl.resetEpisodeMediaSettings}
  />
  </div>

  <!-- Fixed Bottom Band with Action Buttons -->
  <FlashcardsFooterBar
    {easyMode}
    {activeNoteType}
    {noteTypeOptions}
    {automaticNoteType}
    {selectedNoteTypeId}
    {selectNoteType}
    episodes={episodeCtrl.episodes}
    {isApkgSwitchEnabled}
    {canRunFlashcards}
    {generationPromptOpen}
    {generationRequirements}
    {generationRequirementsText}
    onOpenBottomContextMenu={episodeCtrl.openBottomContextMenu}
    {onGoToSettings}
    onPreview={() => { void flashcardPreview.load(); }}
    onStartGeneration={startGeneration}
    onCancelGeneration={cancelGeneration}
    onResetGeneration={resetGeneration}
    onPromptMissingRequirements={promptMissingGenerationRequirements}
    onCloseGenerationPrompt={closeGenerationPrompt}
  />
</div>

<style>
  :global(.media-override-glow) {
    border-color: rgba(167, 139, 250, 0.72) !important;
    box-shadow: 0 0 0 1px rgba(167, 139, 250, 0.28), 0 0 18px rgba(167, 139, 250, 0.22) !important;
  }
  :global(.media-override-glow .searchable-select-input) {
    border-color: rgba(167, 139, 250, 0.72) !important;
    box-shadow: 0 0 0 1px rgba(167, 139, 250, 0.28), 0 0 18px rgba(167, 139, 250, 0.22) !important;
  }
</style>
