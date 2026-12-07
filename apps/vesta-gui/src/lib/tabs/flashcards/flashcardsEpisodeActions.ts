import { invokeCommand as invoke } from "$lib/services/tauriClient";
import { episodeMediaEditorStore } from "$lib/stores/episodeMediaEditorStore.svelte";
import type { SmartMatchingRules } from "$lib/stores/smartMatchingStore.svelte";
import type { AudioTrackInfo, EpisodeMediaOverrides } from "$lib/types/flashcardMediaTypes";
import { saveActiveNoteTypeId } from "$lib/types/noteTypes";
import { guardedOpen } from "$lib/utils/dialogGuard";
import type { MediaSettings } from "$lib/utils/mediaSettings";
import { getFileName } from "$lib/utils/models";
import {
  AUDIO_EXTENSIONS,
  detectMediaType,
  isMediaFile,
  isSubtitleFile,
  mergeSeriesDroppedFiles,
  pickBestAudioTrackIndex,
  VIDEO_EXTENSIONS,
  type EpisodeEntry,
} from "$lib/utils/seriesFileMatching";
import { pickEpisodeFile } from "$lib/workflows/episodeFilePicker";
import { expandFlashcardFiles } from "$lib/workflows/flashcardFileDiscovery";
import type { EpisodeFileField } from "./EpisodeEditorModal.svelte";
import {
  buildEpisodeMediaOverrideDiffFor,
  updateEpisodesMediaOverrides,
} from "./flashcardsEpisodes";
import { isEpisodeFileCompatible, normalizeSelectedPaths } from "./flashcardsHelpers";
import type { FlashcardsTranslateFn } from "./flashcardsSettingsState.svelte";

/** Opens a multi-file picker for series subtitles and media files. */
export async function pickSeriesMultipleFiles(t: FlashcardsTranslateFn): Promise<string[]> {
  const raw = await guardedOpen({
    multiple: true,
    filters: [
      {
        name: `SRT / ${t("flashcards.mediaFiles")}`,
        extensions: ["srt", "ass", "ssa", "vtt", ...VIDEO_EXTENSIONS, ...AUDIO_EXTENSIONS],
      },
    ],
  });
  return normalizeSelectedPaths(raw);
}

/** Expands dropped paths with smart matching and merges them into the episode list. */
export async function expandAndMergeDroppedFiles({
  paths,
  episodes,
  smartFileMatchingEnabled,
  smartMatchingRules,
  targetLanguage,
  nativeLanguage,
}: {
  paths: string[];
  episodes: EpisodeEntry[];
  smartFileMatchingEnabled: boolean;
  smartMatchingRules: SmartMatchingRules;
  targetLanguage: string;
  nativeLanguage: string;
}): Promise<EpisodeEntry[] | null> {
  if (!paths || paths.length === 0) return null;
  const subtitleFiles = paths.filter(isSubtitleFile);
  const mediaFiles = paths.filter(isMediaFile);
  if (subtitleFiles.length === 0 && mediaFiles.length === 0) return null;

  const expanded = await expandFlashcardFiles(subtitleFiles, mediaFiles, {
    enabled: smartFileMatchingEnabled,
    rules: smartMatchingRules,
    targetLanguage,
    nativeLanguage,
    invoke,
  });

  return mergeSeriesDroppedFiles(
    episodes,
    expanded.subtitleFiles,
    expanded.mediaFiles,
    smartMatchingRules,
    targetLanguage,
    nativeLanguage,
  );
}

/** Extracts filesystem paths from an HTML5 DragEvent's DataTransfer files. */
export function extractHtmlDropPaths(e: DragEvent): string[] {
  if (!e.dataTransfer?.files || e.dataTransfer.files.length === 0) return [];
  const paths: string[] = [];
  for (const file of Array.from(e.dataTransfer.files)) {
    const path = (file as unknown as { path?: string }).path;
    if (path) paths.push(path);
  }
  return paths;
}

/** Prompts to replace a single field on an episode from the context menu and returns the updated list. */
export async function replaceContextEpisodeFile(
  episodes: EpisodeEntry[],
  idx: number,
  field: EpisodeFileField,
  getLatestEpisodes: () => EpisodeEntry[] = () => episodes,
): Promise<{ nextEpisodes: EpisodeEntry[]; replacedFile: string } | null> {
  const episode = episodes[idx];
  if (!episode) return null;
  const replacement = await pickEpisodeFile(episode, field);
  const currentEpisodes = getLatestEpisodes();
  if (!replacement || currentEpisodes[idx] !== episode) return null;
  return {
    nextEpisodes: currentEpisodes.map((item, i) => (i === idx ? replacement : item)),
    replacedFile: getFileName(replacement[field]),
  };
}

/** Prompts to select a replacement file for a field inside the episode editor modal. */
export async function selectEpisodeEditorFile(
  episode: EpisodeEntry,
  field: EpisodeFileField,
): Promise<{ updatedEpisode: EpisodeEntry; replacedFile: string } | null> {
  const replacement = await pickEpisodeFile(episode, field);
  if (!replacement) return null;
  return {
    updatedEpisode: replacement,
    replacedFile: getFileName(replacement[field]),
  };
}

