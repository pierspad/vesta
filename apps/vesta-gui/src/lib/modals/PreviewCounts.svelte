<script lang="ts">
  import { onDestroy } from "svelte";
  import { locale } from "$lib/i18n";
  import { previewStore, type PreviewLine } from "$lib/stores/previewStore.svelte";
  import { errorMessage } from "$lib/utils/errorMessage";

  let { files, loadFile, close }: {
    files: number;
    loadFile?: (index: number) => Promise<PreviewLine[]>;
    close: () => void;
  } = $props();

  const t = $derived($locale);
  const labels = $derived(new Map([
    ["min_chars", t("flashcards.filterLength") + " · " + t("flashcards.filterMinChars")],
    ["max_chars", t("flashcards.filterLength") + " · " + t("flashcards.filterMaxChars")],
    ["min_duration", t("flashcards.filterDuration") + " · " + t("flashcards.filterMinDuration")],
    ["max_duration", t("flashcards.filterDuration") + " · " + t("flashcards.filterMaxDuration")],
    ["duplicate", t("flashcards.duplicates")],
    ["anki", t("flashcards.skipAnki")],
    ["manual", t("refine.mode.manual")],
  ]));

  function emptyCounts() {
    return { cards: 0, excluded: 0, rules: new Map<string, number>() };
  }

  function addRows(counts: ReturnType<typeof emptyCounts>, rows: PreviewLine[]) {
    for (const row of rows) {
      if (row.active) {
        counts.cards++;
        continue;
      }
      counts.excluded++;
      const reason = row.excluded_by;
      const key = typeof reason === "object" && reason ? reason.plugin : reason ?? "manual";
      counts.rules.set(key, (counts.rules.get(key) ?? 0) + 1);
    }
    return counts;
  }

  let otherFiles = $state.raw<ReturnType<typeof emptyCounts> | null>(null);
  const counts = $derived.by(() => {
    const total = otherFiles ? { ...otherFiles, rules: new Map(otherFiles.rules) } : emptyCounts();
    return addRows(total, previewStore.lines);
  });
  const filename = $derived(previewStore.previewedSubsPath?.split(/[\\/]/).pop());
  let progress = $state(0);
  let failure = $state("");
  let disposed = false;
  onDestroy(() => { disposed = true; });

  async function countAll() {
    if (!loadFile || progress) return;
    failure = "";
    const extra = emptyCounts();
    try {
      for (let i = 1; i < files; i++) {
        progress = i + 1;
        const rows = await loadFile(i);
        if (disposed) return;
        addRows(extra, rows);
      }
      otherFiles = extra;
    } catch (error) {
      failure = errorMessage(error);
    } finally {
      progress = 0;
    }
  }
</script>

<div class="flex flex-wrap items-start gap-x-4 gap-y-1 px-4 py-2 text-xs text-gray-300 border-b border-gray-800 tabular-nums">
  {#if files > 1}
    <span class="max-w-48 truncate text-gray-400" title={filename}>{otherFiles ? t("flashcards.subtitleFiles") + " · " + files : filename}</span>
  {/if}
  <span aria-live="polite" class="font-semibold text-emerald-400">{t("flashcards.cardCount")} {counts.cards}</span>
  {#if counts.excluded}
    <details>
      <summary class="cursor-pointer hover:text-white">{t("flashcards.excluded")} {counts.excluded}</summary>
      <dl class="mt-2 max-h-28 overflow-auto space-y-1">
        {#each [...counts.rules] as [rule, count]}
          <div class="flex justify-between gap-4"><dt>{labels.get(rule) ?? rule}</dt><dd>{count}</dd></div>
        {/each}
      </dl>
    </details>
  {:else}
    <span>{t("flashcards.excluded")} 0</span>
  {/if}
  {#if !counts.cards}
    <button class="text-amber-300 hover:underline cursor-pointer" onclick={close}>{t("flashcards.reviewFilters")}</button>
  {/if}
  {#if files > 1 && loadFile && !otherFiles}
    <button class="ms-auto text-cyan-300 hover:underline cursor-pointer disabled:opacity-60" disabled={!!progress} onclick={countAll}>
      {progress ? progress + " / " + files : failure ? t("common.retry") : t("flashcards.countAll")}
    </button>
  {/if}
  {#if failure}<span role="alert" class="w-full text-red-300 break-words">{failure}</span>{/if}
</div>
