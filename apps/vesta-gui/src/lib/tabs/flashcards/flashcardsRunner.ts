import { mediaForMode } from "$lib/types/flashcardMediaTypes";
import { invokeCommand as invoke } from "$lib/services/tauriClient";
import { listen } from "@tauri-apps/api/event";
import { join } from "@tauri-apps/api/path";
import * as vestaConfig from "$lib/config/vestaConfig";
import { languages } from "$lib/config/languages";
import { CARD_TEMPLATES_UPDATED_EVENT, NOTE_TYPES_UPDATED_EVENT, type NoteTypeDef } from "$lib/types/noteTypes";
import type { CardFilterSettings } from "$lib/types/flashcardFilterTypes";
import type { MediaSettings } from "$lib/utils/mediaSettings";
import { buildFlashcardConfig } from "$lib/utils/flashcardConfig";
import { runFlashcardSeries } from "$lib/workflows/flashcardSeries";
import { guardedOpen, guardedSave } from "$lib/utils/dialogGuard";
import { getFileName } from "$lib/utils/models";
import { deriveDeckNameFromFile, type EpisodeEntry } from "$lib/utils/seriesFileMatching";
import { defaultOutputDirectory } from "$lib/utils/defaultOutputDirectory";
import { ankiStore } from "$lib/stores/ankiStore.svelte";
import { generationStore } from "$lib/stores/generationStore.svelte";
import { previewStore } from "$lib/stores/previewStore.svelte";
import { snackbar } from "$lib/stores/snackbarStore.svelte";
import { errorMessage } from "$lib/utils/errorMessage";

export const OUTPUT_DIR_KEY = "vesta-last-output-dir";

export async function loadInitialFlashcardsOutputDir(): Promise<string> {
  let outputDir = "";
  try {
    const savedDir = vestaConfig.getItem(OUTPUT_DIR_KEY);
    if (savedDir) {
      const exists = await invoke<boolean>("flashcard_check_dir_exists", { path: savedDir });
      if (exists) outputDir = savedDir;
      else vestaConfig.removeItem(OUTPUT_DIR_KEY);
    }
  } catch {
    /* storage unavailable */
  }
  if (!outputDir) {
    try {
      outputDir = await defaultOutputDirectory();
    } catch {
      /* no default directory */
    }
  }
  return outputDir;
}

export async function loadInitialFlashcardsCpuCores(): Promise<void> {
  try {
    generationStore.systemCpuCount = await invoke<number>("flashcard_get_cpu_count");
    const startupMaxCores = Math.max(2, generationStore.systemCpuCount - 1);
    const savedCores = vestaConfig.getItem("vesta_cpu_cores");
    generationStore.cpuCores = savedCores ? parseInt(savedCores) : startupMaxCores;
  } catch {
    generationStore.systemCpuCount = 4;
    const savedCores = vestaConfig.getItem("vesta_cpu_cores");
    generationStore.cpuCores = savedCores
      ? parseInt(savedCores)
      : Math.max(2, generationStore.systemCpuCount - 1);
  }
}

export async function maybeAutoImportApkgToAnki(
  apkgPath: string,
  t: (key: string, params?: Record<string, string | number>) => string,
): Promise<void> {
  const url = ankiStore.url;
  if (!(await ankiStore.checkConnection(true))) {
    if (generationStore.exportFormat === "anki") {
      const fallbackUpper = generationStore.fallbackFormat.toUpperCase();
      const msg = t("flashcards.ankiNotRunningFallback", { format: fallbackUpper });
      generationStore.addLog(`ℹ ${msg}`, "info");
      snackbar.show(msg, "info");
    }
    return;
  }

  try {
    await invoke("ankiconnect_import_package", { path: apkgPath, url });
    generationStore.addLog(t("flashcards.ankiAutoImportSuccess"), "success");
    snackbar.show(t("flashcards.ankiAutoImportSuccess"), "success");
  } catch (e) {
    generationStore.addLog(`${t("flashcards.ankiAutoImportFailed")}: ${errorMessage(e)}`, "warning");
  }
}

