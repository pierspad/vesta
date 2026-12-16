// @vitest-environment happy-dom
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { createRawSnippet, mount, tick, unmount } from "svelte";

const mocks = vi.hoisted(() => ({
  invoke: vi.fn<(cmd: string) => Promise<unknown>>(async (cmd: string) => {
    if (cmd === "flashcard_list_fonts" || cmd === "ocr_list_models" || cmd === "transcribe_list_models") return [];
    if (cmd === "transcribe_addons_status") return { ffmpeg_ready: true, vad_ready: false, vad_models: [] };
    if (cmd === "setup_media_status") return { ready: true, download_bytes: 0 };
    if (cmd === "flashcard_get_cpu_count") return 4;
    if (cmd === "flashcard_get_total_memory_mb") return 8192;
    return null;
  }),
  rawInvoke: vi.fn<(cmd: string) => Promise<unknown>>(),
  save: vi.fn(),
  open: vi.fn(),
  copy: vi.fn().mockResolvedValue(true),
}));

vi.mock("$lib/services/tauriClient", () => ({
  invokeCommand: mocks.invoke,
}));
vi.mock("@tauri-apps/api/core", () => ({
  invoke: mocks.rawInvoke,
}));
vi.mock("$lib/utils/dialogGuard", () => ({
  guardedOpen: mocks.open,
  guardedSave: mocks.save,
}));
vi.mock("$lib/utils/clipboard", () => ({
  writeClipboard: mocks.copy,
}));
vi.mock("@tauri-apps/api/event", () => ({
  listen: vi.fn().mockResolvedValue(() => {}),
}));
vi.mock("@tauri-apps/plugin-fs", () => ({
  readTextFile: vi.fn().mockResolvedValue("{}"),
  writeTextFile: vi.fn().mockResolvedValue(undefined),
}));

import AnkiSettingsPanel from "./AnkiSettingsPanel.svelte";
import ApiKeysCard from "./ApiKeysCard.svelte";
import DiagnosticsSettingsPanel from "./DiagnosticsSettingsPanel.svelte";
import IttSettingsPanel from "./IttSettingsPanel.svelte";
import McpSettingsCard from "$lib/components/McpSettingsCard.svelte";
import OverviewSettingsPanel from "./OverviewSettingsPanel.svelte";
import SupportLogsPanel from "./SupportLogsPanel.svelte";
import WhisperSettingsPanel from "./WhisperSettingsPanel.svelte";
import { aiStore } from "$lib/stores/aiStore.svelte";
import { cpuRamStore } from "$lib/stores/cpuRamStore.svelte";
import { diagnosticsStore } from "$lib/stores/diagnosticsStore.svelte";
import { uiMode } from "$lib/stores/uiModeStore.svelte";
import { whisperModelsStore } from "$lib/stores/whisperModelsStore.svelte";
import * as vestaConfig from "$lib/config/vestaConfig";
import { readTextFile } from "@tauri-apps/plugin-fs";

const mounted: ReturnType<typeof mount>[] = [];
const sCopy = (key: string) => key;

function targetEl() {
  const el = document.createElement("div");
  document.body.append(el);
  return el;
}

async function settle(turns = 6) {
  for (let i = 0; i < turns; i++) {
    await Promise.resolve();
    await tick();
  }
}

beforeEach(() => {
  vi.clearAllMocks();
  const handleSupport = async (cmd: string) => {
    if (cmd === "support_log_status" || cmd === "support_log_start" || cmd === "support_log_stop") {
      return { recording: cmd === "support_log_start", path: "/tmp/vesta-support.jsonl", lines: [] };
    }
    if (cmd === "support_log_export") return "/tmp/exported.jsonl";
    return null;
  };
  mocks.rawInvoke.mockImplementation(handleSupport);
  mocks.invoke.mockImplementation(async (cmd: string) => {
    if (cmd === "get_system_diagnostics") {
      return {
        os: "linux",
        arch: "x86_64",
        compute_backend: "vulkan",
        gpu_compiled: true,
        gpu_device: "Mock GPU",
        ffmpeg_available: true,
        video_encoder: "libx264",
        hardware_video_encoder: false,
        gstreamer_available: true,
        gstreamer_h264: true,
        gstreamer_h265: true,
      };
    }
    if (cmd.startsWith("support_log_")) return handleSupport(cmd);
    if (cmd === "ankiconnect_ping") return 6;
    if (cmd === "ankiconnect_deck_names") return ["Default"];
    if (cmd === "ocr_list_models") return [];
    if (cmd === "transcribe_list_models") return [{ id: "tiny", name: "Tiny", size_mb: 75, downloaded: false }];
    if (cmd === "transcribe_addons_status") return { ffmpeg_ready: true, vad_ready: false, vad_models: [] };
    if (cmd === "setup_media_status") return { ready: true, download_bytes: 0 };
    if (cmd === "flashcard_list_fonts") {
      return [{ id: "noto-sans", name: "Noto Sans", language: "en", downloaded: false, file_name: "NotoSans.ttf" }];
    }
    if (cmd === "flashcard_get_cpu_count") return 4;
    if (cmd === "flashcard_get_total_memory_mb") return 8192;
    if (cmd === "get_mcp_cli_info") {
      return {
        command: "/opt/vesta/vesta-cli",
        bundled: true,
        default_read_root: "/media/shows",
        default_output_root: "/media/decks",
      };
    }
    return null;
  });
  mocks.copy.mockResolvedValue(true);
});

