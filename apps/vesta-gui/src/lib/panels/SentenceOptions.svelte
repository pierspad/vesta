<script lang="ts">
  import ToggleRow from "$lib/components/ToggleRow.svelte";
  import { locale } from "$lib/i18n";
  import { ankiStore } from "$lib/stores/ankiStore.svelte";
  import { snackbar } from "$lib/stores/snackbarStore.svelte";
  import type { CardFilterSettings } from "$lib/types/flashcardFilterTypes";

  let { hasAnyFiles, filters = $bindable() }: {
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

<div class="glass-card p-5 space-y-2">
  <div class="space-y-3">
    <ToggleRow label={t("flashcards.skipDuplicates")} accent="amber" wrapLabel
      checked={!!filters.excludeDuplicates} onchange={(value) => { filters.excludeDuplicates = value; }} />
    <div title={t(offline ? "flashcards.ankiRequired" : "flashcards.ankiMatchHint")}>
      <ToggleRow label={t("flashcards.skipAnki")} accent="amber" wrapLabel
        disabled={offline} checked={!offline && !!filters.excludeInAnki} onchange={(value) => { filters.excludeInAnki = value; }} />
    </div>
  </div>
  {#if (offline || (filters.excludeInAnki && hasAnyFiles)) && ankiStore.status !== "online"}
    <div role="status" class="flex flex-wrap items-center gap-2 text-xs text-gray-400">
      {#if offline}
        <span>{t("flashcards.ankiRequired")}</span>
        <button type="button" class="underline" onclick={retry}>{t("common.retry")}</button>
      {:else}
        {t("settings.providerStatus.checking")}
      {/if}
    </div>
  {/if}
</div>
