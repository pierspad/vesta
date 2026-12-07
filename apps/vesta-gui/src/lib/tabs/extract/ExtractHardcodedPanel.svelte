<script lang="ts">
  import { onDestroy } from "svelte";
  import SearchableSelect from "$lib/components/SearchableSelect.svelte";
  import AspectRatioLock from "$lib/components/AspectRatioLock.svelte";
  import EmptyStatusLabel from "$lib/components/EmptyStatusLabel.svelte";
  import LoadingSpinner from "$lib/components/LoadingSpinner.svelte";
  import { numberControl } from "$lib/utils/numberControl";
  import { languages as allLanguages, getLanguageSearchTerms } from "$lib/config/languages";
  import type { VideoFramePreview, VideoRoi } from "$lib/services/ocr";
  import { locale } from "$lib/i18n";
  import {
    FPS_OPTIONS,
    ROI_HANDLES,
    ROI_PRESET_BOTTOM,
    ROI_PRESET_FULL,
    ROI_PRESET_TOP,
    type RoiDragState,
    type RoiResizeHandle,
    applyRoiPercentUpdate,
    clamp01,
    computeFrameStageDimensions,
    computeRoiDragUpdate,
    formatTimestamp,
    roundRoiValue,
  } from "./extractRoiMath";

  let {
    path,
    isVideoMedia,
    roi = $bindable(),
    sampleFps = $bindable(),
    hardcodedLanguage = $bindable(),
    framePreview,
    frameTimeMs = $bindable(),
    loadingFrame,
    onLoadPreviewFrame,
    onSeekPreviewFrame,
  }: {
    path: string;
    isVideoMedia: boolean;
    roi: VideoRoi;
    sampleFps: number;
    hardcodedLanguage: string;
    framePreview: VideoFramePreview | null;
    frameTimeMs: number | null;
    loadingFrame: boolean;
    onLoadPreviewFrame: (timeMs?: number | null) => void | Promise<void>;
    onSeekPreviewFrame: (deltaMs: number) => void;
  } = $props();

  let t = $derived($locale);
  let lockedRoiRatio = $state<number | null>(null);
  let roiContainerEl = $state<HTMLDivElement | null>(null);
  let roiDragState = $state<RoiDragState | null>(null);

  let previewProgressPct = $derived(
    framePreview && framePreview.duration_ms > 0
      ? Math.max(0, Math.min(100, ((frameTimeMs ?? framePreview.time_ms) / framePreview.duration_ms) * 100))
      : 0,
  );
  let stageDimensions = $derived(computeFrameStageDimensions(framePreview));

  let hardcodedLanguageOptions = $derived([
    { value: "auto", label: t("transcribe.autoDetect"), icon: "🌐" },
    ...allLanguages.map((lang) => ({
      value: lang.code,
      label: lang.name,
      icon: lang.flag,
      searchTerms: getLanguageSearchTerms(lang.code),
    })),
  ]);

  $effect(() => {
    void path;
    roiDragState = null;
    stopRoiWindowListeners();
  });

  onDestroy(() => {
    stopRoiWindowListeners();
  });

  function setRoiPreset(preset: "bottom" | "top" | "full") {
    roi = preset === "bottom" ? { ...ROI_PRESET_BOTTOM } : preset === "top" ? { ...ROI_PRESET_TOP } : { ...ROI_PRESET_FULL };
    if (lockedRoiRatio !== null && roi.height > 0) {
      lockedRoiRatio = roi.width / roi.height;
    }
  }

  function centerRoiHorizontally() {
    roi = { ...roi, x: roundRoiValue(clamp01((1 - roi.width) / 2)) };
  }

  function updateRoiPercent(field: keyof VideoRoi, percent: number) {
    roi = applyRoiPercentUpdate(roi, field, percent, lockedRoiRatio);
  }

  function normalizedPointerCoords(e: PointerEvent): { nx: number; ny: number } | null {
    if (!roiContainerEl) return null;
    const rect = roiContainerEl.getBoundingClientRect();
    if (!rect.width || !rect.height) return null;
    return {
      nx: clamp01((e.clientX - rect.left) / rect.width),
      ny: clamp01((e.clientY - rect.top) / rect.height),
    };
  }

  function startRoiWindowListeners() {
    if (typeof window === "undefined") return;
    window.addEventListener("pointermove", handleRoiPointerMove);
    window.addEventListener("pointerup", handleRoiPointerUp);
    window.addEventListener("pointercancel", handleRoiPointerUp);
  }

  function stopRoiWindowListeners() {
    if (typeof window === "undefined") return;
    window.removeEventListener("pointermove", handleRoiPointerMove);
    window.removeEventListener("pointerup", handleRoiPointerUp);
    window.removeEventListener("pointercancel", handleRoiPointerUp);
  }

  function handleRoiResizeDown(e: PointerEvent, handle: RoiResizeHandle) {
    if (e.pointerType === "mouse" && e.button !== 0) return;
    e.stopPropagation();
    const coords = normalizedPointerCoords(e);
    if (!coords) return;
    roiDragState = {
      mode: "resize",
      handle,
      startX: coords.nx,
      startY: coords.ny,
      originRoi: { ...roi },
    };
    startRoiWindowListeners();
  }

  function handleRoiPointerDown(e: PointerEvent) {
    if (e.pointerType === "mouse" && e.button !== 0) return;
    const coords = normalizedPointerCoords(e);
    if (!coords) return;
    const inside =
      coords.nx >= roi.x &&
      coords.nx <= roi.x + roi.width &&
      coords.ny >= roi.y &&
      coords.ny <= roi.y + roi.height;
    roiDragState = {
      mode: inside ? "move" : "draw",
      startX: coords.nx,
      startY: coords.ny,
      originRoi: { ...roi },
    };
    startRoiWindowListeners();
  }

  function handleRoiPointerMove(e: PointerEvent) {
    if (!roiDragState) return;
    const coords = normalizedPointerCoords(e);
    if (!coords) return;
    roi = computeRoiDragUpdate(roiDragState, coords, lockedRoiRatio);
  }

  function handleRoiPointerUp() {
    roiDragState = null;
    stopRoiWindowListeners();
  }
