<script lang="ts">
  import { contextMenu as fitContextMenu } from "$lib/utils/contextMenu";
  import { onMount, onDestroy } from "svelte";
  import { locale } from "$lib/i18n";
  import { uiMode } from "$lib/stores/uiModeStore.svelte";
  import ProgressFill from "$lib/components/ProgressFill.svelte";
  import ApiKeysCard from "$lib/panels/ApiKeysCard.svelte";
  import TranscribeTiers from "$lib/components/TranscribeTiers.svelte";
  import { DEFAULT_VAD_MODEL_ID } from "$lib/config/vadSelection";
  import type { ApiKeyConfig } from "$lib/config/apiKeys";
  import { diagnosticsStore } from "$lib/stores/diagnosticsStore.svelte";
  import { whisperModelsStore } from "$lib/stores/whisperModelsStore.svelte";
  import {
    recommendWhisperTier,
    type WhisperRecommendedTier,
  } from "$lib/utils/whisperBenchRecommendation";

  interface Props {
    s: (key: any) => string;
    apiKeys: ApiKeyConfig[];
    onAddKey: (defaultProvider: string) => void;
    onEditKey: (id: string) => void;
    onDeleteKey: (id: string) => void;
    onSetDefault: (id: string) => void;
    /** Shared with the llm section's refinement-prompt editor -- genuinely
     * parent-owned, see whisperModelsStore.svelte.ts for why it's a prop
     * here instead of living in the store. */
    highlightedModelId: string | null;
    /** "local" | "cloud" -- kept in SettingsTab.svelte */
    whisperEngine?: string;
  }

  let { s, apiKeys, onAddKey, onEditKey, onDeleteKey, onSetDefault, highlightedModelId }: Props = $props();

  let t = $derived($locale);
  let store = whisperModelsStore;
  let transcribeTiersRef = $state<any>(null);

  let recommendation = $derived(recommendWhisperTier(store.benchTelemetry, diagnosticsStore.data));
  let recommendationSourceKey = $derived(
    recommendation.source === "benchmark"
      ? store.benchTelemetrySource === "imported"
        ? "settings.whisper.benchSourceImported"
        : "settings.whisper.benchSourceCache"
      : "settings.whisper.benchSourceDiagnostics",
  );
  let diagnosticsLabel = $derived(
    recommendation.diagnosticsDevice
      ? `${recommendation.diagnosticsBackend ?? "GPU"} (${recommendation.diagnosticsDevice})`
      : recommendation.diagnosticsBackend,
  );

  const recommendationBadgeClass = (tier: WhisperRecommendedTier) => ({
    vulkan: "bg-cyan-500/20 text-cyan-200 border-cyan-500/35",
    cpu: "bg-indigo-500/20 text-indigo-200 border-indigo-500/35",
    cloud: "bg-amber-500/20 text-amber-200 border-amber-500/35",
  })[tier];

  const recommendationTierKey = (tier: WhisperRecommendedTier) => ({
    vulkan: "settings.whisper.benchTierVulkan",
    cpu: "settings.whisper.benchTierCpu",
    cloud: "settings.whisper.benchTierCloud",
  })[tier];

  const whisperModelIconPath = (modelId: string) => ({
    tiny: "M13 3L4 14h7l-1 7 9-12h-7l1-6z",
    base: "M5 15v2m4-6v6m4-10v10m4-7v7m4-4v4",
    small: "M4 12h3l2-5 4 10 2-5h5",
    medium: "M4 6h16M7 12h10M10 18h4",
    large: "M12 6v6l4 2m5-2a9 9 0 11-18 0 9 9 0 0118 0z",
  })[modelId] ?? "M9 3h6m-7 4h8a3 3 0 013 3v7a3 3 0 01-3 3H8a3 3 0 01-3-3v-7a3 3 0 013-3zm4 3v4m-2-2h4";

  const whisperModelAccent = (modelId: string) => ({
    tiny: "bg-amber-500/15 text-amber-200",
    base: "bg-sky-500/15 text-sky-200",
    small: "bg-emerald-500/15 text-emerald-200",
    medium: "bg-indigo-500/15 text-indigo-200",
    large: "bg-fuchsia-500/15 text-fuchsia-200",
  })[modelId] ?? "bg-cyan-500/15 text-cyan-200";

  function handleModelDblClick(model: { id: string; downloaded: boolean }) {
    if (!model.downloaded && !store.isDownloading) {
      void store.downloadModel(model.id, true);
    } else if (model.downloaded) {
      store.setDefaultWhisperModel(model.id);
    }
  }

  // The only dispatchers of these two events are TranscribeTiers.svelte
  // (rendered as our own child below) and this panel's own model grid, so
  // it's safe for this listener pair to live and die with this panel --
  // unlike the Tauri "transcribe-progress" listener (a real backend
  // subscription that must survive section navigation), which stays
  // registered in SettingsTab.svelte's app-lifetime onMount instead. See
  // [[vesta-settings-refactor]].
  function handleDownloadWhisperModelEvent(e: Event) {
    const customEvent = e as CustomEvent<{ modelId: string }>;
    const modelId = customEvent.detail?.modelId;
    if (modelId) void store.downloadModel(modelId, true);
  }

  function handleUninstallWhisperModelEvent(e: Event) {
    const customEvent = e as CustomEvent<{ modelId: string }>;
    const modelId = customEvent.detail?.modelId;
    if (modelId) void store.uninstallModel(modelId);
  }

  onMount(() => {
    window.addEventListener("vesta-download-whisper-model", handleDownloadWhisperModelEvent);
    window.addEventListener("vesta-uninstall-whisper-model", handleUninstallWhisperModelEvent);
    void diagnosticsStore.refresh();
    void store.refreshAddons();
  });

  onDestroy(() => {
    window.removeEventListener("vesta-download-whisper-model", handleDownloadWhisperModelEvent);
    window.removeEventListener("vesta-uninstall-whisper-model", handleUninstallWhisperModelEvent);
  });