/** Resolves a webview file drop onto an episode editor dropzone field. */
export function resolveDroppedEpisodeFile(
  editingEpisode: EpisodeEntry,
  paths: string[],
  position?: { x: number; y: number },
): {
  handled: boolean;
  errorHintType?: "media" | "subtitle";
  updatedEpisode?: EpisodeEntry;
  replacedFile?: string;
} {
  if (!position) return { handled: false };
  const target = document
    .elementFromPoint(position.x, position.y)
    ?.closest<HTMLElement>("[data-episode-file-field]");
  const field = target?.dataset.episodeFileField as EpisodeFileField | undefined;
  if (!field || target?.dataset.disabled === "true") return { handled: true };

  const replacement = paths.find((path) => isEpisodeFileCompatible(field, path));
  if (!replacement) {
    return {
      handled: true,
      errorHintType: field === "mediaPath" ? "media" : "subtitle",
    };
  }

  const updatedEpisode: EpisodeEntry = {
    ...editingEpisode,
    [field]: replacement,
    subtitleLanguage:
      field === "targetSubsPath" && replacement !== editingEpisode.targetSubsPath
        ? undefined
        : editingEpisode.subtitleLanguage,
    detectedLanguage:
      field === "targetSubsPath" && replacement !== editingEpisode.targetSubsPath
        ? undefined
        : editingEpisode.detectedLanguage,
    mediaType:
      field === "mediaPath"
        ? detectMediaType(getFileName(replacement))
        : editingEpisode.mediaType,
  };
  return {
    handled: true,
    updatedEpisode,
    replacedFile: getFileName(replacement),
  };
}

/** Clears one file field on an episode being edited, resetting dependent metadata. */
export function clearEpisodeEditorField(
  editingEpisode: EpisodeEntry,
  field: EpisodeFileField,
): EpisodeEntry | null {
  if (!editingEpisode[field]) return null;
  return {
    ...editingEpisode,
    [field]: "",
    subtitleLanguage: field === "targetSubsPath" ? undefined : editingEpisode.subtitleLanguage,
    detectedLanguage: field === "targetSubsPath" ? undefined : editingEpisode.detectedLanguage,
    mediaType: field === "mediaPath" ? "none" : editingEpisode.mediaType,
  };
}

/** Lists audio tracks for a video episode, logging errors via callback. */
export async function listAudioTracksForEpisode(
  ep: EpisodeEntry,
  onError: (error: unknown, fileName: string) => void,
): Promise<AudioTrackInfo[]> {
  if (!ep.mediaPath || ep.mediaType !== "video") return [];
  try {
    return await invoke<AudioTrackInfo[]>("flashcard_list_audio_tracks", {
      path: ep.mediaPath,
    });
  } catch (e) {
    onError(e, getFileName(ep.mediaPath));
    return [];
  }
}

/** Picks the best matching audio track index for a video episode and language code. */
export async function pickAudioTrackIndexForEpisode(
  ep: EpisodeEntry,
  language: string,
  onError: (error: unknown, fileName: string) => void,
): Promise<number | null> {
  const tracks = await listAudioTracksForEpisode(ep, onError);
  return pickBestAudioTrackIndex(tracks, language);
}

/** Opens the per-episode media settings editor and probes video audio tracks when applicable. */
export async function openEpisodeMediaSettingsFlow({
  idx,
  episode,
  episodeDefaults,
  preferredLanguage,
  onTrackError,
}: {
  idx: number;
  episode: EpisodeEntry;
  episodeDefaults: Required<EpisodeMediaOverrides>;
  preferredLanguage: string;
  onTrackError: (error: unknown, fileName: string) => void;
}): Promise<void> {
  episodeMediaEditorStore.begin(idx, episode, episodeDefaults);
  const startedEpisode = episodeMediaEditorStore.episode;

  if (episode.mediaType === "video") {
    const tracks = await listAudioTracksForEpisode(episode, onTrackError);
    if (
      episodeMediaEditorStore.episodeIndex === idx &&
      (episodeMediaEditorStore.episode === episode || episodeMediaEditorStore.episode === startedEpisode)
    ) {
      episodeMediaEditorStore.setAudioTracks(tracks);
      if (episodeMediaEditorStore.overrides && episode.mediaOverrides?.audioTrackIndex === undefined) {
        episodeMediaEditorStore.update(
          "audioTrackIndex",
          pickBestAudioTrackIndex(tracks, preferredLanguage),
        );
      }
      episodeMediaEditorStore.captureBaseline();
    }
  } else {
    episodeMediaEditorStore.captureBaseline();
  }
}

/** Computes the episode media override diff, persists active note type changes, and closes the editor. */
export function saveEpisodeMediaSettingsDiff({
  episodes,
  mediaSettings,
  mediaNoteTypeId,
  initialMediaNoteTypeId,
  getPreferredAudioLanguage,
}: {
  episodes: EpisodeEntry[];
  mediaSettings: MediaSettings;
  mediaNoteTypeId: string;
  initialMediaNoteTypeId: string;
  getPreferredAudioLanguage: (
    ep: Pick<EpisodeEntry, "targetSubsPath" | "noteTypeId" | "detectedLanguage" | "subtitleLanguage">,
  ) => string;
}): EpisodeEntry[] | null {
  const idx = episodeMediaEditorStore.episodeIndex;
  const overrides = episodeMediaEditorStore.overrides;
  if (idx === null || !overrides) return null;
  const episode = episodeMediaEditorStore.episode;
  const mediaOverrides = buildEpisodeMediaOverrideDiffFor(
    overrides,
    episode,
    mediaSettings,
    episodeMediaEditorStore.audioTracks,
    episode ? getPreferredAudioLanguage(episode) : "",
  );
  const nextEpisodes = updateEpisodesMediaOverrides(episodes, idx, mediaOverrides, mediaNoteTypeId);
  if (mediaNoteTypeId !== "default" && mediaNoteTypeId !== initialMediaNoteTypeId) {
    saveActiveNoteTypeId(mediaNoteTypeId);
  }
  episodeMediaEditorStore.close();
  return nextEpisodes;
}
