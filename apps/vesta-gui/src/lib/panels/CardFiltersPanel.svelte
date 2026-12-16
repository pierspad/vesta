<script lang="ts">
  import PluginSlot from "$lib/components/PluginSlot.svelte";
  import { numberControl } from "$lib/utils/numberControl";
  import { locale } from "$lib/i18n";
  import type { CardFilterSettings } from "$lib/types/flashcardFilterTypes";

  interface Props {
    filters: CardFilterSettings;
    active?: boolean;
    hasAnyFiles: boolean;
    hintLoadTargetFirst: string;
  }
  let { active = true, filters = $bindable(), hasAnyFiles, hintLoadTargetFirst }: Props = $props();

  let t = $derived($locale);
</script>

<div
  inert={!hasAnyFiles}
  title={!hasAnyFiles ? hintLoadTargetFirst : undefined}
  class="glass-card p-5 {!hasAnyFiles ? 'opacity-40' : ''}"
>
  <div class="flex flex-wrap items-center justify-between gap-2 mb-3">
    <h3
      class="text-lg font-semibold flex items-center gap-2 text-amber-400"
    >
      <svg class="w-5 h-5" fill="none" stroke="currentColor" viewBox="0 0 24 24">
        <path stroke-linecap="round" stroke-linejoin="round" stroke-width="2" d="M3 4a1 1 0 011-1h16a1 1 0 011 1v2a1 1 0 01-.293.707L13 13.414V19a1 1 0 01-.553.894l-4 2A1 1 0 017 21v-7.586L3.293 6.707A1 1 0 013 6V4z" />
      </svg>
      {t("flashcards.cardFilters")}
    </h3>
    <button
      onclick={() => {
        filters.enabled = !filters.enabled;
      }}
      class="w-10 h-6 rounded-full transition-colors duration-200 relative cursor-pointer disabled:cursor-not-allowed
        {filters.enabled ? 'bg-amber-500' : 'bg-white/10'}"
      aria-label={t("flashcards.cardFilters")}
      aria-expanded={filters.enabled}
    >
      <div
        class="absolute w-4 h-4 bg-white rounded-full top-1 shadow-md transition-all duration-200
        {filters.enabled ? 'start-5' : 'start-1'}"
      ></div>
    </button>
  </div>

  <!-- Preserve selection and widget inputs across master toggles. -->
  <div hidden={!filters.enabled}>
    <PluginSlot point="flashcards.filter" active={active && filters.enabled} bind:requests={filters.pluginFilters} />
  </div>
  {#if filters.enabled}
  <div class="space-y-3">
    <!-- Length Filter -->
    <div class="space-y-2">
      <span class="flex items-center gap-1.5 text-xs font-semibold text-gray-400 uppercase tracking-wider">
        <svg class="w-3.5 h-3.5 text-white shrink-0" fill="none" stroke="currentColor" viewBox="0 0 24 24">
          <path stroke-linecap="round" stroke-linejoin="round" stroke-width="2" d="M4 6h16M4 12h10M4 18h16" />
        </svg>
        <span>{t("flashcards.filterLength")}</span>
      </span>
      <div class="panel-fields grid gap-3">
        <div class="space-y-1">
          <div class="flex items-center justify-between">
            <span class="flex items-center gap-1 text-xs text-gray-400">
              <svg class="w-3 h-3 text-gray-400 shrink-0" fill="none" stroke="currentColor" viewBox="0 0 24 24">
                <path stroke-linecap="round" stroke-linejoin="round" stroke-width="2" d="M17 13l-5 5m0 0l-5-5m5 5V6" />
              </svg>
              <span>{t("flashcards.filterMinChars")}</span>
            </span>
            <button
              onclick={() => { filters.minCharsEnabled = !filters.minCharsEnabled; }}
              aria-pressed={!!filters.minCharsEnabled}
              class="w-10 h-6 rounded-full transition-colors duration-200 relative cursor-pointer disabled:cursor-not-allowed
                {filters.minCharsEnabled ? 'bg-amber-500' : 'bg-white/10'}"
              aria-label={t("flashcards.filterMinChars")}
            >
              <div class="absolute w-4 h-4 bg-white rounded-full top-1 shadow-md transition-all duration-200
                {filters.minCharsEnabled ? 'start-5' : 'start-1'}"></div>
            </button>
          </div>
          <div class="space-y-1.5">
            <div class="flex items-center gap-1">
              <input use:numberControl
                type="number" min="1"
                bind:value={filters.minChars}
                disabled={!filters.minCharsEnabled}
                class="input-modern w-full text-xs {!filters.minCharsEnabled ? 'opacity-40 cursor-not-allowed' : ''}"
                placeholder="8"
              />
              <span class="text-xs text-gray-500 shrink-0">{t("common.characterUnit")}</span>
            </div>
            <input
              type="range" min="1" max="100" step="1"
              bind:value={filters.minChars}
              disabled={!filters.minCharsEnabled}
              class="slider-minimal w-full mt-1.5 transition-opacity duration-200 {!filters.minCharsEnabled ? 'opacity-40 cursor-not-allowed' : ''}"
            />
          </div>
        </div>
        <div class="space-y-1">
          <div class="flex items-center justify-between">
            <span class="flex items-center gap-1 text-xs text-gray-400">
              <svg class="w-3 h-3 text-gray-400 shrink-0" fill="none" stroke="currentColor" viewBox="0 0 24 24">
                <path stroke-linecap="round" stroke-linejoin="round" stroke-width="2" d="M7 11l5-5m0 0l5 5m-5-5v12" />
              </svg>
              <span>{t("flashcards.filterMaxChars")}</span>
            </span>
            <button
              onclick={() => { filters.maxCharsEnabled = !filters.maxCharsEnabled; }}
              aria-pressed={!!filters.maxCharsEnabled}
              class="w-10 h-6 rounded-full transition-colors duration-200 relative cursor-pointer disabled:cursor-not-allowed
                {filters.maxCharsEnabled ? 'bg-amber-500' : 'bg-white/10'}"
              aria-label={t("flashcards.filterMaxChars")}
            >
              <div class="absolute w-4 h-4 bg-white rounded-full top-1 shadow-md transition-all duration-200
                {filters.maxCharsEnabled ? 'start-5' : 'start-1'}"></div>
            </button>
          </div>
          <div class="space-y-1.5">
            <div class="flex items-center gap-1">
              <input use:numberControl
                type="number" min="1"
                bind:value={filters.maxChars}
                disabled={!filters.maxCharsEnabled}
                class="input-modern w-full text-xs {!filters.maxCharsEnabled ? 'opacity-40 cursor-not-allowed' : ''}"
                placeholder="120"
              />
              <span class="text-xs text-gray-500 shrink-0">{t("common.characterUnit")}</span>
            </div>
            <input
              type="range" min="1" max="500" step="1"
              bind:value={filters.maxChars}
              disabled={!filters.maxCharsEnabled}
              class="slider-minimal w-full mt-1.5 transition-opacity duration-200 {!filters.maxCharsEnabled ? 'opacity-40 cursor-not-allowed' : ''}"
            />
          </div>
        </div>
      </div>
    </div>

    <!-- Duration Filter -->
    <div class="space-y-2">
      <span class="flex items-center gap-1.5 text-xs font-semibold text-gray-400 uppercase tracking-wider">
        <svg class="w-3.5 h-3.5 text-white shrink-0" fill="none" stroke="currentColor" viewBox="0 0 24 24">
          <path stroke-linecap="round" stroke-linejoin="round" stroke-width="2" d="M12 8v4l3 3m6-3a9 9 0 11-18 0 9 9 0 0118 0z" />
        </svg>
        <span>{t("flashcards.filterDuration")}</span>
      </span>
      <div class="panel-fields grid gap-3">
        <div class="space-y-1">
          <div class="flex items-center justify-between">
            <span class="flex items-center gap-1 text-xs text-gray-400">
              <svg class="w-3 h-3 text-gray-400 shrink-0" fill="none" stroke="currentColor" viewBox="0 0 24 24">
                <path stroke-linecap="round" stroke-linejoin="round" stroke-width="2" d="M17 13l-5 5m0 0l-5-5m5 5V6" />
              </svg>
              <span>{t("flashcards.filterMinDuration")}</span>
            </span>
            <button
              onclick={() => { filters.minDurationEnabled = !filters.minDurationEnabled; }}
              aria-pressed={!!filters.minDurationEnabled}
              class="w-10 h-6 rounded-full transition-colors duration-200 relative cursor-pointer disabled:cursor-not-allowed
                {filters.minDurationEnabled ? 'bg-amber-500' : 'bg-white/10'}"
              aria-label={t("flashcards.filterMinDuration")}
            >
              <div class="absolute w-4 h-4 bg-white rounded-full top-1 shadow-md transition-all duration-200
                {filters.minDurationEnabled ? 'start-5' : 'start-1'}"></div>
            </button>
          </div>
          <div class="space-y-1.5">
            <div class="flex items-center gap-1">
              <input use:numberControl
                type="number" min="0" step="100"
                bind:value={filters.minDurationMs}
                disabled={!filters.minDurationEnabled}
                class="input-modern w-full text-xs {!filters.minDurationEnabled ? 'opacity-40 cursor-not-allowed' : ''}"
                placeholder="500"
              />
              <span class="text-xs text-gray-500 shrink-0">ms</span>
            </div>
            <input
              type="range" min="0" max="5000" step="100"
              bind:value={filters.minDurationMs}
              disabled={!filters.minDurationEnabled}
              class="slider-minimal w-full mt-1.5 transition-opacity duration-200 {!filters.minDurationEnabled ? 'opacity-40 cursor-not-allowed' : ''}"
            />
          </div>
        </div>
        <div class="space-y-1">
          <div class="flex items-center justify-between">
            <span class="flex items-center gap-1 text-xs text-gray-400">
              <svg class="w-3 h-3 text-gray-400 shrink-0" fill="none" stroke="currentColor" viewBox="0 0 24 24">
                <path stroke-linecap="round" stroke-linejoin="round" stroke-width="2" d="M7 11l5-5m0 0l5 5m-5-5v12" />
              </svg>
              <span>{t("flashcards.filterMaxDuration")}</span>
            </span>
            <button
              onclick={() => { filters.maxDurationEnabled = !filters.maxDurationEnabled; }}
              aria-pressed={!!filters.maxDurationEnabled}
              class="w-10 h-6 rounded-full transition-colors duration-200 relative cursor-pointer disabled:cursor-not-allowed
                {filters.maxDurationEnabled ? 'bg-amber-500' : 'bg-white/10'}"
              aria-label={t("flashcards.filterMaxDuration")}
            >
              <div class="absolute w-4 h-4 bg-white rounded-full top-1 shadow-md transition-all duration-200
                {filters.maxDurationEnabled ? 'start-5' : 'start-1'}"></div>
            </button>
          </div>
          <div class="space-y-1.5">
            <div class="flex items-center gap-1">
              <input use:numberControl
                type="number" min="0" step="100"
                bind:value={filters.maxDurationMs}
                disabled={!filters.maxDurationEnabled}
                class="input-modern w-full text-xs {!filters.maxDurationEnabled ? 'opacity-40 cursor-not-allowed' : ''}"
                placeholder="8000"
              />
              <span class="text-xs text-gray-500 shrink-0">ms</span>
            </div>
            <input
              type="range" min="0" max="30000" step="500"
              bind:value={filters.maxDurationMs}
              disabled={!filters.maxDurationEnabled}
              class="slider-minimal w-full mt-1.5 transition-opacity duration-200 {!filters.maxDurationEnabled ? 'opacity-40 cursor-not-allowed' : ''}"
            />
          </div>
        </div>
      </div>
    </div>

    <!-- Sentence Combining -->
    <div class="mt-4 pt-4 border-t border-gray-800/50">
      <div class="flex flex-wrap items-center justify-between gap-2 mb-3">
        <span class="flex items-center gap-1.5 text-xs font-semibold text-gray-400 uppercase tracking-wider">
          <svg class="w-3.5 h-3.5 text-white shrink-0" fill="none" stroke="currentColor" viewBox="0 0 24 24">
            <path stroke-linecap="round" stroke-linejoin="round" stroke-width="2" d="M8 7h12m0 0l-4-4m4 4l-4 4m0 6H4m0 0l4 4m-4-4l4-4" />
          </svg>
          <span>{t("flashcards.combineSentences")}</span>
        </span>
        <button
          onclick={() => (filters.combineSentences = !filters.combineSentences)}
          aria-pressed={!!filters.combineSentences}
          class="w-10 h-6 rounded-full transition-colors duration-200 relative cursor-pointer disabled:cursor-not-allowed shrink-0 ml-3
            {filters.combineSentences ? 'bg-amber-500' : 'bg-white/10'}"
          aria-label={t("flashcards.combineSentences")}
        >
          <div class="absolute w-4 h-4 bg-white rounded-full top-1 shadow-md transition-all duration-200
            {filters.combineSentences ? 'start-5' : 'start-1'}"></div>
        </button>
      </div>
      <div class="transition-opacity duration-200 {!filters.combineSentences ? 'opacity-40' : ''}">
        <span class="flex items-center gap-1.5 text-xs text-gray-400 mb-1 font-medium">
          <svg class="w-3.5 h-3.5 text-gray-300 shrink-0" fill="none" stroke="currentColor" viewBox="0 0 24 24">
            <path stroke-linecap="round" stroke-linejoin="round" stroke-width="2" d="M7 8h10M7 12h4m1 8l-4-4H5a2 2 0 01-2-2V6a2 2 0 012-2h14a2 2 0 012 2v8a2 2 0 01-2 2h-3l-4 4z" />
          </svg>
          <span>{t("flashcards.continuationChars")}</span>
        </span>
        <input
          type="text"
          bind:value={filters.continuationChars}
          disabled={!filters.combineSentences}
          class="input-modern w-full text-xs font-mono {!filters.combineSentences ? 'cursor-not-allowed' : ''}"
          placeholder=",、→"
        />
      </div>
    </div>
  </div>
  {/if}
</div>

<style>
  .panel-fields { grid-template-columns: repeat(auto-fit, minmax(min(100%, 9rem), 1fr)); }
  .panel-fields > :global(*) { min-width: 0; }
  .panel-fields > :global(.col-span-2) { grid-column: 1 / -1; }
  input { min-width: 0; }
</style>
