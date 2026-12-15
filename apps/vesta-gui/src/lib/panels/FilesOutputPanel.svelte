<script lang="ts">
  import { writeClipboard } from "$lib/utils/clipboard";
  import { locale } from "$lib/i18n";
  import PathPickerField from "$lib/components/PathPickerField.svelte";
  import type { NoteTypeOption } from "$lib/components/EpisodeTable.svelte";
  import EpisodeTable from "$lib/components/EpisodeTable.svelte";
  import type { EpisodeMediaOverrides } from "$lib/types/flashcardMediaTypes";
  import type { NoteTypeDef } from "$lib/types/noteTypes";

  /** Structural subset of FlashcardsTab.svelte's EpisodeEntry, forwarded
   * as-is to EpisodeTable — this panel never owns the `episodes` array
   * itself (see [[vesta-flashcards-refactor]] for why mutations stay in
   * the parent, same pattern as EpisodeTable.svelte). */
  interface EpisodeRow {
    id: number;
    targetSubsPath: string;
    nativeSubsPath: string;
    mediaPath: string;
    mediaOverrides?: EpisodeMediaOverrides;
    noteTypeId?: string;
    detectedLanguage?: string;
  }

  type ExpandableField = "targetSubs" | "nativeSubs" | "media" | "output";
  type ClearableField = "target" | "native" | "media" | "output";

  interface Props {
    highlightClass: string;
    seriesMode?: boolean;
    onToggleSeriesMode?: () => void;
    episodes: EpisodeRow[];
    contextTarget?: { idx: number; field?: "targetSubsPath" | "nativeSubsPath" | "mediaPath" } | null;
    onAddFiles: () => void;
    onClearAll: () => void;
    showSnackbar: (message: string, variant?: "success" | "info" | "warning" | "error") => void;
    onSwapAll: () => void;
    onSwap: (idx: number) => void;
    onEdit: (idx: number) => void;
    onMediaSettings: (idx: number) => void;
    onRemove: (idx: number) => void;
    onContextMenu: (event: MouseEvent, idx: number, field?: "targetSubsPath" | "nativeSubsPath" | "mediaPath") => void;
    targetSubsPath?: string;
    nativeSubsPath?: string;
    mediaPath?: string;
    outputDir: string;
    activeNoteType?: NoteTypeDef;
    noteTypeOptions?: NoteTypeOption[];
    getEpisodeNoteType?: (ep: EpisodeRow) => NoteTypeDef;
    onExpand: (field: ExpandableField) => void;
    onSelectTarget?: () => void;
    onSelectNative?: () => void;
    onSelectMedia?: () => void;
    onSelectOutput: () => void;
    onClearField: (field: ClearableField) => void;
  }

  let {
    noteTypeOptions = [],
    getEpisodeNoteType,
    highlightClass,
    contextTarget = null,
    episodes,
    onAddFiles,
    onClearAll,
    showSnackbar,
    onSwapAll,
    onSwap,
    onEdit,
    onMediaSettings,
    onRemove,
    onContextMenu,
    outputDir,
    onSelectOutput,
    onClearField,
  }: Props = $props();

  let t = $derived($locale);
</script>

<div class="glass-card flex min-h-0 flex-col p-5 [@media(max-height:680px)]:shrink-0 {highlightClass}">
  <div class="mb-4 flex shrink-0 items-start justify-between gap-3">
    <h3
      class="panel-title-files-output flex min-w-0 items-center gap-2 text-lg font-semibold"
    >
      <svg
        class="w-5 h-5 shrink-0"
        fill="none"
        stroke="currentColor"
        viewBox="0 0 24 24"
      >
        <path
          stroke-linecap="round"
          stroke-linejoin="round"
          stroke-width="2"
          d="M7 21h10a2 2 0 002-2V9.414a1 1 0 00-.293-.707l-5.414-5.414A1 1 0 0012.586 3H7a2 2 0 00-2 2v14a2 2 0 002 2z"
        />
      </svg>
      {t("common.filesAndOutput")}
    </h3>
    <div class="flex items-center gap-2">
      <button
        onclick={onAddFiles}
        class="px-5 py-2.5 min-w-40 bg-cyan-700 hover:bg-cyan-600 text-white rounded-xl font-bold text-sm transition-all shadow-lg shadow-cyan-950/20 flex items-center justify-center gap-2 shrink-0 enabled:hover:scale-[1.02] enabled:active:scale-[0.98] focus-visible:outline-2 focus-visible:outline-offset-2 focus-visible:outline-cyan-400 cursor-pointer"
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
            d="M12 4v16m8-8H4"
          /></svg
        >
        {t("flashcards.addFiles")}
      </button>
    </div>
  </div>

  <div class="flex min-h-0 flex-col gap-3">
    <!-- Episode table -->
    <EpisodeTable
      {contextTarget}
      {episodes}
      {getEpisodeNoteType}
      {noteTypeOptions}
      {showSnackbar}
      {onSwapAll}
      {onSwap}
      {onEdit}
      {onMediaSettings}
      {onRemove}
      {onContextMenu}
      {onClearAll}
    />

    <!-- Output dir (always visible) -->
    <div>
      <span class="flex items-center gap-1.5 text-xs text-gray-400 mb-1 font-medium">
        <svg class="w-3.5 h-3.5 text-gray-300 shrink-0" fill="none" stroke="currentColor" viewBox="0 0 24 24">
          <path stroke-linecap="round" stroke-linejoin="round" stroke-width="2" d="M3 7v10a2 2 0 002 2h14a2 2 0 002-2V9a2 2 0 00-2-2h-6l-2-2H5a2 2 0 00-2 2z" />
        </svg>
        <span>{t("flashcards.outputDir")}</span>
        <span class="text-red-400">*</span>
      </span>
      <PathPickerField
        value={outputDir}
        placeholder={t("flashcards.selectDir")}
        browseTitle={t("flashcards.selectDir")}
        onexpand={() => {
          if (outputDir) void writeClipboard(outputDir, t("common.pathCopied"));
        }}
        onbrowse={onSelectOutput}
        onclear={() => onClearField("output")}
      />
    </div>
  </div>
</div>