export function subscribeFlashcardProgressEvents({
  isActive,
  isCancelled,
  getSeriesProgress,
  translate,
}: {
  isActive: () => boolean;
  isCancelled: () => boolean;
  getSeriesProgress: () => { current: number; total: number };
  translate: (key: string, params?: Record<string, string | number>) => string;
}): Promise<() => void> {
  return listen<{
    stage: string;
    message: string;
    current: number;
    total: number;
    percentage: number;
    params: Record<string, string>;
  }>("flashcard-progress", (event) => {
    if (!generationStore.isBusy || isCancelled()) return;
    const p = event.payload;
    const translated = translate(p.message, p.params || {});
    const { current, total } = getSeriesProgress();

    if (total > 0) {
      generationStore.progress = Math.round(((current - 1) * 100) / total + p.percentage / total);
      generationStore.progressMessage = `[Ep. ${current}/${total}] ${translated}`;
    } else {
      generationStore.progress = Math.round(p.percentage);
      generationStore.progressMessage = translated;
    }

    generationStore.progressStage = p.stage;
    generationStore.phaseProgress =
      p.stage === "optimizing" && p.params?.percent ? Number(p.params.percent) : null;
    if (p.stage !== "done") {
      generationStore.addLog(generationStore.progressMessage, "progress", undefined, p.message);
    }
  }).then((fn) => {
    if (!isActive()) {
      fn();
      return () => {};
    }
    return fn;
  });
}

export function buildFirstEpisodeFlashcardConfig({
  ep,
  outputDir,
  cardFilters,
  mediaSettings,
  videoHwAccel,
  activeNoteType,
  getEpisodeNoteType,
  targetLanguage,
}: {
  ep: EpisodeEntry | undefined;
  outputDir: string;
  cardFilters: CardFilterSettings;
  mediaSettings: MediaSettings;
  videoHwAccel: string;
  activeNoteType: NoteTypeDef;
  getEpisodeNoteType: (ep: Pick<EpisodeEntry, "targetSubsPath" | "noteTypeId" | "detectedLanguage" | "subtitleLanguage">) => NoteTypeDef;
  targetLanguage: string;
}) {
  return buildFlashcardConfig({
    targetSubsPath: ep?.targetSubsPath || "",
    nativeSubsPath: ep?.nativeSubsPath || null,
    videoPath: ep?.mediaType === "video" ? ep.mediaPath : null,
    audioPath: ep?.mediaType === "audio" ? ep.mediaPath : null,
    outputDir,
    cardFilters,
    media: mediaSettings,
    generateAudio: mediaSettings.generateAudio,
    generateSnapshots: mediaSettings.generateSnapshots,
    generateVideoClips: mediaSettings.generateVideoClips,
    audioTrackIndex: mediaSettings.audioTrackIndex,
    videoHwAccel,
    deckName: ep ? deriveDeckNameFromFile(ep) : "",
    episodeNumber: 1,
    exportFormat: generationStore.effectiveExportFormat,
    noteType: ep ? getEpisodeNoteType(ep) : activeNoteType,
    automaticNoteType: false,
    cpuCores: generationStore.effectiveCpuCores,
    targetLanguage,
    dictionaryLookup: ankiStore.dictionaryLookup,
    autoCardFont: ankiStore.autoCardFont,
    embedCardFont: ankiStore.embedCardFont,
  });
}

export function setupFlashcardsWindowSubscriptions({
  defaultLanguageKey,
  getLayoutHost,
  onNoteTypesChanged,
  onLanguageDefaultChanged,
  onLayoutWidthChanged,
}: {
  defaultLanguageKey: string;
  getLayoutHost: () => HTMLElement | null;
  onNoteTypesChanged: () => void;
  onLanguageDefaultChanged: (code: string) => void;
  onLayoutWidthChanged: (width: number) => void;
}): () => void {
  const handleLanguageDefaultsUpdated = () => {
    try {
      const code = vestaConfig.getItem(defaultLanguageKey);
      if (code && languages.some((l) => l.code === code)) {
        onLanguageDefaultChanged(code);
      }
    } catch {
      /* storage unavailable */
    }
  };

  const updateLayoutWidth = () => {
    const hostWidth = getLayoutHost()?.getBoundingClientRect().width;
    onLayoutWidthChanged(hostWidth && hostWidth > 0 ? Math.round(hostWidth) : window.innerWidth);
  };

  const resizeObserver =
    typeof ResizeObserver !== "undefined" ? new ResizeObserver(updateLayoutWidth) : null;
  const host = getLayoutHost();
  if (resizeObserver && host) resizeObserver.observe(host);

  window.addEventListener(NOTE_TYPES_UPDATED_EVENT, onNoteTypesChanged);
  window.addEventListener(CARD_TEMPLATES_UPDATED_EVENT, onNoteTypesChanged);
  window.addEventListener("vesta-language-defaults-updated", handleLanguageDefaultsUpdated);
  window.addEventListener("resize", updateLayoutWidth);
  updateLayoutWidth();

  return () => {
    window.removeEventListener(NOTE_TYPES_UPDATED_EVENT, onNoteTypesChanged);
    window.removeEventListener(CARD_TEMPLATES_UPDATED_EVENT, onNoteTypesChanged);
    window.removeEventListener("vesta-language-defaults-updated", handleLanguageDefaultsUpdated);
    window.removeEventListener("resize", updateLayoutWidth);
    resizeObserver?.disconnect();
  };
}

