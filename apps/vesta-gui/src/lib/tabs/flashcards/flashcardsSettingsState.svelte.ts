import * as vestaConfig from "$lib/config/vestaConfig";
import { episodeMediaEditorStore } from "$lib/stores/episodeMediaEditorStore.svelte";
import type { CardFilterSettings } from "$lib/types/flashcardFilterTypes";
import type { EpisodeMediaOverrideKey, EpisodeMediaOverrides } from "$lib/types/flashcardMediaTypes";
import {
  ACTIVE_NOTE_TYPE_CHANGED_EVENT,
  listNoteTypes,
  loadLastUsedNoteTypeId,
  type NoteTypeDef,
} from "$lib/types/noteTypes";
import { resolveEpisodeNoteType } from "$lib/utils/episodeNoteType";
import { loadMediaSettings, saveMediaSettings, type MediaSettings } from "$lib/utils/mediaSettings";
import type { EpisodeEntry } from "$lib/utils/seriesFileMatching";
import type { GenerationRequirement } from "./FlashcardsFooterBar.svelte";
import {
  detectEpisodeLanguageCached,
  isEpisodeMediaOverrideChanged,
  isFontBannerDismissedPref,
  loadDefaultLanguagePref,
  persistFontBannerDismissal,
} from "./flashcardsEpisodes";
import {
  buildFlashcardNoteTypeOptions,
  enforceCardFilterCoherence,
  type CardFilterTracker,
  type NoteTypeOption,
} from "./flashcardsHelpers";

export const DEFAULT_FLASHCARDS_LANGUAGE_KEY = "vesta-default-flashcards-language";
export const DEFAULT_NATIVE_LANGUAGE_KEY = "vesta-default-native-language";
export const DEFAULT_TARGET_LANGUAGE_KEY = "vesta-default-target-language";
const VIDEO_HW_ACCEL_KEY = "vesta-video-hw-accel";

export type FlashcardsTranslateFn = (key: string, params?: Record<string, string | number>) => string;

function loadInitialVideoHwAccel(): string {
  try {
    return vestaConfig.getItem(VIDEO_HW_ACCEL_KEY) === "off" ? "off" : "auto";
  } catch {
    return "auto";
  }
}

export function computeGenerationRequirements(
  episodes: EpisodeEntry[],
  outputDir: string,
  t: FlashcardsTranslateFn,
): GenerationRequirement[] {
  const missing: GenerationRequirement[] = [];
  if (episodes.length === 0) {
    missing.push({
      panel: "files",
      label: t("flashcards.reqAddEpisode"),
    });
  } else if (episodes.some((ep) => !ep.targetSubsPath)) {
    missing.push({
      panel: "files",
      label: t("flashcards.reqSubsAllEpisodes"),
    });
  }
  if (!outputDir) {
    missing.push({
      panel: "files",
      label: `${t("flashcards.outputDir")}`,
    });
  }
  return missing;
}

/** Reactive controller owning media settings, card filters, note types, language detection, and font banner prefs. */
export class FlashcardsSettingsState {
  // Movie-mode media settings — same shape as EpisodeMediaOverrides so a
  // per-episode override is just a partial diff against this object.
  mediaSettings = $state<MediaSettings>(loadMediaSettings());
  // "auto" = GPU encoder when available (default), "off" = force libx264 (expert mode).
  // Not part of EpisodeMediaOverrides: it's a global preference, not overridable per-episode.
  videoHwAccel = $state<string>(loadInitialVideoHwAccel());

  cardFilters = $state<CardFilterSettings>({
    enabled: false,
    minChars: 8,
    maxChars: 120,
    minCharsEnabled: false,
    maxCharsEnabled: false,
    minDurationMs: 500,
    maxDurationMs: 8000,
    minDurationEnabled: false,
    maxDurationEnabled: false,
    pluginFilters: [],
    excludeDuplicates: false,
    excludeInAnki: false,
    combineSentences: false,
    continuationChars: ",、→",
  });

  noteTypeList = $state<NoteTypeDef[]>(listNoteTypes());
  fallbackNoteTypeId = $state(loadLastUsedNoteTypeId());
  noteTypeLanguage = $state("");
  subtitleLanguages = $state<Record<string, string | null>>({});
  dismissedFontBannerLang = $state<string | null>(null);

  // Tracks changes to snapshots / video clips toggles to enforce mutual exclusivity in APKG mode.
  private prevGenerateSnapshots = true;
  private prevGenerateVideoClips = false;
  private readonly cardFilterTracker: CardFilterTracker = {
    prevMinChars: undefined,
    prevMaxChars: undefined,
    prevMinDuration: undefined,
    prevMaxDuration: undefined,
  };
  private readonly languageRequests = new Map<string, Promise<string | null>>();

  constructor(
    private readonly getEpisodes: () => EpisodeEntry[] = () => [],
    private readonly onFontBannerPersisted?: () => void,
  ) {}

  loadInitialNoteTypeLanguage(): void {
    this.noteTypeLanguage = loadDefaultLanguagePref(DEFAULT_FLASHCARDS_LANGUAGE_KEY);
  }

  refreshNoteTypes = (): void => {
    this.noteTypeList = listNoteTypes();
  };

  reloadFallbackNoteTypeId(): void {
    this.fallbackNoteTypeId = loadLastUsedNoteTypeId();
  }

