<script lang="ts">
  import ToggleRow from "$lib/components/ToggleRow.svelte";
  import { locale } from "$lib/i18n";
  import { ankiStore } from "$lib/stores/ankiStore.svelte";
  import { snackbar } from "$lib/stores/snackbarStore.svelte";
  import type { CardFilterSettings } from "$lib/types/flashcardFilterTypes";

  let { multiple, hasAnyFiles, filters = $bindable() }: {
    multiple: boolean;
    hasAnyFiles: boolean;
    filters: CardFilterSettings;
  } = $props();

  const t = $derived($locale);
  const offline = $derived(ankiStore.status === "offline");

  async function retry() {
    if (await ankiStore.checkConnection()) {
      snackbar.show(t("experimental.anki.online", { version: ankiStore.version ?? "?" }), "success");
    } else {
      snackbar.show(t("flashcards.ankiRequired"), "warning");
    }
  }
</script>

<div class="glass-card p-5 space-y-3 {hasAnyFiles ? '' : 'opacity-40'}"
  inert={!hasAnyFiles} title={hasAnyFiles ? undefined : t("flashcards.hintLoadTargetFirst")}>
  <h3 class="flex items-center gap-2 text-lg font-semibold text-rose-400">
    <svg aria-hidden="true" class="h-5 w-5 shrink-0" fill="none" stroke="currentColor" stroke-width="2" viewBox="0 0 24 24">
      <rect x="8" y="8" width="13" height="13" rx="3" />
      <path stroke-linecap="round" stroke-linejoin="round" d="M5 16H4a2 2 0 0 1-2-2V4a2 2 0 0 1 2-2h10a2 2 0 0 1 2 2v1M12 14.5l2 2 3.5-4" />
    </svg>
    {t("flashcards.duplicates")}
  </h3>
  <div class="space-y-3">
    <ToggleRow label={t(multiple ? "flashcards.skipDuplicatesEach" : "flashcards.skipDuplicates")} accent="rose" wrapLabel
      disabled={!hasAnyFiles} checked={!!filters.excludeDuplicates} onchange={(value) => { filters.excludeDuplicates = value; }} />
    <div title={t(offline ? "flashcards.ankiRequired" : "flashcards.ankiMatchHint")}>
      <ToggleRow label={t("flashcards.skipAnki")} accent="rose" wrapLabel
        disabled={!hasAnyFiles || offline} checked={!offline && !!filters.excludeInAnki} onchange={(value) => { filters.excludeInAnki = value; }} />
    </div>
  </div>
  {#if hasAnyFiles && (offline || filters.excludeInAnki) && ankiStore.status !== "online"}
    <div role="status" class="space-y-2 rounded-lg border border-white/10 bg-black/10 p-3 text-xs text-gray-300">
      {#if offline}
        <div class="flex items-center justify-between gap-2">
          <span class="font-semibold text-amber-300">{t("flashcards.ankiOffline")}</span>
          <button type="button" class="btn-secondary inline-flex items-center gap-1.5 px-2 py-1 text-xs" onclick={retry}>
            <svg aria-hidden="true" class="h-3.5 w-3.5 shrink-0" fill="none" stroke="currentColor" stroke-width="2" viewBox="0 0 24 24">
              <path stroke-linecap="round" stroke-linejoin="round" d="M21 12a9 9 0 1 1-3-6.7L21 8m0-6v6h-6" />
            </svg>
            {t("common.retry")}
          </button>
        </div>
        <p class="leading-relaxed">{t("flashcards.ankiPaused")}</p>
      {:else}
        {t("settings.providerStatus.checking")}
      {/if}
    </div>
  {/if}
</div>
