<script lang="ts">
  import EmptyStatusLabel from "$lib/components/EmptyStatusLabel.svelte";
  import SubtitleTrackCard from "$lib/components/SubtitleTrackCard.svelte";
  import { SUBTITLE_PAGE_SIZE, type SubtitleLanguageGroup, type SubtitleTrack } from "$lib/utils/subtitleTracks";
  import { locale } from "$lib/i18n";

  let {
    path,
    busy,
    extractingHardcoded,
    tracksScanned,
    tracksCount,
    filteredCount,
    groupCount,
    pageCount,
    visible,
    downloaded,
    downloadingIndex,
    selections,
    canOcr,
    search = $bindable(),
    page = $bindable(),
    onSelectTrack,
    onDownload,
    onPreview,
    onOcrBlocked,
  }: {
    path: string;
    busy: boolean;
    extractingHardcoded: boolean;
    tracksScanned: boolean;
    tracksCount: number;
    filteredCount: number;
    groupCount: number;
    pageCount: number;
    visible: SubtitleLanguageGroup[];
    downloaded: number[];
    downloadingIndex: number | null;
    selections: Record<string, number>;
    canOcr: boolean;
    search: string;
    page: number;
    onSelectTrack: (groupKey: string, index: number) => void;
    onDownload: (track: SubtitleTrack) => void;
    onPreview: (track: SubtitleTrack) => void;
    onOcrBlocked: () => void;
  } = $props();

  let t = $derived($locale);
</script>

<div class="flex flex-wrap items-center justify-between gap-3 shrink-0">
  <div class="relative w-full sm:w-80">
    <svg aria-hidden="true" class="pointer-events-none absolute left-3 top-1/2 h-4 w-4 -translate-y-1/2 text-gray-500" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.8"><circle cx="10.5" cy="10.5" r="6.5" /><path d="m16 16 4 4" /></svg>
    <input
      disabled={busy || tracksCount === 0}
      type="search"
      value={search}
      oninput={(event) => { search = event.currentTarget.value; page = 0; }}
      aria-label={t("extract.search")}
      placeholder={t("extract.search")}
      class="w-full rounded-lg border border-white/10 bg-black/30 pl-10 pr-4 py-2.5 text-sm outline-none focus:border-teal-500 focus:ring-2 focus:ring-teal-500/20 disabled:opacity-50"
    />
  </div>
  <div class="flex flex-wrap items-center gap-3">
    <span class="mr-2 text-xs text-gray-400">{groupCount} · {filteredCount} / {tracksCount}</span>
    <button
      class="btn-secondary inline-flex items-center gap-1.5 px-3 py-2 text-sm disabled:cursor-not-allowed disabled:opacity-30"
      disabled={busy || tracksCount === 0 || page === 0}
      onclick={() => page -= 1}
    >
      <svg aria-hidden="true" class="h-4 w-4" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2"><path d="m15 6-6 6 6 6" /></svg>{t("extract.previous")}
    </button>
    <span class="min-w-10 text-center text-xs text-gray-400" aria-live="polite">{page + 1} / {pageCount}</span>
    <button
      class="btn-secondary inline-flex items-center gap-1.5 px-3 py-2 text-sm disabled:cursor-not-allowed disabled:opacity-30"
      disabled={busy || tracksCount === 0 || page + 1 >= pageCount}
      onclick={() => page += 1}
    >
      {t("extract.next")}<svg aria-hidden="true" class="h-4 w-4" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2"><path d="m9 6 6 6-6 6" /></svg>
    </button>
  </div>
</div>
<div class="relative mt-4 flex min-h-0 flex-1 flex-col" aria-busy={busy}>
  {#if !path && !busy}
    <EmptyStatusLabel message={t("media.noMediaLoaded")} />
  {/if}
  {#if tracksScanned && tracksCount === 0}
    <div class="pointer-events-none absolute inset-0 z-10 flex items-center justify-center p-4" role="status" aria-live="polite">
      <span class="rounded-xl border border-red-400/25 bg-gray-900/95 px-5 py-3 text-center text-sm font-semibold text-red-300 shadow-lg">{t("extract.empty")}</span>
    </div>
  {/if}
  {#if tracksCount > 0 && filteredCount === 0}
    <div class="pointer-events-none absolute inset-0 z-10 flex items-center justify-center p-4" role="status">
      <span class="rounded-lg bg-gray-900/95 px-4 py-2 text-center text-sm text-gray-400">{t("extract.noMatches")}</span>
    </div>
  {/if}
  <div class="min-h-0 flex-1 overflow-y-auto pr-1 custom-scrollbar">
    <div class="grid grid-cols-1 lg:grid-cols-2 content-start gap-3">
      {#each visible as group (group.key)}
        <SubtitleTrackCard
          {group}
          busy={busy || extractingHardcoded}
          {downloaded}
          {downloadingIndex}
          selectedIndex={selections[group.key]}
          {canOcr}
          onselect={(index) => onSelectTrack(group.key, index)}
          ondownload={onDownload}
          onpreview={onPreview}
          {onOcrBlocked}
        />
      {/each}
      {#if visible.length === 0}
        {#each Array(SUBTITLE_PAGE_SIZE) as _, index (index)}
          <div aria-hidden="true" class="flex min-h-[108px] items-center justify-between rounded-xl border border-white/5 bg-black/10 p-4 {busy ? 'animate-pulse motion-reduce:animate-none' : ''}">
            <div class="space-y-2"><div class="h-3 w-36 rounded bg-white/5"></div><div class="h-2 w-24 rounded bg-white/[0.03]"></div></div>
            <div class="h-10 w-10 rounded-lg border border-white/5"></div>
          </div>
        {/each}
      {/if}
    </div>
  </div>
</div>
