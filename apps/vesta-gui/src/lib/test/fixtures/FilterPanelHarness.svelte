<script lang="ts">
  import CardFiltersPanel from "$lib/panels/CardFiltersPanel.svelte";
  import type { CardFilterSettings } from "$lib/types/flashcardFilterTypes";
  let filters = $state<CardFilterSettings>({ enabled: true, minChars: 1, maxChars: 120, minCharsEnabled: false,
      maxCharsEnabled: false, minDurationMs: 0, maxDurationMs: 5000,
      minDurationEnabled: false, maxDurationEnabled: false,
      combineSentences: false, continuationChars: "..." });
</script>
<CardFiltersPanel bind:filters active hasAnyFiles hintLoadTargetFirst="" />