  getEpisodeNoteType = (
    ep: Pick<EpisodeEntry, "targetSubsPath" | "noteTypeId" | "detectedLanguage" | "subtitleLanguage">,
  ): NoteTypeDef => {
    return resolveEpisodeNoteType(
      { ...ep, detectedLanguage: this.subtitleLanguages[ep.targetSubsPath] || ep.detectedLanguage },
      this.noteTypeList,
      this.fallbackNoteTypeId,
    );
  };

  detectEpisodeLanguage = (path: string): Promise<string | null> => {
    return detectEpisodeLanguageCached(path, this.languageRequests, (resolvedPath, language) => {
      this.subtitleLanguages[resolvedPath] = language;
    });
  };

  getStudiedLanguagePreference = (episodes: EpisodeEntry[] = this.getEpisodes()): string => {
    const episode = episodes.find((ep) => ep.targetSubsPath);
    return (
      (episode ? this.getEpisodeNoteType(episode).language : "") ||
      this.noteTypeLanguage ||
      loadDefaultLanguagePref(DEFAULT_FLASHCARDS_LANGUAGE_KEY)
    );
  };

  getNativeLanguagePreference = (): string => {
    return (
      loadDefaultLanguagePref(DEFAULT_NATIVE_LANGUAGE_KEY) ||
      loadDefaultLanguagePref(DEFAULT_TARGET_LANGUAGE_KEY, "en")
    );
  };

  isFontBannerDismissed = (lang: string): boolean => {
    return isFontBannerDismissedPref(lang, this.dismissedFontBannerLang);
  };

  dismissFontBanner = (lang: string, permanent = false): void => {
    this.dismissedFontBannerLang = lang;
    if (permanent && persistFontBannerDismissal(lang)) {
      this.onFontBannerPersisted?.();
    }
  };

  getEpisodeMediaSettings = (ep: EpisodeEntry): Required<EpisodeMediaOverrides> => {
    return { ...this.mediaSettings, ...(ep.mediaOverrides || {}) };
  };

  getPreferredAudioLanguageCodeForEpisode = (
    ep: Pick<EpisodeEntry, "targetSubsPath" | "noteTypeId" | "detectedLanguage" | "subtitleLanguage">,
  ): string => {
    return this.getEpisodeNoteType(ep).language || this.noteTypeLanguage;
  };

  mediaOverrideClass = (key: EpisodeMediaOverrideKey): string => {
    const episode = episodeMediaEditorStore.episode;
    return isEpisodeMediaOverrideChanged(
      key,
      episodeMediaEditorStore.overrides,
      episode,
      this.mediaSettings,
      episodeMediaEditorStore.audioTracks,
      episode ? this.getPreferredAudioLanguageCodeForEpisode(episode) : "",
    )
      ? "media-override-glow"
      : "";
  };

  buildNoteTypeOptions(automaticEpisodeNoteType: NoteTypeDef, t: FlashcardsTranslateFn): NoteTypeOption[] {
    return buildFlashcardNoteTypeOptions(this.noteTypeList, automaticEpisodeNoteType, t);
  }

  persistVideoHwAccel(): void {
    try {
      vestaConfig.setItem(VIDEO_HW_ACCEL_KEY, this.videoHwAccel);
    } catch {
      /* storage unavailable */
    }
  }

  enforceApkgMediaExclusivity(effectiveExportFormat: string): void {
    if (effectiveExportFormat === "apkg") {
      if (this.mediaSettings.generateSnapshots && this.mediaSettings.generateVideoClips) {
        if (this.mediaSettings.generateSnapshots !== this.prevGenerateSnapshots) {
          this.mediaSettings.generateVideoClips = false;
        } else if (this.mediaSettings.generateVideoClips !== this.prevGenerateVideoClips) {
          this.mediaSettings.generateSnapshots = false;
        } else {
          this.mediaSettings.generateVideoClips = false;
        }
      }
    }
    this.prevGenerateSnapshots = this.mediaSettings.generateSnapshots;
    this.prevGenerateVideoClips = this.mediaSettings.generateVideoClips;
  }

  syncCardFilterCoherence(): void {
    enforceCardFilterCoherence(this.cardFilters, this.cardFilterTracker);
  }

  persistMediaSettings(): void {
    saveMediaSettings($state.snapshot(this.mediaSettings));
  }

  detectEpisodesLanguages(episodes: EpisodeEntry[]): void {
    const paths = [...new Set(episodes.map((ep) => ep.targetSubsPath).filter(Boolean))];
    void Promise.all(paths.map(this.detectEpisodeLanguage));
  }

  subscribeActiveNoteTypeChanged(): () => void {
    const handler = () => {
      this.fallbackNoteTypeId = loadLastUsedNoteTypeId();
    };
    window.addEventListener(ACTIVE_NOTE_TYPE_CHANGED_EVENT, handler);
    return () => {
      window.removeEventListener(ACTIVE_NOTE_TYPE_CHANGED_EVENT, handler);
    };
  }

  /** Registers component-scoped reactive effects; must be called during component initialization. */
  mountEffects(getEffectiveExportFormat: () => string): void {
    $effect(() => {
      this.persistVideoHwAccel();
    });
    $effect(() => {
      this.enforceApkgMediaExclusivity(getEffectiveExportFormat());
    });
    $effect(() => {
      this.syncCardFilterCoherence();
    });
    $effect(() => {
      this.persistMediaSettings();
    });
    $effect(() => {
      this.detectEpisodesLanguages(this.getEpisodes());
    });
    $effect(() => this.subscribeActiveNoteTypeChanged());
  }
}
