<script lang="ts">
  import { writeClipboard } from "$lib/utils/clipboard";
  import { locale } from "$lib/i18n";
  import { getFileName } from "$lib/utils/models";
  import { hasMediaOverrides, type EpisodeMediaOverrides } from "$lib/types/flashcardMediaTypes";
  import type { NoteTypeDef } from "$lib/types/noteTypes";

  export interface NoteTypeOption {
    value: string;
    label: string;
    displayLabel?: string;
    searchTerms?: string;
    icon?: string;
  }

  /** Structural subset of FlashcardsTab.svelte's EpisodeEntry — this table
   * only renders/reports, it never owns the `episodes` array itself (see
   * [[vesta-flashcards-refactor]] memory for why mutations stay in the
   * parent). */
  interface EpisodeRow {
    id: number;
    targetSubsPath: string;
    nativeSubsPath: string;
    mediaPath: string;
    mediaOverrides?: EpisodeMediaOverrides;
    noteTypeId?: string;
  }

  interface Props {
    episodes: EpisodeRow[];
    contextTarget?: { idx: number; field?: "targetSubsPath" | "nativeSubsPath" | "mediaPath" } | null;
    showSnackbar: (message: string, variant?: "success" | "info" | "warning" | "error") => void;
    onSwapAll: () => void;
    onSwap: (idx: number) => void;
    onEdit: (idx: number) => void;
    onMediaSettings: (idx: number) => void;
    onRemove: (idx: number) => void;
    onContextMenu: (event: MouseEvent, idx: number, field?: "targetSubsPath" | "nativeSubsPath" | "mediaPath") => void;
    onClearAll: () => void;
    noteTypeOptions?: NoteTypeOption[];
    getEpisodeNoteType?: (ep: EpisodeRow) => NoteTypeDef;
  }
  let { contextTarget = null, episodes, showSnackbar, onSwapAll, onSwap, onEdit, onMediaSettings, onRemove, onContextMenu, onClearAll, noteTypeOptions = [], getEpisodeNoteType }: Props = $props();

  let t = $derived($locale);
</script>

