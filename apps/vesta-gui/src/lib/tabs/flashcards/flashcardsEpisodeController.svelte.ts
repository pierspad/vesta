import { episodeMediaEditorStore } from "$lib/stores/episodeMediaEditorStore.svelte";
import { generationStore } from "$lib/stores/generationStore.svelte";
import { previewStore } from "$lib/stores/previewStore.svelte";
import type { SmartMatchingRules } from "$lib/stores/smartMatchingStore.svelte";
import type { SnackbarVariant } from "$lib/stores/snackbarStore.svelte";
import { saveActiveNoteTypeId } from "$lib/types/noteTypes";
import { errorMessage } from "$lib/utils/errorMessage";
import type { EpisodeEntry } from "$lib/utils/seriesFileMatching";
import type { FlashcardAudioSelection } from "$lib/workflows/flashcardAudioSelection.svelte";
import type { EpisodeFileField } from "./EpisodeEditorModal.svelte";
import {
  clearEpisodeEditorField,
  expandAndMergeDroppedFiles,
  extractHtmlDropPaths,
  openEpisodeMediaSettingsFlow,
  pickSeriesMultipleFiles,
  replaceContextEpisodeFile,
  resolveDroppedEpisodeFile,
  saveEpisodeMediaSettingsDiff,
  selectEpisodeEditorFile,
} from "./flashcardsEpisodeActions";
import {
  clearEpisodesMediaOverrides,
  mergeEditedEpisodeIntoList,
  removeEpisodeInList,
  swapAllEpisodesSubsInList,
  swapEpisodeSubsInList,
} from "./flashcardsEpisodes";
import { computeBottomContextMenuPos, mergePluginHandoffEpisode } from "./flashcardsHelpers";
import type { FlashcardsSettingsState, FlashcardsTranslateFn } from "./flashcardsSettingsState.svelte";

export type EpisodeContextMenuState = {
  x: number;
  y: number;
  idx: number;
  field?: EpisodeFileField;
} | null;

export type BottomContextMenuState = {
  x: number;
  y: number;
  section: "overview" | "anki";
} | null;

/** Reactive controller owning the episode list, episode editor modal, per-episode media settings, and drop/menu actions. */
export class FlashcardsEpisodeController {
  episodes = $state<EpisodeEntry[]>([]);
  editingEpisodeIndex = $state<number | null>(null);
  editingEpisode = $state<EpisodeEntry | null>(null);
  initialEditingEpisodeStr = $state("");
  editingEpisodeField = $state<EpisodeFileField | null>(null);
  episodeContextMenu = $state<EpisodeContextMenuState>(null);
  bottomContextMenu = $state<BottomContextMenuState>(null);
  inspectedMatchPath = $state("");
  inspectedMatch = $state<EpisodeEntry | null>(null);
  mediaNoteTypeId = $state("default");
  initialMediaNoteTypeId = $state("default");
  isDraggingOver = $state(false);

  constructor(private readonly deps: {
    settings: FlashcardsSettingsState;
    t: () => FlashcardsTranslateFn;
    showSnackbar: (message: string, variant?: SnackbarVariant) => void;
    smartFileMatchingEnabled: () => boolean;
    smartMatchingRules: () => SmartMatchingRules;
    dropMediaHint: () => string;
    dropSubtitleHint: () => string;
  }) {}

  openBottomContextMenu = (event: MouseEvent, section: "overview" | "anki"): void => {
    event.preventDefault();
    this.bottomContextMenu = computeBottomContextMenuPos(event, section);
  };

  closeBottomContextMenu = (): void => {
    this.bottomContextMenu = null;
  };

  openEpisodeContextMenu = (event: MouseEvent, idx: number, field?: EpisodeFileField): void => {
    event.preventDefault();
    this.episodeContextMenu = { x: event.clientX, y: event.clientY, idx, field };
  };

  closeEpisodeContextMenu = (): void => {
    this.episodeContextMenu = null;
  };

  inspectMatch = (ep: EpisodeEntry, path: string): void => {
    this.inspectedMatch = ep;
    this.inspectedMatchPath = path;
  };

  closeInspectMatch = (): void => {
    this.inspectedMatch = null;
  };

  removeEpisode = (idx: number): void => {
    this.episodes = removeEpisodeInList(this.episodes, idx);
    this.closeEpisodeContextMenu();
  };

  clearAllEpisodes = (): void => {
    this.episodes = [];
  };

  swapEpisodeSubs = (idx: number): void => {
    this.episodes = swapEpisodeSubsInList(this.episodes, idx);
  };

  swapAllEpisodesSubs = (): void => {
    this.episodes = swapAllEpisodesSubsInList(this.episodes);
  };