</script>

<ApiKeysCard
  title={s("apiKeysSaved")}
  addButtonLabel={s("addProviderButton")}
  defaultProvider="groq"
  {apiKeys}
  {onAddKey}
  {onEditKey}
  {onDeleteKey}
  {onSetDefault}
/>

<!-- Hardware & Benchmark Recommendation -->
<section
  id="whisper-bench-recommendation"
  aria-labelledby="whisper-bench-recommendation-title"
  class="glass-card p-4 mt-4 mb-4 flex flex-col gap-3"
>
  <div class="flex flex-wrap items-center justify-between gap-3">
    <div class="flex items-center gap-3 min-w-0">
      <div class="w-9 h-9 rounded-lg bg-cyan-500/20 text-cyan-300 flex items-center justify-center shrink-0">
        <svg aria-hidden="true" class="w-5 h-5" fill="none" stroke="currentColor" viewBox="0 0 24 24">
          <path stroke-linecap="round" stroke-linejoin="round" stroke-width="2" d="M13 10V3L4 14h7v7l9-11h-7z" />
        </svg>
      </div>
      <div class="min-w-0">
        <h3 id="whisper-bench-recommendation-title" class="text-sm font-bold text-white">
          {t("settings.whisper.benchTitle")}
        </h3>
        <div class="flex flex-wrap items-center gap-2 mt-1">
          <span
            data-testid="whisper-bench-tier-badge"
            class="inline-flex items-center px-2 py-0.5 rounded-md text-xs font-bold border {recommendationBadgeClass(recommendation.tier)}"
          >
            {t(recommendationTierKey(recommendation.tier))}
          </span>
          <span
            data-testid="whisper-bench-source"
            class="inline-flex items-center px-2 py-0.5 rounded-md text-[11px] text-gray-300 bg-white/5 border border-white/10"
          >
            {t(recommendationSourceKey)}
          </span>
        </div>
      </div>
    </div>

    <div class="flex flex-wrap items-center gap-2">
      <button
        type="button"
        onclick={() => void store.importBenchTelemetryFile()}
        title={t("settings.whisper.benchImportTitle")}
        class="inline-flex items-center gap-1.5 px-3 py-1.5 rounded-lg text-xs font-bold text-cyan-200 bg-cyan-500/15 hover:bg-cyan-500/25 border border-cyan-500/30 transition-colors cursor-pointer"
      >
        <svg aria-hidden="true" class="w-3.5 h-3.5" fill="none" stroke="currentColor" viewBox="0 0 24 24">
          <path stroke-linecap="round" stroke-linejoin="round" stroke-width="2" d="M4 16v1a3 3 0 003 3h10a3 3 0 003-3v-1m-4-8l-4-4m0 0L8 8m4-4v12" />
        </svg>
        {t("settings.whisper.benchImport")}
      </button>

      <button
        type="button"
        onclick={() => { void store.refreshBenchTelemetry(); void diagnosticsStore.refresh(true); }}
        title={t("settings.whisper.benchRefresh")}
        aria-label={t("settings.whisper.benchRefresh")}
        class="inline-flex items-center justify-center p-1.5 rounded-lg text-gray-300 hover:text-white bg-white/5 hover:bg-white/10 border border-white/10 transition-colors cursor-pointer"
      >
        <svg aria-hidden="true" class="w-4 h-4" fill="none" stroke="currentColor" viewBox="0 0 24 24">
          <path stroke-linecap="round" stroke-linejoin="round" stroke-width="2" d="M4 4v5h.582m15.356 2A8.001 8.001 0 004.582 9M20 20v-5h-.581m0 0a8.003 8.003 0 01-15.357-2" />
        </svg>
      </button>

      {#if store.benchTelemetrySource === "imported"}
        <button
          type="button"
          onclick={() => store.clearImportedBenchTelemetry()}
          class="inline-flex items-center gap-1.5 px-3 py-1.5 rounded-lg text-xs font-bold text-red-300 bg-red-500/10 hover:bg-red-500/20 border border-red-500/30 transition-colors cursor-pointer"
        >
          {t("settings.whisper.benchClear")}
        </button>
      {/if}
    </div>
  </div>

  <div class="text-xs text-gray-300 space-y-1">
    {#if recommendation.source === "benchmark"}
      {#if recommendation.allFailed}
        <p class="text-amber-300">
          {t("settings.whisper.benchAllFailed", { count: recommendation.rowCount })}
        </p>
      {:else if recommendation.bestRow}
        <p>
          {t("settings.whisper.benchSummary", {
            backend: recommendation.bestRow.backend.toUpperCase(),
            rtf: recommendation.bestRow.rtf.toFixed(2),
            wall: recommendation.bestRow.wallSeconds.toFixed(1),
            model: recommendation.bestRow.model || "—",
          })}
        </p>
        {#if recommendation.tier === "cloud"}
          <p class="text-amber-300">{t("settings.whisper.benchSlowLocalHint")}</p>
        {/if}
        {#if recommendation.desktopUsesVulkanNote}
          <p class="text-cyan-300/90">
            {t("settings.whisper.benchDesktopVulkanNote", {
              backend: recommendation.bestRow.backend.toUpperCase(),
            })}
          </p>
        {/if}
      {/if}
      {#if recommendation.vadRecommended}
        <p class="text-emerald-300">{t("settings.whisper.benchVadHint")}</p>
      {/if}
    {:else}
      <p class="text-gray-400">
        {diagnosticsLabel
          ? t("settings.whisper.benchDiagnosticsSummary", { backend: diagnosticsLabel })
          : t("settings.whisper.benchDiagnosticsChecking")}
      </p>
    {/if}
  </div>
</section>

<!-- Whisper Tiers (priority list + failover) -->
<div id="transcribe-tiers" class="glass-card flex flex-col mb-6 mt-4 {highlightedModelId === 'transcribe-tiers' ? 'requirement-pulse' : ''}">
  <div class="p-4 border-b border-white/5 flex items-center justify-between gap-3 w-full">
    <div class="flex items-center gap-3">
      <div class="w-9 h-9 rounded-lg bg-indigo-500/20 text-indigo-300 flex items-center justify-center shrink-0">
        <svg class="w-5 h-5" fill="none" stroke="currentColor" viewBox="0 0 24 24">
          <path stroke-linecap="round" stroke-linejoin="round" stroke-width="2" d="M4 6h16M4 12h10M4 18h6" />
        </svg>
      </div>
      <div>
        <h3 class="text-sm font-bold text-white">{t("transcribe.tiers.cardTitle")}</h3>
      </div>
    </div>
    <button
      type="button"
      onclick={() => transcribeTiersRef?.triggerAddTier()}
      class="inline-flex items-center justify-center gap-2 rounded-lg bg-indigo-500 px-3.5 py-2 text-xs font-bold text-white shadow-lg shadow-indigo-500/20 hover:bg-indigo-400 transition-colors cursor-pointer"
    >
      + {t("tiers.addTier")}
    </button>
  </div>
  <div class="p-4">
    <TranscribeTiers bind:this={transcribeTiersRef} />
  </div>
</div>



<div
  id="whisper-models"
  class="mt-6 glass-card p-5"
  class:notification-target-pulse={highlightedModelId === "notification-whisper"}
  role="group"
  oncontextmenu={(e) => store.openWhisperPanelContextMenu(e)}
>
  <div class="flex items-center gap-3 mb-4">
    <div class="w-8 h-8 rounded-lg bg-cyan-500/20 flex items-center justify-center text-cyan-200">
      <svg class="w-5 h-5" fill="none" stroke="currentColor" viewBox="0 0 24 24">
        <path stroke-linecap="round" stroke-linejoin="round" stroke-width="2" d="M9.75 17L9 20l-1 1h8l-1-1-.75-3M3 13h18M5 17h14a2 2 0 002-2V5a2 2 0 00-2-2H5a2 2 0 00-2 2v10a2 2 0 002 2z" />
      </svg>
    </div>
    <div class="flex-1">
      <h3 class="text-sm font-bold text-white">{t("transcribe.whisperModel")}</h3>
    </div>
  </div>

  <div class="grid grid-cols-1 md:grid-cols-3 gap-3 mb-4">
    <div class="p-4 rounded-xl bg-cyan-500/10 border border-cyan-500/25">
      <p class="text-xs uppercase tracking-wide text-cyan-300/70 mb-1">{t("settings.modelsDownloadedLocally")}</p>
      <p class="text-2xl font-bold text-white">{store.downloadedWhisperCount}/{store.whisperModels.length}</p>
    </div>
    <div class="p-4 rounded-xl bg-white/5 border border-white/10">
      <p class="text-xs uppercase tracking-wide text-gray-500 mb-1">{t("settings.default")}</p>
      <p class="text-2xl font-bold text-white">{store.whisperModels.some((m) => m.id === store.defaultWhisperModel && m.downloaded) && store.defaultWhisperModel ? (t(`transcribe.model${store.defaultWhisperModel.charAt(0).toUpperCase()}${store.defaultWhisperModel.slice(1)}`) || store.defaultWhisperModel) : "—"}</p>
    </div>
    <div class="p-4 rounded-xl bg-emerald-500/10 border border-emerald-500/25">
      <p class="text-xs uppercase tracking-wide text-emerald-300/70 mb-1">{t("settings.ready")}</p>
      <p class="text-2xl font-bold text-white">{store.downloadedWhisperCount > 0 ? t("common.yes") : t("common.no")}</p>
    </div>
  </div>

  <div class="grid grid-cols-1 sm:grid-cols-2 xl:grid-cols-5 gap-3" role="radiogroup" aria-label={t("settings.whisper.modelLabel")}>
    {#each store.whisperModels as model (model.id)}
      <!-- svelte-ignore a11y_no_static_element_interactions -->
      <div
        id={model.id}
        onclick={() => store.handleWhisperModelClick(model)}
        ondblclick={() => handleModelDblClick(model)}
        oncontextmenu={(e) => store.openContextMenu(e, model)}
        onkeydown={(e) => {
          if (e.key === "Enter" || e.key === " ") {
            e.preventDefault();
            store.handleWhisperModelClick(model);
          }
        }}
        role="radio"
        aria-checked={store.defaultWhisperModel === model.id && model.downloaded}
        aria-disabled={store.busy}
        tabindex="0"
        class="group relative overflow-hidden min-h-[8.5rem] p-4 rounded-xl text-center transition-colors duration-200 border cursor-pointer select-none
          {store.defaultWhisperModel === model.id && model.downloaded
          ? 'bg-cyan-500/20 border-cyan-500/50 text-white shadow-[0_0_15px_rgba(6,182,212,0.15)]'
          : model.downloaded
            ? 'bg-white/10 hover:bg-white/20 border-white/20 text-gray-200'
            : 'bg-white/5 hover:bg-white/10 border-transparent text-gray-500 opacity-60 hover:opacity-90'}
          {highlightedModelId === model.id ? 'requirement-pulse' : ''}"
        title={model.downloaded ? t("settings.whisperDownloadedHint") : t("settings.whisperNotDownloadedHint")}
      >
        {#if store.isDownloading && store.downloadingModelId === model.id}
          <ProgressFill value={store.progress} />
        {/if}
        <!-- Top-Right Action Button -->
        <div class="absolute top-2 right-2 z-10 flex items-center">
          {#if !model.downloaded}
            {#if store.downloadingModelId === model.id}
              <button
                type="button"
                onclick={(e) => { e.stopPropagation(); void store.cancelModelDownload(); }}
                disabled={store.isCancellingDownload}
                class="text-red-400 hover:text-red-300 transition-colors p-1 bg-red-500/15 hover:bg-red-500/25 rounded-md border border-red-500/30 flex items-center justify-center cursor-pointer shadow-sm"
                title={t("settings.stopModelDownload")}
                aria-label={t("settings.stopModelDownload")}
              >
                {#if store.isCancellingDownload}
                  <svg aria-hidden="true" class="w-3.5 h-3.5 animate-spin" fill="none" viewBox="0 0 24 24">
                    <circle class="opacity-25" cx="12" cy="12" r="10" stroke="currentColor" stroke-width="4"></circle>
                    <path class="opacity-75" fill="currentColor" d="M4 12a8 8 0 018-8V0C5.373 0 0 5.373 0 12h4z"></path>
                  </svg>
                {:else}
                  <svg aria-hidden="true" class="w-3.5 h-3.5" fill="none" stroke="currentColor" viewBox="0 0 24 24">
                    <path stroke-linecap="round" stroke-linejoin="round" stroke-width="2" d="M6 6h12v12H6z" />
                  </svg>
                {/if}
              </button>
            {:else}
              <button
                type="button"
                onclick={(e) => { e.stopPropagation(); void store.downloadModel(model.id, true); }}
                class="text-amber-400 hover:text-cyan-300 transition-colors p-1 bg-amber-500/10 hover:bg-cyan-500/20 border border-amber-500/20 hover:border-cyan-500/40 rounded-md cursor-pointer shadow-sm"
                title={t("settings.download")}
                aria-label={t("settings.download")}
                disabled={store.isDownloading}
              >
                <svg aria-hidden="true" class="w-3.5 h-3.5" fill="none" stroke="currentColor" viewBox="0 0 24 24">
                  <path stroke-linecap="round" stroke-linejoin="round" stroke-width="2" d="M4 16v1a3 3 0 003 3h10a3 3 0 003-3v-1m-4-4l-4 4m0 0l-4-4m4 4V4"/>
                </svg>
              </button>
            {/if}
          {:else}
            <!-- Subtle uninstall/remove button (trash icon) on hover/top-right -->
            <button
              type="button"
              onclick={(e) => { e.stopPropagation(); void store.uninstallModel(model.id); }}
              disabled={store.busy}
              class="opacity-0 group-hover:opacity-100 focus:opacity-100 text-gray-400 hover:text-red-400 hover:bg-red-500/15 p-1 rounded-md transition-colors cursor-pointer border border-transparent hover:border-red-500/30"
              title={t("settings.remove")}
              aria-label={t("settings.remove")}
            >
              <svg aria-hidden="true" class="w-3.5 h-3.5" fill="none" stroke="currentColor" viewBox="0 0 24 24">
                <path stroke-linecap="round" stroke-linejoin="round" stroke-width="2" d="M19 7l-.867 12.142A2 2 0 0116.138 21H7.862a2 2 0 01-1.995-1.858L5 7m5 4v6m4-6v6m1-10V4a1 1 0 00-1-1h-4a1 1 0 00-1 1v3M4 7h16" />
              </svg>
            </button>
          {/if}
        </div>

        <div class="mx-auto mb-2 flex h-11 w-11 items-center justify-center rounded-xl border border-white/10 {whisperModelAccent(model.id)}">
          <svg class="h-5 w-5" fill="none" stroke="currentColor" viewBox="0 0 24 24">
            <path stroke-linecap="round" stroke-linejoin="round" stroke-width="2" d={whisperModelIconPath(model.id)} />
          </svg>
        </div>
        <div class="font-bold text-sm">
          {t(`transcribe.model${model.id.charAt(0).toUpperCase()}${model.id.slice(1)}`) || model.name}
        </div>
        <div class="text-[10px] text-gray-500 mt-1">{model.size}</div>
        {#if !model.downloaded}
          <div class="text-[9px] text-amber-400/70 mt-0.5">
            {#if store.downloadingModelId === model.id}
              {t("settings.downloading")} {store.progress > 0 ? `${store.progress}%` : ""}
            {:else}
              {t("settings.notDownloaded")}
            {/if}
          </div>
        {:else if store.defaultWhisperModel === model.id}
          <div class="text-[9px] text-cyan-400 mt-0.5 font-bold">{t("settings.default")}</div>
        {:else}
          <div class="text-[9px] text-emerald-400/80 mt-0.5">{t("settings.ready")}</div>
        {/if}
      </div>
    {/each}
  </div>
</div>

<!-- Silero VAD & Custom VAD Card -->
<div
  id="silero-vad"
  class="mt-6 glass-card p-5 {highlightedModelId === 'silero-vad' ? 'requirement-pulse' : ''}"
>
  <div class="flex items-center gap-3 mb-4">
    <div class="w-8 h-8 rounded-lg bg-emerald-500/20 flex items-center justify-center text-emerald-300">
      <svg class="w-5 h-5" fill="none" stroke="currentColor" viewBox="0 0 24 24">
        <path stroke-linecap="round" stroke-linejoin="round" stroke-width="2" d="M19 11a7 7 0 01-7 7m0 0a7 7 0 01-7-7m7 7v4m0 0H8m4 0h4m-4-8a3 3 0 100-6 3 3 0 000 6z" />
      </svg>
    </div>
    <div class="flex-1">
      <h3 class="text-sm font-bold text-white">{t("transcribe.vad")}</h3>

    </div>
  </div>

  <div class="grid grid-cols-1 gap-3 xl:grid-cols-2">
    {#each [...store.vadModels].sort((a, b) => Number(b.id === "webrtc") - Number(a.id === "webrtc")) as model (model.id)}
      {@const isActive = !store.vadSelection.customPath && store.vadSelection.modelId === model.id}
      <div
        role="button"
        tabindex="0"
        aria-pressed={isActive}
        aria-disabled={store.busy}
        onclick={() => store.handleVadModelClick(model)}
        onkeydown={(e) => {
          if (e.key === "Enter" || e.key === " ") {
            e.preventDefault();
            store.handleVadModelClick(model);
          }
        }}
        class="relative isolate overflow-hidden p-4 rounded-xl border flex items-center justify-between gap-4 transition-colors select-none {store.busy ? 'cursor-default' : 'cursor-pointer'} {isActive
          ? 'bg-emerald-500/10 border-emerald-500/25'
          : 'bg-white/5 border-white/10 hover:bg-white/10'}"
      >
        {#if store.downloadingVadId === model.id}
          <ProgressFill value={store.progress} accent="emerald" />
        {/if}
        <div class="relative min-w-0 flex-1">
          <div class="flex items-center gap-2 flex-wrap">
            <svg class="w-5 h-5 shrink-0 text-emerald-300" fill="none" stroke="currentColor" viewBox="0 0 24 24" stroke-width="1.8" aria-hidden="true"><path stroke-linecap="round" stroke-linejoin="round" d={model.id === "webrtc" ? "m13 2-9 12h7l-1 8 10-12h-7l1-8Z" : "M9 12l2 2 4-4M12 3l8 4v5c0 5-8 9-8 9s-8-4-8-9V7l8-4Z"} /></svg>
            <span class="text-sm font-bold text-white">{uiMode.expertMode ? t(model.id === "webrtc" ? "vad.fastExpert" : "vad.accurateExpert") : t(model.id === "webrtc" ? "vad.fastLight" : "vad.accurateHeavy")}</span>
            {#if model.id === DEFAULT_VAD_MODEL_ID}
              <span class="text-[9px] text-gray-500 uppercase tracking-wide">{t("settings.default")}</span>
            {/if}
            {#if model.id !== "webrtc"}<span class="text-[10px] text-gray-500">{model.size}</span>{/if}
            {#if model.downloaded && isActive}
              <span class="text-[9px] font-bold text-emerald-400 uppercase tracking-wide">{t("settings.ready")}</span>
            {/if}
          </div>
        </div>
        {#if model.id !== "webrtc"}
          {#if model.downloaded}
            <button
              type="button"
              onclick={(e) => { e.stopPropagation(); void store.uninstallVad(model.id); }}
              disabled={store.busy}
              class="relative z-10 shrink-0 px-3 py-1.5 rounded-lg text-xs font-bold text-red-300 bg-red-500/10 hover:bg-red-500/20 border border-red-500/30 transition-colors cursor-pointer disabled:opacity-50"
            >
              {t("settings.uninstall")}
            </button>
          {:else}
            <button
              type="button"
              onclick={(e) => { e.stopPropagation(); void store.downloadVad(model.id); }}
              disabled={store.busy}
              class="relative z-10 shrink-0 px-3 py-1.5 rounded-lg text-xs font-bold text-white bg-cyan-600 hover:bg-cyan-500 disabled:opacity-50 transition-colors cursor-pointer"
            >
              {t("settings.download")}
            </button>
          {/if}
        {/if}
      </div>
    {/each}

    {#if uiMode.expertMode}
    <!-- Custom VAD model: arbitrary local .bin, bypasses the table above -->
    <div class="xl:col-span-2 p-4 rounded-xl border flex items-center justify-between gap-4 transition-colors {store.vadSelection.customPath
      ? 'bg-emerald-500/10 border-emerald-500/25'
      : 'bg-white/5 border-white/10'}">
      <div class="min-w-0">
        <div class="flex items-center gap-2 flex-wrap">
          <span class="text-sm font-bold text-white">{t("settings.whisper.vadCustomLabel")}</span>
          {#if store.vadSelection.customPath}
            {#if store.vadCustomValid}
              <span class="text-[9px] font-bold text-emerald-400 uppercase tracking-wide">{t("settings.whisper.vadCustomActive")}</span>
            {:else}
              <span class="text-[9px] text-red-400">{t("settings.whisper.vadCustomInvalid")}</span>
            {/if}
          {/if}
        </div>
        {#if store.vadSelection.customPath}
          <p class="text-xs text-gray-400 mt-1 truncate" title={store.vadSelection.customPath}>{store.vadSelection.customPath}</p>
        {/if}
      </div>
      <div class="shrink-0 flex items-center gap-2">
        <button
          type="button"
          onclick={() => void store.pickCustomVad()}
          class="px-3 py-1.5 rounded-lg text-xs font-bold text-white bg-cyan-600 hover:bg-cyan-500 transition-colors cursor-pointer"
        >
          {t("settings.whisper.vadCustomPick")}
        </button>
        {#if store.vadSelection.customPath}
          <button
            type="button"
            onclick={() => store.clearCustomVad()}
            class="px-3 py-1.5 rounded-lg text-xs font-bold text-red-300 bg-red-500/10 hover:bg-red-500/20 border border-red-500/30 transition-colors cursor-pointer"
          >
            {t("settings.remove")}
          </button>
        {/if}
      </div>
    </div>
    {/if}
  </div>
</div>

{#if store.contextMenu}
  <!-- svelte-ignore a11y_no_static_element_interactions -->
  <div
    class="fixed inset-0 z-50"
    onmousedown={() => store.closeContextMenu()}
    oncontextmenu={(e) => { e.preventDefault(); store.closeContextMenu(); }}
  >
    <div
      use:fitContextMenu={{ x: store.contextMenu.x, y: store.contextMenu.y, close: () => store.closeContextMenu() }}
      class="absolute bg-gray-900/98 border border-white/10 rounded-xl shadow-2xl py-1 min-w-[190px] animate-fade-in overflow-hidden"

      onmousedown={(e) => e.stopPropagation()}
    >
      <div class="px-3 py-1.5 border-b border-white/5 bg-white/5 mb-1">
        <span class="text-xs font-bold text-gray-400 uppercase tracking-wide">
          {store.contextMenu.kind === "model" ? `Whisper: ${store.contextMenu.modelId}` : "Whisper"}
        </span>
      </div>
      {#if store.contextMenu.kind === "panel"}
        <button
          class="w-full text-left px-4 py-2 text-sm text-gray-300 hover:bg-white/10 hover:text-white flex items-center gap-2 transition-colors"
          onclick={() => {
            void store.refreshModels();
            store.closeContextMenu();
          }}
        >
          <svg class="w-4 h-4" fill="none" stroke="currentColor" viewBox="0 0 24 24"><path stroke-linecap="round" stroke-linejoin="round" stroke-width="2" d="M4 4v5h.582m15.356 2A8.001 8.001 0 004.582 9M20 20v-5h-.581m0 0a8.003 8.003 0 01-15.357-2" /></svg>
          {t("settings.refreshStatus")}
        </button>
        {#if store.whisperModels.some((model) => !model.downloaded)}
          <button
            class="w-full text-left px-4 py-2 text-sm text-cyan-300 hover:bg-cyan-500/10 hover:text-cyan-200 flex items-center gap-2 transition-colors"
            onclick={() => {
              const nextModel = store.whisperModels.find((model) => !model.downloaded);
              if (nextModel) void store.downloadModel(nextModel.id, true);
              store.closeContextMenu();
            }}
          >
            <svg class="w-4 h-4" fill="none" stroke="currentColor" viewBox="0 0 24 24"><path stroke-linecap="round" stroke-linejoin="round" stroke-width="2" d="M4 16v1a3 3 0 003 3h10a3 3 0 003-3v-1m-4-4l-4 4m0 0l-4-4m4 4V4" /></svg>
            {t("settings.downloadNext")}
          </button>
        {/if}
      {:else if store.contextMenu.downloaded && store.contextMenu.modelId}
        <button
          class="w-full text-left px-4 py-2 text-sm text-gray-300 hover:bg-white/10 hover:text-white flex items-center gap-2 transition-colors"
          onclick={() => {
            if (store.contextMenu?.modelId) store.setDefaultWhisperModel(store.contextMenu.modelId);
            store.closeContextMenu();
          }}
        >
          <svg class="w-4 h-4" fill="none" stroke="currentColor" viewBox="0 0 24 24"><path stroke-linecap="round" stroke-linejoin="round" stroke-width="2" d="M5 13l4 4L19 7" /></svg>
          {t("settings.setAsDefault")}
        </button>
        <button
          class="w-full text-left px-4 py-2 text-sm text-red-400 hover:bg-red-500/10 hover:text-red-300 flex items-center gap-2 transition-colors"
          onclick={() => {
            if (store.contextMenu?.modelId) void store.uninstallModel(store.contextMenu.modelId);
            store.closeContextMenu();
          }}
        >
          <svg class="w-4 h-4" fill="none" stroke="currentColor" viewBox="0 0 24 24"><path stroke-linecap="round" stroke-linejoin="round" stroke-width="2" d="M19 7l-.867 12.142A2 2 0 0116.138 21H7.862a2 2 0 01-1.995-1.858L5 7m5 4v6m4-6v6m1-10V4a1 1 0 00-1-1h-4a1 1 0 00-1 1v3M4 7h16" /></svg>
          {t("settings.remove")}
        </button>
      {:else if store.contextMenu.modelId}
        <button
          class="w-full text-left px-4 py-2 text-sm text-cyan-300 hover:bg-cyan-500/10 hover:text-cyan-200 flex items-center gap-2 transition-colors"
          onclick={() => {
            if (store.contextMenu?.modelId) void store.downloadModel(store.contextMenu.modelId, true);
            store.closeContextMenu();
          }}
        >
          <svg class="w-4 h-4" fill="none" stroke="currentColor" viewBox="0 0 24 24"><path stroke-linecap="round" stroke-linejoin="round" stroke-width="2" d="M4 16v1a3 3 0 003 3h10a3 3 0 003-3v-1m-4-4l-4 4m0 0l-4-4m4 4V4" /></svg>
          {t("settings.downloadAndSet")}
        </button>
      {/if}
    </div>
  </div>
{/if}