</script>

<div id="hardcoded-roi-panel" class="flex min-h-0 flex-1 flex-col gap-4">
  <div class="flex flex-wrap items-center justify-between gap-3 shrink-0">
    <div class="min-w-0">
      <h3 class="text-lg font-semibold flex items-center gap-2 text-cyan-400">
        <svg aria-hidden="true" class="w-5 h-5 shrink-0" fill="none" stroke="currentColor" stroke-width="2" viewBox="0 0 24 24">
          <path stroke-linecap="round" stroke-linejoin="round" d="M4 8V5a1 1 0 011-1h3M16 4h3a1 1 0 011 1v3M4 16v3a1 1 0 001 1h3m9 0h3a1 1 0 001-1v-3" />
          <path stroke-linecap="round" stroke-linejoin="round" d="M8 14h8M9 10h6" />
        </svg>
        {t("extract.hardcodedTitle")}
      </h3>
    </div>
    {#if framePreview}
      <span class="rounded-lg border border-cyan-400/25 bg-cyan-500/10 px-2.5 py-1 font-mono text-[11px] text-cyan-200">
        ~{Math.max(1, Math.round(roi.width * framePreview.width))} × {Math.max(1, Math.round(roi.height * framePreview.height))} px
      </span>
    {/if}
  </div>

  {#if !path}
    <div class="relative flex min-h-0 flex-1 items-center justify-center rounded-xl border border-white/10 bg-black/30">
      <EmptyStatusLabel message={t("media.noMediaLoaded")} />
    </div>
  {:else if !isVideoMedia}
    <div class="flex min-h-[220px] flex-1 items-center justify-center rounded-xl border border-amber-400/20 bg-amber-500/5 p-6 text-center text-sm text-amber-200">
      {t("extract.hardcodedVideoRequired")}
    </div>
  {:else}
    <div class="flex flex-wrap items-center justify-between gap-3 shrink-0">
      <div class="flex flex-wrap items-center gap-2">
        <button type="button" class="inline-flex items-center gap-1.5 rounded-lg border border-sky-400/30 bg-sky-500/15 px-3 py-1.5 text-xs font-semibold text-sky-200 transition-colors hover:bg-sky-500/25 cursor-pointer" onclick={() => setRoiPreset("bottom")}>
          <svg aria-hidden="true" class="h-3.5 w-3.5" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2"><rect x="3" y="4" width="18" height="16" rx="2"/><path d="M7 16h10"/></svg>
          {t("extract.hardcodedPresetBottom")}
        </button>
        <button type="button" class="inline-flex items-center gap-1.5 rounded-lg border border-violet-400/30 bg-violet-500/15 px-3 py-1.5 text-xs font-semibold text-violet-200 transition-colors hover:bg-violet-500/25 cursor-pointer" onclick={() => setRoiPreset("top")}>
          <svg aria-hidden="true" class="h-3.5 w-3.5" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2"><rect x="3" y="4" width="18" height="16" rx="2"/><path d="M7 8h10"/></svg>
          {t("extract.hardcodedPresetTop")}
        </button>
        <button type="button" class="inline-flex items-center gap-1.5 rounded-lg border border-amber-400/30 bg-amber-500/15 px-3 py-1.5 text-xs font-semibold text-amber-200 transition-colors hover:bg-amber-500/25 cursor-pointer" onclick={() => setRoiPreset("full")}>
          <svg aria-hidden="true" class="h-3.5 w-3.5" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2"><path d="M4 9V4h5M20 9V4h-5M4 15v5h5M20 15v5h-5"/></svg>
          {t("extract.hardcodedPresetFull")}
        </button>
        <button type="button" class="inline-flex items-center gap-1.5 rounded-lg border border-cyan-400/30 bg-cyan-500/15 px-3 py-1.5 text-xs font-semibold text-cyan-200 transition-colors hover:bg-cyan-500/25 cursor-pointer" onclick={centerRoiHorizontally}>
          <svg aria-hidden="true" class="h-3.5 w-3.5" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2"><path d="M12 3v18M5 8l4 4-4 4M19 8l-4 4 4 4"/></svg>
          {t("extract.hardcodedCenter")}
        </button>
      </div>
      <div class="flex flex-wrap items-center gap-3">
        <div class="flex items-center gap-2 text-xs text-gray-400 font-medium">
          <span>{t("extract.hardcodedLanguage")}</span>
          <div class="w-44 compact-select">
            <SearchableSelect
              options={hardcodedLanguageOptions}
              value={hardcodedLanguage}
              onchange={(val) => { hardcodedLanguage = val; }}
              compact={true}
              portal={true}
              ariaLabel={t("extract.hardcodedLanguage")}
              noResultsText={t("common.noResults")}
            />
          </div>
        </div>
        <div class="flex items-center gap-2 text-xs text-gray-400 font-medium">
          <span>{t("extract.hardcodedFps")}</span>
          <div class="w-28 compact-select">
            <SearchableSelect
              options={FPS_OPTIONS}
              value={String(sampleFps)}
              onchange={(val) => { sampleFps = Number(val); }}
              compact={true}
              portal={true}
              searchable={false}
              ariaLabel={t("extract.hardcodedFps")}
            />
          </div>
        </div>
      </div>
    </div>

    <div class="min-h-0 flex-1 overflow-y-auto pe-1 custom-scrollbar">
      <div class="mx-auto flex w-full max-w-4xl flex-col gap-3">
        <div
          data-testid="video-preview-stage"
          class="relative w-full max-w-[770px] aspect-[21/9] mx-auto rounded-xl border border-white/15 bg-black flex items-center justify-center overflow-hidden"
        >
          <!-- svelte-ignore a11y_no_static_element_interactions -->
          <div
            bind:this={roiContainerEl}
            data-testid="roi-frame-stage"
            class="relative select-none touch-none cursor-crosshair overflow-hidden"
            style:width={`${stageDimensions.widthPct.toFixed(4)}%`}
            style:height={`${stageDimensions.heightPct.toFixed(4)}%`}
            onpointerdown={handleRoiPointerDown}
          >
            {#if framePreview?.data_url}
              <img
                src={framePreview.data_url}
                alt={t("extract.hardcodedTitle")}
                class="block h-full w-full pointer-events-none select-none"
                draggable="false"
              />
            {:else}
              <div class="relative flex h-full w-full items-center justify-center text-xs text-gray-400">
                {#if loadingFrame}
                  <LoadingSpinner />
                {:else}
                  <EmptyStatusLabel message={t("media.noMediaLoaded")} />
                {/if}
              </div>
            {/if}
            <div
              data-testid="roi-overlay"
              class="pointer-events-none absolute border-2 border-cyan-400 bg-cyan-400/15 shadow-[0_0_0_9999px_rgba(0,0,0,0.45)]"
              style:left={`${(roi.x * 100).toFixed(2)}%`}
              style:top={`${(roi.y * 100).toFixed(2)}%`}
              style:width={`${(roi.width * 100).toFixed(2)}%`}
              style:height={`${(roi.height * 100).toFixed(2)}%`}
            >
              {#each ROI_HANDLES as item (item.handle)}
                <button
                  type="button"
                  aria-label={`${t("extract.hardcodedTitle")} (${item.handle.toUpperCase()})`}
                  class="pointer-events-auto absolute border-gray-950 bg-cyan-300 {item.className}"
                  onpointerdown={(e) => handleRoiResizeDown(e, item.handle)}
                ></button>
              {/each}
            </div>
          </div>
        </div>

        <div class="flex items-center gap-4">
          <span dir="ltr" class="w-16 font-mono text-sm text-gray-400">{formatTimestamp(frameTimeMs ?? framePreview?.time_ms ?? 0)}</span>
          <input
            type="range"
            aria-label={t("extract.hardcodedPreviewFrame")}
            min="0"
            max={framePreview?.duration_ms || 100}
            step="500"
            disabled={loadingFrame || !framePreview || framePreview.duration_ms <= 0}
            value={frameTimeMs ?? framePreview?.time_ms ?? 0}
            oninput={(e) => { frameTimeMs = Number(e.currentTarget.value); }}
            onchange={() => void onLoadPreviewFrame(frameTimeMs)}
            class="slider-playback flex-1 cursor-pointer disabled:cursor-not-allowed"
            style:--slider-progress={`${previewProgressPct.toFixed(2)}%`}
          />
          <span dir="ltr" class="w-16 font-mono text-sm text-gray-400 text-end">{formatTimestamp(framePreview?.duration_ms ?? 0)}</span>
        </div>

        <div class="flex flex-wrap items-center justify-center gap-2.5">
          <div class="flex items-center gap-1 rounded-xl bg-white/5 px-2 py-1.5">
            <button type="button" disabled={loadingFrame || !framePreview} onclick={() => onSeekPreviewFrame(-30000)} title="-30s" class="w-11 h-8 flex items-center justify-center bg-white/10 hover:bg-white/20 rounded-lg text-[11px] font-medium transition-colors disabled:opacity-40 disabled:cursor-not-allowed cursor-pointer">−30s</button>
            <button type="button" disabled={loadingFrame || !framePreview} onclick={() => onSeekPreviewFrame(-5000)} title="-5s" class="w-11 h-8 flex items-center justify-center bg-white/10 hover:bg-white/20 rounded-lg text-[11px] font-medium transition-colors disabled:opacity-40 disabled:cursor-not-allowed cursor-pointer">−5s</button>
            <button type="button" disabled={loadingFrame || !framePreview} onclick={() => onSeekPreviewFrame(-1000)} title="-1s" class="w-10 h-8 flex items-center justify-center bg-white/10 hover:bg-white/20 rounded-lg text-[11px] font-medium transition-colors disabled:opacity-40 disabled:cursor-not-allowed cursor-pointer">−1s</button>
          </div>
          <button
            type="button"
            disabled={loadingFrame || !path}
            onclick={() => void onLoadPreviewFrame(frameTimeMs ?? framePreview?.time_ms ?? null)}
            title={t("extract.hardcodedPreviewFrame")}
            aria-label={t("extract.hardcodedPreviewFrame")}
            class="w-10 h-10 flex items-center justify-center rounded-full bg-white/10 hover:bg-white/20 transition-colors disabled:opacity-40 disabled:cursor-not-allowed cursor-pointer"
          >
            <svg aria-hidden="true" class="w-5 h-5 text-cyan-400 {loadingFrame ? 'animate-spin' : ''}" fill="none" stroke="currentColor" viewBox="0 0 24 24">
              <path stroke-linecap="round" stroke-linejoin="round" stroke-width="2" d="M4 4v5h.582m15.356 2A8.001 8.001 0 004.582 9m0 0H9m11 11v-5h-.581m0 0a8.003 8.003 0 01-15.357-2m15.357 2H15" />
            </svg>
          </button>
          <div class="flex items-center gap-1 rounded-xl bg-white/5 px-2 py-1.5">
            <button type="button" disabled={loadingFrame || !framePreview} onclick={() => onSeekPreviewFrame(1000)} title="+1s" class="w-10 h-8 flex items-center justify-center bg-white/10 hover:bg-white/20 rounded-lg text-[11px] font-medium transition-colors disabled:opacity-40 disabled:cursor-not-allowed cursor-pointer">+1s</button>
            <button type="button" disabled={loadingFrame || !framePreview} onclick={() => onSeekPreviewFrame(5000)} title="+5s" class="w-11 h-8 flex items-center justify-center bg-white/10 hover:bg-white/20 rounded-lg text-[11px] font-medium transition-colors disabled:opacity-40 disabled:cursor-not-allowed cursor-pointer">+5s</button>
            <button type="button" disabled={loadingFrame || !framePreview} onclick={() => onSeekPreviewFrame(30000)} title="+30s" class="w-11 h-8 flex items-center justify-center bg-white/10 hover:bg-white/20 rounded-lg text-[11px] font-medium transition-colors disabled:opacity-40 disabled:cursor-not-allowed cursor-pointer">+30s</button>
          </div>
        </div>

        <div class="flex justify-center">
          <div
            class="dimensions-row flex flex-wrap items-end justify-center gap-2 rounded-xl border border-white/10 bg-white/[0.03] px-3 py-2"
            class:dimensions-linked={lockedRoiRatio !== null}
            title={t("extract.hardcodedAreaHint")}
          >
            <label class="flex flex-col gap-1 text-[11px] text-gray-400 font-medium w-24">
              <span>X (%)</span>
              <input use:numberControl type="number" min="0" max="98" step="1" aria-label="X (%)" value={Math.round(roi.x * 100)} oninput={(e) => updateRoiPercent("x", Number(e.currentTarget.value))} class="input-modern w-full text-xs" />
            </label>
            <label class="flex flex-col gap-1 text-[11px] text-gray-400 font-medium w-24">
              <span>Y (%)</span>
              <input use:numberControl type="number" min="0" max="98" step="1" aria-label="Y (%)" value={Math.round(roi.y * 100)} oninput={(e) => updateRoiPercent("y", Number(e.currentTarget.value))} class="input-modern w-full text-xs" />
            </label>
            <label class="flex flex-col gap-1 text-[11px] text-gray-400 font-medium w-24">
              <span>W (%)</span>
              <input use:numberControl type="number" min="2" max="100" step="1" aria-label="W (%)" value={Math.round(roi.width * 100)} oninput={(e) => updateRoiPercent("width", Number(e.currentTarget.value))} class="input-modern w-full text-xs" />
            </label>
            <AspectRatioLock bind:ratio={lockedRoiRatio} width={Math.round(roi.width * 100)} height={Math.round(roi.height * 100)} />
            <label class="flex flex-col gap-1 text-[11px] text-gray-400 font-medium w-24">
              <span>H (%)</span>
              <input use:numberControl type="number" min="2" max="100" step="1" aria-label="H (%)" value={Math.round(roi.height * 100)} oninput={(e) => updateRoiPercent("height", Number(e.currentTarget.value))} class="input-modern w-full text-xs" />
            </label>
          </div>
        </div>
      </div>
    </div>
  {/if}
</div>

<style>
  .dimensions-row.dimensions-linked :global(.number-control > input) { border-color: var(--control-focus-border); }
</style>