{#if episodes.length === 0}
  <div
    class="p-6 text-center text-gray-500 text-xs border border-dashed border-gray-700 rounded-lg"
  >
    <svg
      class="w-8 h-8 mx-auto mb-2 text-gray-600"
      fill="none"
      stroke="currentColor"
      viewBox="0 0 24 24"
      ><path
        stroke-linecap="round"
        stroke-linejoin="round"
        stroke-width="1.5"
        d="M7 21h10a2 2 0 002-2V9.414a1 1 0 00-.293-.707l-5.414-5.414A1 1 0 0012.586 3H7a2 2 0 00-2 2v14a2 2 0 002 2z"
      /></svg
    >
    {t("flashcards.noFilesAdded")}
  </div>
{:else}
  <div class="flex min-h-[8rem] flex-col border border-gray-700/50 rounded-lg overflow-hidden">
    <!-- svelte-ignore a11y_no_noninteractive_tabindex (Focus makes the two-axis scroll region keyboard accessible.) -->
    <div class="episode-table-scroll scrollbar-thin overflow-auto overscroll-contain max-h-[min(22vh,240px)]" role="region" aria-label={t("common.filesAndOutput")} tabindex="0">
      <table class="w-full min-w-[56rem] text-xs table-fixed">
        <thead class="sticky top-0 z-10 bg-[var(--control-menu-bg)]">
          <tr>
            <th class="p-1.5 text-center text-gray-400 w-10">#</th>
            <th class="p-1.5 text-center text-gray-400"
              >{t("flashcards.targetLangSubs")}</th
            >
            <th class="p-1.5 text-center text-gray-400 w-12">
              <button
                onclick={onSwapAll}
                class="inline-flex h-6 w-6 cursor-pointer items-center justify-center rounded-md text-gray-400 transition-colors hover:bg-gray-700/50 hover:text-white"
                title={t("flashcards.swapAllSubs")}
                aria-label={t("flashcards.swapAllSubs")}
              >
                <svg class="w-3.5 h-3.5" fill="none" stroke="currentColor" stroke-width="2" viewBox="0 0 24 24">
                  <path stroke-linecap="round" stroke-linejoin="round" d="M7.5 21 3 16.5m0 0L7.5 12M3 16.5h13.5m0-13.5L21 7.5m0 0L16.5 12M21 7.5H7.5" />
                </svg>
              </button>
            </th>
            <th class="p-1.5 text-center text-gray-400"
              >{t("flashcards.nativeLangSubs")}</th
            >
            <th class="p-1.5 text-center text-gray-400"
              >{t("flashcards.mediaFile")}</th
            >
            <th class="p-1.5 w-32 text-center text-gray-400">{t("settings.noteType")}</th>
            <th class="p-1.5 w-28 text-right">
              <button
                type="button"
                onclick={onClearAll}
                class="inline-flex h-6 items-center gap-1 rounded-md px-2 text-[10px] font-medium text-red-300 transition-colors hover:bg-red-500/15 hover:text-red-200"
                title={t("flashcards.clearAll")}
                aria-label={t("flashcards.clearAll")}
              >
                <svg class="h-3 w-3" fill="none" stroke="currentColor" viewBox="0 0 24 24">
                  <path stroke-linecap="round" stroke-linejoin="round" stroke-width="2" d="M19 7l-.867 12.142A2 2 0 0116.138 21H7.862a2 2 0 01-1.995-1.858L5 7m5 4v6m4-6v6m1-10V4a1 1 0 00-1-1h-4a1 1 0 00-1 1v3M4 7h16" />
                </svg>
                {t("flashcards.clearAll")}
              </button>
            </th>
          </tr>
        </thead>
        <tbody>
          {#each episodes as ep, idx}
            {@const noteTypeId = ep.noteTypeId || "default"}
            {@const noteType = getEpisodeNoteType?.(ep)}
            {@const option = noteTypeOptions.find((item) => item.value === (noteTypeId === "default" ? noteType?.id : noteTypeId))
              ?? noteTypeOptions.find((item) => item.value === noteTypeId)}
            <tr
              class="border-t border-gray-800 cursor-default {idx % 2 === 0
                ? 'bg-gray-900/30'
                : 'bg-gray-800/20'} hover:bg-gray-700/20"
              class:context-selected={contextTarget?.idx === idx && !contextTarget.field}
              oncontextmenu={(e) => onContextMenu(e, idx)}
            >
              <td class="p-1.5 text-center text-gray-500 font-mono">{ep.id}</td>
              <td
                class="p-1.5 cursor-pointer truncate text-emerald-300 transition-colors hover:bg-violet-500/12 hover:text-emerald-100 rounded-md text-center"
                class:context-selected={contextTarget?.idx === idx && contextTarget.field === "targetSubsPath"}
                oncontextmenu={(e) => { e.stopPropagation(); onContextMenu(e, idx, "targetSubsPath"); }}
                title={ep.targetSubsPath}
                onclick={() => { void writeClipboard(ep.targetSubsPath, t("flashcards.copiedTargetSubs")); }}
              >
                <span class="px-1.5 py-0.5">{getFileName(ep.targetSubsPath)}</span>
              </td>
              <td class="p-1.5 text-center w-12">
                <button
                  onclick={() => onSwap(idx)}
                  class="inline-flex h-6 w-6 cursor-pointer items-center justify-center rounded-md text-gray-400 transition-colors hover:bg-gray-700/50 hover:text-white"
                  title={t("flashcards.swapSubs")}
                  aria-label={t("flashcards.swapSubs")}
                >
                  <svg class="w-3.5 h-3.5" fill="none" stroke="currentColor" stroke-width="2" viewBox="0 0 24 24">
                    <path stroke-linecap="round" stroke-linejoin="round" d="M7.5 21 3 16.5m0 0L7.5 12M3 16.5h13.5m0-13.5L21 7.5m0 0L16.5 12M21 7.5H7.5" />
                  </svg>
                </button>
              </td>
              <td
                class="p-1.5 cursor-pointer truncate transition-colors hover:bg-violet-500/12 rounded-md text-center {ep.nativeSubsPath
                  ? 'text-blue-300 hover:text-blue-100'
                  : 'text-gray-600 hover:text-gray-400'}"
                class:context-selected={contextTarget?.idx === idx && contextTarget.field === "nativeSubsPath"}
                oncontextmenu={(e) => { e.stopPropagation(); onContextMenu(e, idx, "nativeSubsPath"); }}
                title={ep.nativeSubsPath || "—"}
                onclick={() => { if(ep.nativeSubsPath) { void writeClipboard(ep.nativeSubsPath, t("flashcards.copiedNativeSubs")); } }}
              >
                <span class="px-1.5 py-0.5">{ep.nativeSubsPath
                  ? getFileName(ep.nativeSubsPath)
                  : "—"}</span>
              </td>
              <td
                class="p-1.5 cursor-pointer truncate transition-colors hover:bg-violet-500/12 rounded-md text-center {ep.mediaPath ? 'text-purple-300 hover:text-purple-100' : 'text-gray-600 hover:text-gray-400'}"
                class:context-selected={contextTarget?.idx === idx && contextTarget.field === "mediaPath"}
                oncontextmenu={(e) => { e.stopPropagation(); onContextMenu(e, idx, "mediaPath"); }}
                title={ep.mediaPath || "—"}
                onclick={() => { if(ep.mediaPath) { void writeClipboard(ep.mediaPath, t("flashcards.copiedMediaPath")); } }}
              >
                {#if ep.mediaPath}
                  <span class="group inline-flex max-w-full items-center gap-1.5 text-left px-1.5 py-0.5">
                    {#if hasMediaOverrides(ep.mediaOverrides)}
                      <span
                        class="h-2 w-2 shrink-0 rounded-full bg-violet-400 shadow-[0_0_10px_rgba(167,139,250,0.75)]"
                        title={t("flashcards.hasPerMovieOverrides")}
                        aria-label={t("flashcards.hasPerMovieOverrides")}
                      ></span>
                    {/if}
                    <span class="truncate">
                      {getFileName(ep.mediaPath)}
                    </span>
                  </span>
                {:else}
                  <span class="px-1.5 py-0.5">—</span>
                {/if}
              </td>
              <td class="p-1 text-center">
                <button
                  type="button"
                  class="inline-flex max-w-full items-center gap-1.5 rounded-md px-1.5 py-1 text-[10px] text-gray-300 transition-colors hover:bg-indigo-500/15 hover:text-white"
                  title={noteTypeId === "default" ? `${t("flashcards.automaticNoteType")} · ${noteType?.name ?? option?.displayLabel ?? option?.label ?? ""}` : noteType?.name ?? option?.label ?? noteTypeId}
                  aria-label={`${t("settings.noteType")}: ${noteType?.name ?? option?.displayLabel ?? option?.label ?? t("flashcards.automaticNoteType")}`}
                  onclick={(event) => { event.stopPropagation(); onEdit(idx); }}
                >
                  {#if option?.icon}
                    <span class="shrink-0">{@html option.icon}</span>
                  {/if}
                  <span class="truncate">{noteType?.name ?? option?.displayLabel ?? option?.label ?? t("flashcards.automaticNoteType")}</span>
                </button>
              </td>
              <td class="p-1.5">
                <div class="flex items-center justify-end gap-1">
                <button
                  onclick={(e) => { e.stopPropagation(); onEdit(idx); }}
                  class="inline-flex h-7 w-7 cursor-pointer items-center justify-center rounded-md text-amber-400 transition-colors hover:bg-amber-400/10 hover:text-amber-300"
                  title={t("common.edit")}
                  aria-label={t("common.edit")}
                >
                  <svg
                    class="w-4 h-4"
                    fill="none"
                    stroke="currentColor"
                    viewBox="0 0 24 24"
                    ><path
                      stroke-linecap="round"
                      stroke-linejoin="round"
                      stroke-width="2"
                      d="M11 4H6a2 2 0 00-2 2v12a2 2 0 002 2h12a2 2 0 002-2v-5M18.5 2.5a2.121 2.121 0 013 3L12 15l-4 1 1-4 9.5-9.5z"
                    /></svg
                  >
                </button>
                <button
                  onclick={(e) => { e.stopPropagation(); onMediaSettings(idx); }}
                  disabled={!ep.mediaPath}
                  class="inline-flex h-7 w-7 cursor-pointer items-center justify-center rounded-md text-violet-300 transition-colors hover:bg-violet-400/10 hover:text-violet-200 disabled:cursor-not-allowed disabled:opacity-35 disabled:hover:bg-transparent disabled:hover:text-violet-300"
                  title={t("common.settings")}
                  aria-label={t("common.settings")}
                >
                  <svg
                    class="h-4 w-4"
                    fill="none"
                    stroke="currentColor"
                    viewBox="0 0 24 24"
                  >
                    <path
                      stroke-linecap="round"
                      stroke-linejoin="round"
                      stroke-width="2"
                      d="M10.325 4.317c.426-1.756 2.924-1.756 3.35 0a1.724 1.724 0 002.573 1.066c1.543-.94 3.31.826 2.37 2.37a1.724 1.724 0 001.065 2.572c1.756.426 1.756 2.924 0 3.35a1.724 1.724 0 00-1.066 2.573c.94 1.543-.826 3.31-2.37 2.37a1.724 1.724 0 00-2.572 1.065c-.426 1.756-2.924 1.756-3.35 0a1.724 1.724 0 00-2.573-1.066c-1.543.94-3.31-.826-2.37-2.37a1.724 1.724 0 00-1.065-2.572c-1.756-.426-1.756-2.924 0-3.35a1.724 1.724 0 001.066-2.573c-.94-1.543.826-3.31 2.37-2.37.996.608 2.296.07 2.572-1.065z"
                    />
                    <path
                      stroke-linecap="round"
                      stroke-linejoin="round"
                      stroke-width="2"
                      d="M15 12a3 3 0 11-6 0 3 3 0 016 0z"
                    />
                  </svg>
                </button>
                <button
                  onclick={(e) => { e.stopPropagation(); onRemove(idx); }}
                  class="inline-flex h-7 w-7 cursor-pointer items-center justify-center rounded-md text-red-400 transition-colors hover:bg-red-400/10 hover:text-red-300"
                  title={t("common.delete")}
                  aria-label={t("common.delete")}
                >
                  <svg
                    class="w-4 h-4"
                    fill="none"
                    stroke="currentColor"
                    viewBox="0 0 24 24"
                    ><path
                      stroke-linecap="round"
                      stroke-linejoin="round"
                      stroke-width="2"
                      d="M19 7l-.867 12.142A2 2 0 0116.138 21H7.862a2 2 0 01-1.995-1.858L5 7m5 4v6m4-6v6m1-10V4a1 1 0 00-1-1h-4a1 1 0 00-1 1v3M4 7h16"
                    /></svg
                  >
                </button>
                </div>
              </td>
            </tr>
          {/each}
        </tbody>
      </table>
    </div>
    <div
      class="shrink-0 bg-gray-800/40 px-2 py-1 text-[10px] text-gray-500 flex items-center justify-between border-t border-gray-700/50"
    >
      <span>{episodes.length} {t("flashcards.seriesEpisodes")}</span>
    </div>
  </div>
{/if}


<style>
  .episode-table-scroll { scrollbar-width: thin; scrollbar-color: var(--control-border) var(--control-bg); }
  .episode-table-scroll::-webkit-scrollbar { width: 8px; height: 8px; }
  .episode-table-scroll::-webkit-scrollbar-track { background: var(--control-bg); }
  .episode-table-scroll::-webkit-scrollbar-thumb { background: var(--control-border); border-radius: 4px; }
  .episode-table-scroll:focus-visible { outline: 2px solid var(--control-focus-border); outline-offset: -2px; }

  td.context-selected, tr.context-selected {
    background-color: rgb(139 92 246 / 0.16);
    box-shadow: inset 0 0 0 1px rgb(167 139 250 / 0.35);
  }
  td.context-selected { color: rgb(237 233 254); }
</style>