  setEpisodeNoteType = (index: number, id: string): void => {
    const noteTypeId = id === "default" || id === "auto" ? undefined : id;
    this.episodes = this.episodes.map((ep, i) => (i === index ? { ...ep, noteTypeId } : ep));
    if (noteTypeId) {
      saveActiveNoteTypeId(noteTypeId);
      this.deps.settings.reloadFallbackNoteTypeId();
    }
  };

  openEpisodeEditor = (idx: number, field?: EpisodeFileField): void => {
    this.editingEpisodeField = field ?? null;
    const episode = this.episodes[idx];
    if (!episode) return;
    this.closeEpisodeContextMenu();
    this.editingEpisodeIndex = idx;
    this.editingEpisode = { ...episode };
    this.initialEditingEpisodeStr = JSON.stringify(episode);
  };

  closeEpisodeEditor = (): void => {
    const initialId = this.initialEditingEpisodeStr
      ? JSON.parse(this.initialEditingEpisodeStr).noteTypeId
      : undefined;
    if (this.editingEpisode?.noteTypeId && this.editingEpisode.noteTypeId !== initialId) {
      saveActiveNoteTypeId(this.editingEpisode.noteTypeId);
    }
    this.editingEpisodeIndex = null;
    this.editingEpisode = null;
    this.initialEditingEpisodeStr = "";
  };

  syncEpisodeEditor = (): void => {
    if (this.editingEpisodeIndex === null || !this.editingEpisode) return;
    this.episodes = mergeEditedEpisodeIntoList(
      this.episodes,
      this.editingEpisodeIndex,
      this.editingEpisode,
    );
  };

  revertEpisodeEditor = (): void => {
    if (this.editingEpisodeIndex !== null && this.initialEditingEpisodeStr) {
      const restored = JSON.parse(this.initialEditingEpisodeStr) as EpisodeEntry;
      this.editingEpisode = restored;
      this.episodes = this.episodes.map((ep, idx) =>
        idx === this.editingEpisodeIndex ? restored : ep,
      );
    }
    this.closeEpisodeEditor();
  };

  updateEditingNoteType = (id: string): void => {
    if (!this.editingEpisode) return;
    this.editingEpisode.noteTypeId = id === "default" ? undefined : id;
    this.syncEpisodeEditor();
  };

  editContextEpisode = async (): Promise<void> => {
    const context = this.episodeContextMenu;
    if (!context) return;
    if (!context.field) {
      this.openEpisodeEditor(context.idx);
      return;
    }
    this.closeEpisodeContextMenu();
    const t = this.deps.t();
    try {
      const result = await replaceContextEpisodeFile(
        this.episodes,
        context.idx,
        context.field,
        () => this.episodes,
      );
      if (!result) return;
      this.episodes = result.nextEpisodes;
      this.deps.showSnackbar(t("flashcards.fileReplaced", { file: result.replacedFile }), "success");
    } catch (error) {
      generationStore.error = `${t("flashcards.errorSelectingFile")}: ${errorMessage(error)}`;
    }
  };

  selectEpisodeFile = async (field: EpisodeFileField): Promise<void> => {
    if (!this.editingEpisode) return;
    const t = this.deps.t();
    try {
      const episode = this.editingEpisode;
      const result = await selectEpisodeEditorFile(episode, field);
      if (!result || this.editingEpisode !== episode) return;
      this.editingEpisode = result.updatedEpisode;
      this.syncEpisodeEditor();
      this.deps.showSnackbar(t("flashcards.fileReplaced", { file: result.replacedFile }), "success");
    } catch (e) {
      generationStore.error = `${t("flashcards.errorSelectingFile")}: ${errorMessage(e)}`;
    }
  };

  replaceEpisodeFileFromDrop = (paths: string[], position?: { x: number; y: number }): boolean => {
    if (generationStore.isBusy || !this.editingEpisode) return false;
    const resolution = resolveDroppedEpisodeFile(this.editingEpisode, paths, position);
    if (!resolution.handled) return false;
    if (resolution.errorHintType) {
      this.deps.showSnackbar(
        resolution.errorHintType === "media"
          ? this.deps.dropMediaHint()
          : this.deps.dropSubtitleHint(),
        "error",
      );
      return true;
    }
    if (resolution.updatedEpisode && resolution.replacedFile) {
      this.editingEpisode = resolution.updatedEpisode;
      this.syncEpisodeEditor();
      this.deps.showSnackbar(
        this.deps.t()("flashcards.fileReplaced", { file: resolution.replacedFile }),
        "success",
      );
    }
    return true;
  };

  clearEpisodeField = (field: EpisodeFileField): void => {
    if (!this.editingEpisode) return;
    const updated = clearEpisodeEditorField(this.editingEpisode, field);
    if (!updated) return;
    this.editingEpisode = updated;
    this.syncEpisodeEditor();
  };

