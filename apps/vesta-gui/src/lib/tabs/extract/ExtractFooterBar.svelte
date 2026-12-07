<script lang="ts">
  import FooterActions from "$lib/components/FooterActions.svelte";
  import SettingsJumpButton from "$lib/components/SettingsJumpButton.svelte";
  import { locale } from "$lib/i18n";

  let {
    extractMode,
    killSwitchActive,
    isOcring,
    busy,
    downloadingIndex,
    extractingHardcoded,
    ocrProgress,
    ocrCancelling,
    isVideoMedia,
    canOcr,
    tracksScanned,
    tracksCount,
    onSetExtractMode,
    onCancelOcr,
    onBlockedHardcoded,
    onPreviewHardcoded,
    onExtractHardcoded,
    onGoToSettings,
  }: {
    extractMode: "embedded" | "hardcoded";
    killSwitchActive: boolean;
    isOcring: boolean;
    busy: boolean;
    downloadingIndex: number | null;
    extractingHardcoded: boolean;
    ocrProgress: { percentage: number; current: number; total: number; message: string } | null;
    ocrCancelling: boolean;
    isVideoMedia: boolean;
    canOcr: boolean;
    tracksScanned: boolean;
    tracksCount: number;
    onSetExtractMode: (mode: "embedded" | "hardcoded") => void;
    onCancelOcr: () => void;
    onBlockedHardcoded: () => void;
    onPreviewHardcoded: () => void;
    onExtractHardcoded: () => void;
    onGoToSettings?: (section?: "overview" | "llm" | "whisper" | "itt" | "language" | "anki" | "shortcuts", highlightItemId?: string) => void;
  } = $props();

  let t = $derived($locale);
</script>