export async function checkFfmpegAvailable(): Promise<boolean> {
  try {
    return await invoke<boolean>("flashcard_check_deps");
  } catch {
    return false;
  }
}

export async function selectFlashcardsOutputDir(
  t: (key: string, params?: Record<string, string | number>) => string,
): Promise<string | null> {
  const selected = await guardedOpen({ directory: true });
  if (!selected) return null;
  const dir = selected as string;
  vestaConfig.setItem(OUTPUT_DIR_KEY, dir);
  generationStore.addLog(`${t("flashcards.outputDirSet")}`, "output", dir);
  return dir;
}

export async function exportDuelingForEpisode({
  ep,
  fromPreview = false,
  outputDir,
  cardFilters,
  mediaSettings,
  easyMode = false,
  videoHwAccel,
  activeNoteType,
  getEpisodeNoteType,
  targetLanguage,
  t,
  isExporting,
  setExporting,
}: {
  ep: EpisodeEntry | undefined;
  fromPreview?: boolean;
  outputDir: string;
  cardFilters: CardFilterSettings;
  mediaSettings: MediaSettings;
  easyMode?: boolean;
  videoHwAccel: string;
  activeNoteType: NoteTypeDef;
  getEpisodeNoteType: (ep: Pick<EpisodeEntry, "targetSubsPath" | "noteTypeId" | "detectedLanguage" | "subtitleLanguage">) => NoteTypeDef;
  targetLanguage: string;
  t: (key: string, params?: Record<string, string | number>) => string;
  isExporting: () => boolean;
  setExporting: (value: boolean) => void;
}): Promise<void> {
  if (generationStore.isBusy || !ep?.targetSubsPath || !ep?.nativeSubsPath || isExporting()) return;
  const baseName = (deriveDeckNameFromFile(ep) || "dueling").replace(/[\\/:*?"<>|]/g, "_");
  const defaultFilename = `${baseName}.dueling.ass`;
  const defaultPath = outputDir ? await join(outputDir, defaultFilename) : defaultFilename;
  const selected = await guardedSave({
    defaultPath,
    filters: [
      { name: "ASS Subtitles", extensions: ["ass"] },
      { name: "SRT Subtitles", extensions: ["srt"] },
    ],
  });
  if (!selected || generationStore.isBusy) return;

  const format = selected.toLowerCase().endsWith(".srt") ? "srt" : "ass";
  const config = buildFirstEpisodeFlashcardConfig({
    ep,
    outputDir,
    cardFilters,
    mediaSettings: mediaForMode({ ...mediaSettings, ...ep.mediaOverrides }, easyMode),
    videoHwAccel,
    activeNoteType,
    getEpisodeNoteType,
    targetLanguage,
  });
  if (fromPreview) {
    await previewStore.applyOverrides(config);
  }

  setExporting(true);
  try {
    if (cardFilters.excludeInAnki) {
      config.filters.excluded_sentence_hashes = await ankiStore.sentenceHashes(config.field_names.expression);
    }
    const result = await invoke<{
      output_path: string;
      format: "ass" | "srt";
      line_count: number;
      matched_count: number;
    }>("flashcard_export_dueling", {
      config,
      options: {
        format,
        output_path: selected,
        target_first: true,
        include_unmatched: true,
      },
    });
    const msg = t("flashcards.duelingExported", {
      count: result.line_count,
      file: getFileName(result.output_path),
    });
    generationStore.addLog(msg, "output", result.output_path);
    snackbar.show(msg, "success");
  } catch (e) {
    const msg = errorMessage(e);
    generationStore.error = msg;
    snackbar.show(msg, "error");
  } finally {
    setExporting(false);
  }
}

export async function runFlashcardsGenerationFlow({
  episodes,
  subtitleLanguages,
  outputDir,
  cardFilters,
  mediaSettings,
  easyMode = false,
  videoHwAccel,
  activeNoteType,
  automaticNoteType,
  getEpisodeNoteType,
  detectEpisodeLanguage,
  getPreferredAudioLanguageCodeForEpisode,
  getStudiedLanguagePreference,
  pickAudioTrackIndex,
  t,
  isCancelled,
  resetCancel,
  canRunFlashcards,
  onMissingRequirements,
  setEpisodeProgress,
}: {
  episodes: EpisodeEntry[];
  subtitleLanguages: Record<string, string | null>;
  outputDir: string;
  cardFilters: CardFilterSettings;
  mediaSettings: MediaSettings;
  easyMode?: boolean;
  videoHwAccel: string;
  activeNoteType: NoteTypeDef;
  automaticNoteType: boolean;
  getEpisodeNoteType: (ep: Pick<EpisodeEntry, "targetSubsPath" | "noteTypeId" | "detectedLanguage" | "subtitleLanguage">) => NoteTypeDef;
  detectEpisodeLanguage: (path: string) => Promise<string | null>;
  getPreferredAudioLanguageCodeForEpisode: (ep: Pick<EpisodeEntry, "targetSubsPath" | "noteTypeId" | "detectedLanguage" | "subtitleLanguage">) => string;
  getStudiedLanguagePreference: () => string;
  pickAudioTrackIndex: (ep: EpisodeEntry, language: string) => Promise<number | null>;
  t: (key: string, params?: Record<string, string | number>) => string;
  isCancelled: () => boolean;
  resetCancel: () => void;
  canRunFlashcards: boolean;
  onMissingRequirements: () => void;
  setEpisodeProgress: (current: number, total: number) => void;
}): Promise<void> {
  if (generationStore.isBusy || previewStore.loading) return;
  resetCancel();
  if (!canRunFlashcards) {
    onMissingRequirements();
    generationStore.error = t("flashcards.requiredFieldsMissing");
    return;
  }

  const run = generationStore.operation.begin();
  if (!run) return;
  try {
    await Promise.all(episodes.map((ep) => detectEpisodeLanguage(ep.targetSubsPath)));
    if (isCancelled()) return;
    await runFlashcardSeries({
      generationStore,
      episodes: episodes.map((ep) => ({
        ...ep,
        detectedLanguage: subtitleLanguages[ep.targetSubsPath] || ep.detectedLanguage,
      })),
      t,
      getEpisodeNoteType,
      outputDir,
      cardFilters,
      videoHwAccel,
      activeNoteType,
      automaticNoteType,
      ankiStore: {
        sentenceHashes: (field) => ankiStore.sentenceHashes(field),
        dictionaryLookup: ankiStore.dictionaryLookup,
        autoCardFont: ankiStore.autoCardFont,
        embedCardFont: ankiStore.embedCardFont,
      },
      previewStore,
      getEpisodeMediaSettings: (episode) => mediaForMode({
        ...mediaSettings,
        ...episode.mediaOverrides,
      }, easyMode),
      getAudioTrackLanguageForEpisode: getPreferredAudioLanguageCodeForEpisode,
      pickAudioTrackIndexForEpisode: pickAudioTrackIndex,
      getStudiedLanguagePreference,
      maybeAutoImportToAnki: (apkgPath) => maybeAutoImportApkgToAnki(apkgPath, t),
      invoke,
      isCancelled,
      setEpisodeProgress,
    });
  } finally {
    run.finish();
  }
}

export async function cancelFlashcardsGeneration(
  setCancelRequested: (value: boolean) => void,
  t: (key: string, params?: Record<string, string | number>) => string,
): Promise<void> {
  if (!generationStore.isBusy || generationStore.operation.cancelRequested) return;
  setCancelRequested(true);
  try {
    if (!(await generationStore.operation.cancel(() => invoke("flashcard_cancel")))) return;
    generationStore.addLog(`${t("flashcards.cancelled")}`, "warning");
  } catch (e) {
    setCancelRequested(false);
    generationStore.addLog(`${t("sync.cancelFailed")} — ${errorMessage(e)}`, "error");
    snackbar.show(errorMessage(e), "error");
  }
}

