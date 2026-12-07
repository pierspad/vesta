// @vitest-environment happy-dom
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { invokeCommand } from "$lib/services/tauriClient";
import {
  clearPendingSyncAnchorTimers,
  confirmCheckpointAnchor,
  lookupSubtitleById,
  type SyncAnchorHost,
} from "./syncAnchorActions";
import { prepareSyncMediaUrl } from "./syncMediaPlayback";
import type { SubtitleInfo, SyncStatus } from "./syncFormatters";

vi.mock("$lib/services/tauriClient", () => ({
  invokeCommand: vi.fn(),
}));

function makeStatus(overrides: Partial<SyncStatus> = {}): SyncStatus {
  return {
    is_loaded: true,
    srt_path: "/tmp/test.srt",
    video_path: "/tmp/test.mp3",
    total_subtitles: 10,
    anchor_count: 1,
    checked_count: 1,
    completion_percentage: 10,
    average_offset_ms: 0,
    suggested_next_id: 2,
    can_undo: true,
    can_redo: false,
    ...overrides,
  };
}

function makeSubtitle(id: number): SubtitleInfo {
  return {
    id,
    start_ms: 1000,
    end_ms: 2000,
    text: "Hello",
    synced_start_ms: 1000,
    synced_end_ms: 2000,
    offset_ms: 0,
    is_anchor: false,
  };
}

function createHost(overrides: Partial<SyncAnchorHost> = {}) {
  let active = true;
  let syncEditBusy = false;
  let wizardSubtitle: SubtitleInfo | null = makeSubtitle(5);
  let status: SyncStatus | null = makeStatus();

  const host: SyncAnchorHost & {
    setActive: (value: boolean) => void;
    getWizardSubtitle: () => SubtitleInfo | null;
  } = {
    get active() { return active; },
    setActive(value: boolean) { active = value; },
    getWizardSubtitle() { return wizardSubtitle; },
    get syncEditBusy() { return syncEditBusy; },
    showResetModal: false,
    get status() { return status; },
    totalPages: 1,
    pageSize: 50,
    currentPage: 1,
    anchors: [],
    manualAnchors: [],
    get wizardSubtitle() { return wizardSubtitle; },
    wizardHistory: [5],
    hasPlayableAudio: true,
    offsetAdjustment: 250,
    isNavigating: false,
    subtitleListElement: null,
    setStatus: vi.fn((next) => { status = next; }),
    setCurrentPage: vi.fn(),
    setSubtitles: vi.fn(),
    setAnchors: vi.fn(),
    setWizardSubtitle: vi.fn((next) => { wizardSubtitle = next; }),
    setWizardHistory: vi.fn(),
    setShowSaveSuggestion: vi.fn(),
    setConfirming: vi.fn((v) => { syncEditBusy = v; }),
    setChangingHistory: vi.fn(),
    setNavigating: vi.fn(),
    resetOffset: vi.fn(),
    seekToSubtitleStart: vi.fn(),
    scrollToSubtitle: vi.fn(),
    safePlayAudio: vi.fn().mockResolvedValue(true),
    pauseMedia: vi.fn(),
    closeContextMenu: vi.fn(),
    clearSingleClickTimer: vi.fn(),
    showSnackbar: vi.fn(),
    t: (key) => key,
    debug: vi.fn(),
    ...overrides,
  };
  return host;
}

describe("syncAnchorActions", () => {
  beforeEach(() => {
    vi.clearAllMocks();
    clearPendingSyncAnchorTimers();
  });

  afterEach(() => {
    clearPendingSyncAnchorTimers();
    vi.useRealTimers();
  });

  it("survives wizardSubtitle being nulled during confirmCheckpointAnchor awaits", async () => {
    const host = createHost();
    vi.mocked(invokeCommand).mockImplementation(async (cmd) => {
      if (cmd === "sync_add_anchor") {
        // Simulate mid-confirm reset clearing wizardSubtitle while await is in flight
        host.setWizardSubtitle(null);
        return makeStatus();
      }
      if (cmd === "sync_get_subtitles_range") return [makeSubtitle(5)];
      if (cmd === "sync_get_anchors") return [];
      if (cmd === "sync_get_subtitle") return makeSubtitle(5);
      throw new Error(`Unexpected command: ${cmd}`);
    });

    await expect(confirmCheckpointAnchor(host)).resolves.toBeUndefined();

    expect(invokeCommand).toHaveBeenCalledWith("sync_get_subtitle", { id: 5 });
    expect(host.showSnackbar).not.toHaveBeenCalled();
    expect(host.getWizardSubtitle()).toBeNull();
    expect(host.setConfirming).toHaveBeenLastCalledWith(false);
  });

  it("guards lookupSubtitleById against deactivation and clears pending scroll timers", async () => {
    vi.useFakeTimers();
    const host = createHost();
    vi.mocked(invokeCommand).mockImplementation(async (cmd) => {
      if (cmd === "sync_get_subtitle") return makeSubtitle(3);
      if (cmd === "sync_get_subtitles_range") return [makeSubtitle(3)];
      return null;
    });

    const goToSubtitleManual = vi.fn().mockResolvedValue(undefined);
    const clearInput = vi.fn();

    const lookupCtx = Object.assign(host, { goToSubtitleManual, clearInput });

    await lookupSubtitleById("3", lookupCtx);
    clearPendingSyncAnchorTimers();
    await vi.advanceTimersByTimeAsync(100);
    expect(host.scrollToSubtitle).not.toHaveBeenCalled();

    // Now deactivate while sync_get_subtitle is pending
    let resolveSub!: (sub: SubtitleInfo) => void;
    vi.mocked(invokeCommand).mockReturnValueOnce(
      new Promise<SubtitleInfo>((resolve) => {
        resolveSub = resolve;
      }),
    );
    const pendingLookup = lookupSubtitleById("4", lookupCtx);
    host.setActive(false);
    resolveSub(makeSubtitle(4));
    await pendingLookup;

    expect(goToSubtitleManual).toHaveBeenCalledTimes(1);
    expect(clearInput).toHaveBeenCalledTimes(1);
  });
});

describe("syncMediaPlayback", () => {
  it("encodes media server token and recovers after transient get_media_server_info failure", async () => {
    vi.mocked(invokeCommand)
      .mockResolvedValueOnce("/tmp/film.mp3")
      .mockRejectedValueOnce(new Error("server starting"))
      .mockResolvedValueOnce("/tmp/film.mp3")
      .mockResolvedValueOnce([9123, "tok+en/=="]);

    const opts = {
      setPreparing: vi.fn(),
      setAudioError: vi.fn(),
      showSnackbar: vi.fn(),
      t: (k: string) => k,
    };

    await expect(prepareSyncMediaUrl("/tmp/film.mp3", opts)).rejects.toThrow("server starting");
    expect(opts.setAudioError).toHaveBeenCalledWith("sync.errorLoadingAudio server starting");

    const url = await prepareSyncMediaUrl("/tmp/film.mp3", opts);
    expect(url).toBe("http://127.0.0.1:9123/media?path=%2Ftmp%2Ffilm.mp3&token=tok%2Ben%2F%3D%3D");
  });
});