{#snippet centerModeSelect()}
  <div
    class="relative grid max-w-full grid-cols-2 rounded-xl border border-white/10 bg-white/[0.04] p-1 select-none"
    role="tablist"
    aria-label={t("nav.extract")}
  >
    <span
      aria-hidden="true"
      class="pointer-events-none absolute bottom-1 top-1 start-1 w-[calc(50%-4px)] rounded-lg border transition-transform duration-200 ease-out {extractMode === 'embedded' ? 'translate-x-0 border-teal-400/30 bg-teal-500/15' : 'translate-x-full rtl:-translate-x-full border-cyan-400/30 bg-cyan-500/15'}"
    ></span>
    <button
      type="button"
      role="tab"
      aria-selected={extractMode === "embedded"}
      onclick={() => onSetExtractMode("embedded")}
      class="relative z-10 inline-flex items-center justify-center gap-2 whitespace-nowrap px-4 py-1.5 text-xs font-semibold transition-colors cursor-pointer {extractMode === 'embedded' ? 'text-teal-100' : 'text-gray-400 hover:text-gray-200'}"
    >
      <svg aria-hidden="true" class="h-4 w-4 shrink-0" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2"><rect x="3" y="5" width="18" height="14" rx="2"/><path d="M7 13h4m3 0h3M7 16h10"/></svg>
      {t("extract.modeEmbedded")}
    </button>
    <button
      type="button"
      role="tab"
      aria-selected={extractMode === "hardcoded"}
      onclick={() => onSetExtractMode("hardcoded")}
      class="relative z-10 inline-flex items-center justify-center gap-2 whitespace-nowrap px-4 py-1.5 text-xs font-semibold transition-colors cursor-pointer {extractMode === 'hardcoded' ? 'text-cyan-100' : 'text-gray-400 hover:text-gray-200'}"
    >
      <svg aria-hidden="true" class="h-4 w-4 shrink-0" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2"><path d="M4 8V5a1 1 0 011-1h3M16 4h3a1 1 0 011 1v3M4 16v3a1 1 0 001 1h3m9 0h3a1 1 0 001-1v-3"/><path d="M8 14h8M9 10h6"/></svg>
      {t("extract.modeHardcoded")}
    </button>
  </div>
{/snippet}

<FooterActions center={killSwitchActive ? undefined : centerModeSelect}>
  {#snippet right()}
    {#if (downloadingIndex !== null || extractingHardcoded) && (ocrProgress || ocrCancelling || isOcring)}
      <div class="flex items-center gap-3">
        {#if ocrProgress && ocrProgress.total > 0}
          <span class="text-xs font-medium text-cyan-200">{t("extract.ocrInProgress", { current: ocrProgress.current, total: ocrProgress.total })}</span>
        {:else}
          <span class="text-xs font-medium text-cyan-200">{t("extract.working")}</span>
        {/if}
        <button
          type="button"
          class="inline-flex items-center gap-1.5 rounded-xl border border-red-400/35 bg-red-500/20 px-4 py-2.5 text-xs font-semibold text-red-200 transition-colors hover:bg-red-500/30 disabled:cursor-not-allowed disabled:opacity-50 cursor-pointer"
          disabled={ocrCancelling}
          onclick={onCancelOcr}
        >
          <svg aria-hidden="true" class="h-4 w-4" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2"><rect x="6" y="6" width="12" height="12" rx="1.5" /></svg>
          {ocrCancelling ? t("refine.btn.stopping") : t("extract.ocrCancel")}
        </button>
      </div>
    {:else if extractMode === "hardcoded"}
      {@const hardcodedBlocked = !busy && !extractingHardcoded && downloadingIndex === null && !killSwitchActive && (!isVideoMedia || !canOcr)}
      <div class="flex flex-wrap items-center gap-2.5">
        <!-- svelte-ignore a11y_no_static_element_interactions -->
        <!-- svelte-ignore a11y_click_events_have_key_events -->
        <div
          class={hardcodedBlocked ? "cursor-help" : ""}
          onclick={() => {
            if (hardcodedBlocked) onBlockedHardcoded();
          }}
        >
          <button
            type="button"
            title={t("extract.hardcodedDesc")}
            class="inline-flex items-center gap-2 rounded-xl border border-indigo-400/25 bg-indigo-500/20 hover:bg-indigo-500/30 disabled:bg-indigo-500/10 disabled:border-white/10 px-4 py-2.5 text-xs font-semibold text-indigo-100 transition-colors disabled:cursor-not-allowed disabled:opacity-50 {hardcodedBlocked ? 'pointer-events-none saturate-75' : 'cursor-pointer'}"
            disabled={busy || extractingHardcoded || downloadingIndex !== null || !isVideoMedia || !canOcr || isOcring}
            onclick={onPreviewHardcoded}
          >
            <svg aria-hidden="true" class="h-4 w-4" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2"><path d="M2 12s3.5-6 10-6 10 6 10 6-3.5 6-10 6-10-6-10-6Z"/><circle cx="12" cy="12" r="2.5"/></svg>
            {t("extract.hardcodedPreviewOcr")}
          </button>
        </div>
        <!-- svelte-ignore a11y_no_static_element_interactions -->
        <!-- svelte-ignore a11y_click_events_have_key_events -->
        <div
          class={hardcodedBlocked ? "cursor-help" : ""}
          onclick={() => {
            if (hardcodedBlocked) onBlockedHardcoded();
          }}
        >
          <button
            type="button"
            title={t("extract.hardcodedDesc")}
            class="inline-flex items-center gap-2 rounded-xl border border-teal-500/30 bg-teal-600 hover:bg-teal-500 disabled:bg-teal-600/35 disabled:border-white/10 px-4 py-2.5 text-xs font-semibold text-white transition-colors shadow-lg shadow-teal-950/30 disabled:shadow-none disabled:cursor-not-allowed disabled:opacity-50 {hardcodedBlocked ? 'pointer-events-none saturate-75' : 'cursor-pointer'}"
            disabled={busy || extractingHardcoded || downloadingIndex !== null || !isVideoMedia || !canOcr || isOcring}
            onclick={onExtractHardcoded}
          >
            <svg aria-hidden="true" class="h-4 w-4" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2"><path d="M12 4v12m0 0-4-4m4 4 4-4M4 17v2a1 1 0 001 1h14a1 1 0 001-1v-2"/></svg>
            {t("extract.hardcodedSave")}
          </button>
        </div>
      </div>
    {:else}
      <div class="flex items-center gap-3">
        {#if !canOcr && onGoToSettings}
          <SettingsJumpButton label={t("settings.section.itt")} section="itt" onjump={onGoToSettings} variant="amber" />
        {/if}
        {#if !killSwitchActive && tracksScanned && tracksCount === 0 && isVideoMedia}
          <button
            type="button"
            onclick={() => onSetExtractMode("hardcoded")}
            class="inline-flex items-center gap-2 rounded-xl border border-cyan-400/25 bg-cyan-500/15 px-4 py-2.5 text-xs font-semibold text-cyan-200 transition-colors hover:bg-cyan-500/25 cursor-pointer"
          >
            <svg aria-hidden="true" class="h-4 w-4" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2"><path d="M4 8V5a1 1 0 011-1h3M16 4h3a1 1 0 011 1v3M4 16v3a1 1 0 001 1h3m9 0h3a1 1 0 001-1v-3"/><path d="M8 14h8M9 10h6"/></svg>
            {t("extract.modeHardcoded")}
          </button>
        {/if}
      </div>
    {/if}
  {/snippet}
</FooterActions>