  openEpisodeMediaSettings = async (idx: number): Promise<void> => {
    const episode = this.episodes[idx];
    if (!episode || !episode.mediaPath) return;

    this.closeEpisodeContextMenu();
    this.mediaNoteTypeId = episode.noteTypeId || "default";
    this.initialMediaNoteTypeId = this.mediaNoteTypeId;
    await openEpisodeMediaSettingsFlow({
      idx,
      episode,
      episodeDefaults: this.deps.settings.getEpisodeMediaSettings(episode),
      preferredLanguage: this.deps.settings.getPreferredAudioLanguageCodeForEpisode(episode),
      onTrackError: (error, fileName) => {
        generationStore.addLog(
          `${this.deps.t()("flashcards.audioTracksError")}: ${errorMessage(error)}`,
          "warning",
          fileName,
        );
      },
    });
  };

  closeEpisodeMediaSettings = (): void => {
    episodeMediaEditorStore.close();
  };

  saveEpisodeMediaSettings = (): void => {
    const nextEpisodes = saveEpisodeMediaSettingsDiff({
      episodes: this.episodes,
      mediaSettings: this.deps.settings.mediaSettings,
      mediaNoteTypeId: this.mediaNoteTypeId,
      initialMediaNoteTypeId: this.initialMediaNoteTypeId,
      getPreferredAudioLanguage: this.deps.settings.getPreferredAudioLanguageCodeForEpisode,
    });
    if (nextEpisodes) {
      this.episodes = nextEpisodes;
    }
  };

  resetEpisodeMediaSettings = (): void => {
    const idx = episodeMediaEditorStore.episodeIndex;
    if (idx === null) return;
    this.episodes = clearEpisodesMediaOverrides(this.episodes, idx);
    this.closeEpisodeMediaSettings();
  };

  addSeriesMultipleFiles = async (): Promise<void> => {
    const t = this.deps.t();
    try {
      const selected = await pickSeriesMultipleFiles(t);
      if (selected.length > 0) {
        await this.handleFileDrop(selected);
      }
    } catch (e) {
      generationStore.error = `${t("flashcards.errorSelectingFile")}: ${errorMessage(e)}`;
    }
  };

  handleFileDrop = async (paths: string[]): Promise<void> => {
    if (generationStore.isBusy || !paths || paths.length === 0) return;
    try {
      const nextEpisodes = await expandAndMergeDroppedFiles({
        paths,
        episodes: this.episodes,
        smartFileMatchingEnabled: this.deps.smartFileMatchingEnabled(),
        smartMatchingRules: this.deps.smartMatchingRules(),
        targetLanguage: this.deps.settings.getStudiedLanguagePreference(this.episodes),
        nativeLanguage: this.deps.settings.getNativeLanguagePreference(),
      });
      if (!nextEpisodes) return;
      this.episodes = nextEpisodes;
      generationStore.addLog(
        `${this.episodes.length} ${this.deps.t()("flashcards.seriesEpisodesAdded")}`,
        "target-subs",
      );
    } catch (e: unknown) {
      console.error("[DragDrop] Errore nell'elaborazione smart della serie:", e);
    }
  };

  handleHtmlDrop = async (e: DragEvent): Promise<void> => {
    e.preventDefault();
    this.isDraggingOver = false;
    if (generationStore.isBusy) return;
    const paths = extractHtmlDropPaths(e);
    if (paths.length > 0) {
      await this.handleFileDrop(paths);
    }
  };

  applyPluginHandoff = (
    handoff: { videoPath: string; subtitlePath: string; subtitleLanguage?: string },
    audioSelection: FlashcardAudioSelection,
    onLoadedAudioMedia: (path: string) => void,
  ): void => {
    if (generationStore.isBusy) return;
    const merged = mergePluginHandoffEpisode(this.episodes, handoff);
    if (!merged) return;

    if (merged.mediaOrTargetChanged) {
      previewStore.close();
      if (this.editingEpisodeIndex === 0) this.closeEpisodeEditor();
      if (episodeMediaEditorStore.episodeIndex === 0) this.closeEpisodeMediaSettings();
      if (generationStore.result) {
        generationStore.result = null;
        generationStore.error = null;
      }
    }

    this.episodes = merged.nextEpisodes;

    if (
      !merged.mediaChanged &&
      merged.nextMediaType === "video" &&
      merged.nextMediaPath &&
      !audioSelection.loading &&
      audioSelection.tracks.length === 0
    ) {
      onLoadedAudioMedia(merged.nextMediaPath);
      void audioSelection.load(merged.nextMediaPath);
    }
  };
}
