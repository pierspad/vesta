// @vitest-environment happy-dom
import { beforeEach, describe, expect, it, vi } from "vitest";
import * as vestaConfig from "$lib/config/vestaConfig";
import { episodeMediaEditorStore } from "$lib/stores/episodeMediaEditorStore.svelte";
import { defaultMediaSettings } from "$lib/utils/mediaSettings";
import type { EpisodeEntry } from "$lib/utils/seriesFileMatching";
import {
  DEFAULT_NATIVE_LANGUAGE_KEY,
  DEFAULT_TARGET_LANGUAGE_KEY,
  FlashcardsSettingsState,
} from "./flashcardsSettingsState.svelte";
import { openEpisodeMediaSettingsFlow } from "./flashcardsEpisodeActions";
import { invokeCommand } from "$lib/services/tauriClient";

vi.mock("$lib/services/tauriClient", () => ({
  invokeCommand: vi.fn(),
}));

describe("FlashcardsSettingsState", () => {
  beforeEach(() => {
    vestaConfig.removeItem(DEFAULT_NATIVE_LANGUAGE_KEY);
    vestaConfig.removeItem(DEFAULT_TARGET_LANGUAGE_KEY);
    episodeMediaEditorStore.close();
    vi.clearAllMocks();
  });

  it("defaults native language preference to 'en' when no preferences are stored", () => {
    const state = new FlashcardsSettingsState();
    expect(state.getNativeLanguagePreference()).toBe("en");
  });

  it("prefers explicit native language over target language fallback", () => {
    vestaConfig.setItem(DEFAULT_TARGET_LANGUAGE_KEY, "es");
    expect(new FlashcardsSettingsState().getNativeLanguagePreference()).toBe("es");

    vestaConfig.setItem(DEFAULT_NATIVE_LANGUAGE_KEY, "fr");
    expect(new FlashcardsSettingsState().getNativeLanguagePreference()).toBe("fr");
  });

  it("skips capturing baseline or mutating tracks if editor closed or switched mid-await", async () => {
    let resolveTracks!: (tracks: { index: number; language: string; title: string; codec: string }[]) => void;
    vi.mocked(invokeCommand).mockReturnValueOnce(
      new Promise((resolve) => {
        resolveTracks = resolve;
      }),
    );

    const ep1: EpisodeEntry = {
      id: 1,
      targetSubsPath: "/tmp/ep1.ja.srt",
      nativeSubsPath: "",
      mediaPath: "/tmp/ep1.mkv",
      mediaType: "video",
    };
    const ep2: EpisodeEntry = {
      id: 2,
      targetSubsPath: "/tmp/ep2.ja.srt",
      nativeSubsPath: "",
      mediaPath: "/tmp/ep2.mkv",
      mediaType: "video",
    };

    const flow = openEpisodeMediaSettingsFlow({
      idx: 0,
      episode: ep1,
      episodeDefaults: { ...defaultMediaSettings },
      preferredLanguage: "ja",
      onTrackError: vi.fn(),
    });

    // Switch the editor to a different episode at the same index while probing is in flight
    episodeMediaEditorStore.begin(0, ep2, { ...defaultMediaSettings });
    resolveTracks([{ index: 2, language: "ja", title: "Japanese", codec: "aac" }]);
    await flow;

    expect(episodeMediaEditorStore.audioTracks).toEqual([]);
    expect(episodeMediaEditorStore.overrides?.audioTrackIndex).toBeNull();
  });
});