afterEach(async () => {
  aiStore.killSwitchActive = false;
  uiMode.expertMode = false;
  cpuRamStore.systemCpuCount = 4;
  cpuRamStore.systemTotalMemoryMb = 8192;
  diagnosticsStore.data = null;
  vestaConfig.removeItem("whisper-bench-telemetry");
  whisperModelsStore.reinit();
  for (const component of mounted.splice(0)) {
    await unmount(component);
  }
  document.body.replaceChildren();
});

describe("Settings panels", () => {
  it("ApiKeysCard masks keys and dispatches add/edit callbacks", async () => {
    const onAddKey = vi.fn();
    const target = targetEl();
    mounted.push(
      mount(ApiKeysCard, {
        target,
        props: {
          title: "Saved API Keys",
          addButtonLabel: "Add Provider",
          defaultProvider: "google",
          apiKeys: [
            {
              id: "k1",
              name: "My Gemini",
              apiType: "google",
              apiKey: "AIzaSecret1234567890",
              isDefault: true,
            },
          ],
          onAddKey,
          onEditKey: vi.fn(),
          onDeleteKey: vi.fn(),
          onSetDefault: vi.fn(),
        },
      }),
    );
    await tick();

    expect(target.textContent).toContain("My Gemini");
    expect(target.textContent).not.toContain("AIzaSecret1234567890");
    const addBtn = Array.from(target.querySelectorAll<HTMLButtonElement>("button")).find((b) =>
      b.textContent?.includes("Add Provider"),
    )!;
    addBtn.click();
    expect(onAddKey).toHaveBeenCalledWith("google");
  });

  it("DiagnosticsSettingsPanel refreshes and renders system diagnostics and SupportLogsPanel", async () => {
    const target = targetEl();
    mounted.push(mount(DiagnosticsSettingsPanel, { target }));
    await settle();

    expect(mocks.invoke).toHaveBeenCalledWith("get_system_diagnostics");
    expect(target.textContent).toContain("linux");
    expect(target.textContent).toContain("Mock GPU");
  });

  it("SupportLogsPanel toggles recording via support_log_start IPC", async () => {
    const target = targetEl();
    mounted.push(mount(SupportLogsPanel, { target }));
    await settle();

    const recordBtn = target.querySelector<HTMLButtonElement>("button")!;
    recordBtn.click();
    await settle();
    expect(mocks.rawInvoke).toHaveBeenCalledWith("support_log_start");
  });

  it("AnkiSettingsPanel renders note type templates and field definitions", async () => {
    const target = targetEl();
    mounted.push(mount(AnkiSettingsPanel, { target, props: { s: sCopy } }));
    await settle();

    expect(target.textContent).toContain("{{Expression}}");
    expect(target.textContent).toContain("{{Meaning}}");
  });

  it("OverviewSettingsPanel renders snippet content, MCP card, and hides MCP card when AI Kill Switch is active", async () => {
    const defaultLanguagesCard = createRawSnippet(() => ({
      render: () => `<div data-default-langs="1">Default Languages Slot</div>`,
    }));
    const target = targetEl();
    mounted.push(mount(OverviewSettingsPanel, { target, props: { defaultLanguagesCard } }));
    await settle();

    expect(target.querySelector('[data-default-langs="1"]')).not.toBeNull();
    expect(target.querySelector("#settings-mcp-card")).not.toBeNull();

    aiStore.killSwitchActive = true;
    await settle();
    expect(target.querySelector("#settings-mcp-card")).toBeNull();
  });

  it("McpSettingsCard resolves CLI info, updates folders, and copies valid MCP JSON", async () => {
    const target = targetEl();
    mounted.push(mount(McpSettingsCard, { target }));
    await settle();

    expect(target.querySelector("textarea")!.readOnly).toBe(true);
    expect(target.querySelectorAll(".code-editor-line").length).toBeGreaterThan(1);
    const snippet = target.querySelector("textarea")!.value;
    const parsed = JSON.parse(snippet);
    expect(parsed).toEqual({
      mcpServers: {
        vesta: {
          command: "/opt/vesta/vesta-cli",
          args: ["mcp", "--read-root", "/media/shows", "--output-root", "/media/decks"],
        },
      },
    });

    mocks.open.mockResolvedValueOnce("/custom/anime");
    const chooseButtons = Array.from(target.querySelectorAll<HTMLButtonElement>("button")).filter((b) =>
      b.textContent?.includes("Choose folder"),
    );
    expect(chooseButtons).toHaveLength(2);
    chooseButtons[0].click();
    await settle();

    const updated = JSON.parse(target.querySelector("textarea")!.value);
    expect(updated.mcpServers.vesta.args[2]).toBe("/custom/anime");

    const buttons = target.querySelectorAll<HTMLButtonElement>('#settings-mcp-card button[aria-label="Copy"]');
    expect(buttons).toHaveLength(1);
    const copyBtn = buttons[0];
    copyBtn.click();
    await settle();
    expect(mocks.copy).toHaveBeenCalledTimes(1);
    expect(mocks.copy.mock.calls[0][0]).toContain('"/custom/anime"');
  });

  it("IttSettingsPanel renders Vision endpoints and priority tiers", async () => {
    const target = targetEl();
    mounted.push(
      mount(IttSettingsPanel, {
        target,
        props: {
          active: true,
          s: sCopy,
          apiKeys: [],
          highlightedModelId: null,
          onAddKey: vi.fn(),
          onEditKey: vi.fn(),
          onDeleteKey: vi.fn(),
          onSetDefault: vi.fn(),
        },
      }),
    );
    await settle();

    expect(target.querySelector("#itt-endpoints")).not.toBeNull();
    expect(target.querySelector("#itt-tiers")).not.toBeNull();
  });

  it("WhisperSettingsPanel renders Whisper endpoints and model list", async () => {
    const target = targetEl();
    mounted.push(
      mount(WhisperSettingsPanel, {
        target,
        props: {
          s: sCopy,
          apiKeys: [],
          onAddKey: vi.fn(),
          onEditKey: vi.fn(),
          onDeleteKey: vi.fn(),
          onSetDefault: vi.fn(),
          highlightedModelId: null,
        },
      }),
    );
    await settle();

    expect(target.textContent).toBeTruthy();
  });

  it("OverviewSettingsPanel rejects non-object or malformed settings imports without mutating config", async () => {
    const defaultLanguagesCard = createRawSnippet(() => ({
      render: () => `<div>Langs</div>`,
    }));
    const replaceAllSpy = vi.spyOn(vestaConfig, "replaceAll");
    const target = targetEl();
    mounted.push(mount(OverviewSettingsPanel, { target, props: { defaultLanguagesCard } }));
    await settle();

    const importBtn = Array.from(target.querySelectorAll<HTMLButtonElement>("button")).find((b) =>
      b.textContent?.includes("Import"),
    )!;

    for (const badPayload of [
      { format: "vesta-settings", version: 1, settings: "not-an-object" },
      { format: "vesta-settings", version: 1, settings: ["array"] },
      { format: "vesta-settings", version: 1, settings: null },
      { format: "vesta-settings", version: 1, settings: { key: 123 } },
    ]) {
      mocks.open.mockResolvedValueOnce("/tmp/invalid-settings.json");
      vi.mocked(readTextFile).mockResolvedValueOnce(JSON.stringify(badPayload));
      importBtn.click();
      await settle();
      expect(replaceAllSpy).not.toHaveBeenCalled();
      expect(target.textContent).toContain("Could not import settings");
    }
  });

  it("OverviewSettingsPanel avoids NaN tick percentages on 1-core and 0-RAM hardware", async () => {
    const defaultLanguagesCard = createRawSnippet(() => ({
      render: () => `<div>Langs</div>`,
    }));
    uiMode.expertMode = true;
    cpuRamStore.systemCpuCount = 1;
    cpuRamStore.systemTotalMemoryMb = 0;

    const target = targetEl();
    mounted.push(mount(OverviewSettingsPanel, { target, props: { defaultLanguagesCard } }));
    await settle();

    expect(target.innerHTML).not.toContain("NaN");
  });

  it("WhisperSettingsPanel renders recommendation card from diagnostics fallback and updates on CSV/JSON import & clear", async () => {
    const baseImpl = mocks.invoke.getMockImplementation()!;
    mocks.invoke.mockImplementation(async (cmd: string) => {
      if (cmd === "transcribe_addons_status") {
        return {
          vad_models: [],
          gpu_supported: true,
          gpu_backend: "vulkan",
          bench_telemetry: null,
        };
      }
      return baseImpl(cmd);
    });

    const target = targetEl();
    mounted.push(
      mount(WhisperSettingsPanel, {
        target,
        props: {
          s: sCopy,
          apiKeys: [],
          onAddKey: vi.fn(),
          onEditKey: vi.fn(),
          onDeleteKey: vi.fn(),
          onSetDefault: vi.fn(),
          highlightedModelId: null,
        },
      }),
    );
    await settle();

    // Diagnostics fallback -> Vulkan GPU (Mock GPU from get_system_diagnostics)
    const card = target.querySelector("#whisper-bench-recommendation")!;
    expect(card).not.toBeNull();
    expect(card.querySelector('[data-testid="whisper-bench-tier-badge"]')?.textContent).toContain("Vulkan GPU");
    expect(card.querySelector('[data-testid="whisper-bench-source"]')?.textContent).toContain("Hardware diagnostics");

    // Import CSV recommending Local CPU (>= 1.0x)
    const cpuCsv = [
      "variant,backend,vad,model,wall_seconds,audio_seconds,realtime_factor,subtitle_count,detected_language,status,error",
      '"cpu","cpu","false","small","20.0","60.0","3.0","15","en","ok",""',
    ].join("\n");
    mocks.open.mockResolvedValueOnce("/tmp/whisper-bench-results.csv");
    vi.mocked(readTextFile).mockResolvedValueOnce(cpuCsv);
    const importBtn = Array.from(card.querySelectorAll<HTMLButtonElement>("button")).find((b) =>
      b.textContent?.includes("Import (CSV/JSON)"),
    )!;
    importBtn.click();
    await settle();

    expect(card.querySelector('[data-testid="whisper-bench-tier-badge"]')?.textContent).toContain("Local CPU");
    expect(card.querySelector('[data-testid="whisper-bench-source"]')?.textContent).toContain("Imported benchmark");
    expect(card.textContent).toContain("CPU");
    expect(card.textContent).toContain("3.00x");

    // Import JSON recommending Cloud STT (RTF < 1.0)
    const slowJson = {
      schema_version: 1,
      model: "medium",
      rows: [
        {
          variant: "cpu",
          backend: "cpu",
          vad: false,
          model: "medium",
          wall_seconds: 120,
          audio_seconds: 60,
          realtime_factor: 0.5,
          status: "ok",
        },
      ],
    };
    mocks.open.mockResolvedValueOnce("/tmp/whisper-bench-telemetry.json");
    vi.mocked(readTextFile).mockResolvedValueOnce(JSON.stringify(slowJson));
    importBtn.click();
    await settle();

    expect(card.querySelector('[data-testid="whisper-bench-tier-badge"]')?.textContent).toContain("Cloud STT");
    expect(card.textContent).toContain("0.50x");

    // Clear imported -> reverts to diagnostics fallback
    const clearBtn = Array.from(card.querySelectorAll<HTMLButtonElement>("button")).find((b) =>
      b.textContent?.includes("Clear imported"),
    )!;
    clearBtn.click();
    await settle();

    expect(card.querySelector('[data-testid="whisper-bench-tier-badge"]')?.textContent).toContain("Vulkan GPU");
    expect(card.querySelector('[data-testid="whisper-bench-source"]')?.textContent).toContain("Hardware diagnostics");
  });

  it("WhisperSettingsPanel renders Vulkan GPU recommendation with VAD hint from cached bench_telemetry", async () => {
    const baseImpl = mocks.invoke.getMockImplementation()!;
    mocks.invoke.mockImplementation(async (cmd: string) => {
      if (cmd === "transcribe_addons_status") {
        return {
          vad_models: [],
          gpu_supported: true,
          gpu_backend: "vulkan",
          bench_telemetry: {
            schema_version: 1,
            model: "small",
            rows: [
              {
                variant: "vulkan",
                backend: "vulkan",
                vad: false,
                model: "small",
                wall_seconds: 15,
                audio_seconds: 60,
                realtime_factor: 4.0,
                status: "ok",
              },
              {
                variant: "vulkan+vad",
                backend: "vulkan",
                vad: true,
                model: "small",
                wall_seconds: 10,
                audio_seconds: 60,
                realtime_factor: 6.0,
                status: "ok",
              },
            ],
          },
        };
      }
      return baseImpl(cmd);
    });

    const target = targetEl();
    mounted.push(
      mount(WhisperSettingsPanel, {
        target,
        props: {
          s: sCopy,
          apiKeys: [],
          onAddKey: vi.fn(),
          onEditKey: vi.fn(),
          onDeleteKey: vi.fn(),
          onSetDefault: vi.fn(),
          highlightedModelId: null,
        },
      }),
    );
    await settle();

    const card = target.querySelector("#whisper-bench-recommendation")!;
    expect(card.querySelector('[data-testid="whisper-bench-tier-badge"]')?.textContent).toContain("Vulkan GPU");
    expect(card.querySelector('[data-testid="whisper-bench-source"]')?.textContent).toContain("whisper-bench cache");
    expect(card.textContent).toContain("6.00x");
    expect(card.textContent).toContain("Silero VAD improved speed in benchmark runs.");
  });
});
