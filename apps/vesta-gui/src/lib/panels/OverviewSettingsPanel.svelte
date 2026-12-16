<script lang="ts">
  import { languageFlagUrl, localizedLanguageName } from "$lib/config/languages";
  import type { Snippet } from "svelte";
  import ToggleRow from "$lib/components/ToggleRow.svelte";
  import ExportFallbackSelector from "$lib/components/ExportFallbackSelector.svelte";
  import { uiMode } from "$lib/stores/uiModeStore.svelte";
  import { availableUILanguages, currentLanguage, locale, setLanguage } from "$lib/i18n";
  import { cpuRamStore } from "$lib/stores/cpuRamStore.svelte";
  import { exportFormatStore } from "$lib/stores/exportFormatStore.svelte";
  import { ankiStore } from "$lib/stores/ankiStore.svelte";
  import { aiStore } from "$lib/stores/aiStore.svelte";
  import McpSettingsCard from "$lib/components/McpSettingsCard.svelte";
  import UpdateSettingsCard from "$lib/components/UpdateSettingsCard.svelte";
  import { guardedOpen, guardedSave } from "$lib/utils/dialogGuard";
  import { readTextFile, writeTextFile } from "@tauri-apps/plugin-fs";
  import * as vestaConfig from "$lib/config/vestaConfig";

  let { defaultLanguagesCard }: { defaultLanguagesCard: Snippet } = $props();

  let t = $derived($locale);
  let configMessage = $state("");
  let configBusy = $state(false);

  async function exportConfiguration() {
    if (configBusy) return;
    configBusy = true;
    try {
      const path = await guardedSave({
        defaultPath: "vesta-settings.json",
        filters: [{ name: `Vesta · ${t("nav.settings")}`, extensions: ["json"] }],
      });
      if (!path) return;
      const document = { format: "vesta-settings", version: 1, settings: vestaConfig.exportSnapshot() };
      await writeTextFile(path, JSON.stringify(document, null, 2));
      configMessage = t("settings.backup.exported");
    } catch (error) {
      configMessage = `${t("settings.backup.exportFailed")}: ${String(error)}`;
    } finally {
      configBusy = false;
    }
  }

  async function importConfiguration() {
    if (configBusy) return;
    configBusy = true;
    try {
      const path = await guardedOpen({
        multiple: false,
        filters: [{ name: `Vesta · ${t("nav.settings")}`, extensions: ["json"] }],
      });
      if (!path || Array.isArray(path)) return;
      const parsed = JSON.parse(await readTextFile(path));
      const settings = parsed?.settings;
      if (
        !parsed ||
        typeof parsed !== "object" ||
        Array.isArray(parsed) ||
        parsed.format !== "vesta-settings" ||
        parsed.version !== 1 ||
        !settings ||
        typeof settings !== "object" ||
        Array.isArray(settings)
      ) {
        throw new Error(t("settings.backup.invalid"));
      }
      if (Object.values(settings).some((value) => typeof value !== "string")) {
        throw new Error(t("settings.backup.invalid"));
      }
      const migrated = vestaConfig.normalizeLegacyKeys(settings as Record<string, string>).values;
      await vestaConfig.replaceAll(migrated);
      configMessage = t("settings.backup.imported");
    } catch (error) {
      configMessage = `${t("settings.backup.importFailed")}: ${String(error)}`;
    } finally {
      configBusy = false;
    }
  }
</script>

<div class="glass-card p-6 mb-6 flex flex-col gap-5 shrink-0">
  <div class="ui-language-grid w-full">
    {#each availableUILanguages as lang}
      <button
        onclick={() => setLanguage(lang.code)}
        class="ui-language-button flex items-center gap-3 px-4 py-3 rounded-lg transition-all duration-200 border text-start min-w-0
          {$currentLanguage === lang.code
          ? 'bg-indigo-500/20 border-indigo-500/50 text-white'
          : 'bg-white/5 hover:bg-white/10 text-gray-400 hover:text-gray-200 border-transparent hover:border-white/10'}"
      >
        <span class="language-flag-large leading-none shrink-0"><img src={languageFlagUrl(lang.code) ?? ""} alt="" /></span>
        <span class="min-w-0 flex flex-col leading-tight">
          <span class="block truncate text-sm font-bold text-white">{localizedLanguageName(lang.code, $currentLanguage)}</span>
          <span class="block truncate text-[11px] font-medium text-gray-400 opacity-80">{lang.nativeName}</span>
        </span>
      </button>
    {/each}
  </div>
</div>

{#if uiMode.easyMode}
  <div class="mb-6">
    {@render defaultLanguagesCard()}
  </div>
{/if}

<!-- Export Format Card (Expert Mode Only) -->
{#if uiMode.expertMode}
  <div class="glass-card p-6 flex flex-col justify-center mb-6">
    <div class="relative bg-black/20 border border-white/5 rounded-xl p-1 flex gap-2 w-full select-none">
      <!-- Sliding indicator background -->
      <div
        class="export-format-pill absolute top-1 bottom-1 start-1 rounded-lg shadow-md transition-all duration-200 ease-out z-0
          {exportFormatStore.exportFormat === 'apkg'
            ? 'bg-emerald-500/15 border border-emerald-500/30'
            : exportFormatStore.exportFormat === 'tsv'
              ? 'bg-violet-500/15 border border-violet-500/30'
              : 'bg-cyan-500/15 border border-cyan-500/30'}"
        style="--pill-idx: {exportFormatStore.activeIdx};"
      ></div>

      <!-- APKG Option Button -->
      <button
        type="button"
        onclick={() => exportFormatStore.setExportFormat("apkg")}
        aria-pressed={exportFormatStore.exportFormat === "apkg"}
        class="flex-1 min-w-0 text-start p-2.5 sm:p-4 rounded-lg transition-all duration-200 select-none relative z-10 flex items-center justify-between gap-2 sm:gap-4 cursor-pointer"
      >
        <div class="flex-1 min-w-0">
          <div class="flex items-center gap-2 flex-wrap">
            <span class="text-sm font-bold transition-colors duration-200 {exportFormatStore.exportFormat === 'apkg' ? 'text-white' : 'text-gray-400 hover:text-gray-200'}">
              {t("flashcards.exportAPKGTitle")}
            </span>
            <span class="text-[10px] px-1.5 py-0.5 rounded-full font-bold transition-all duration-200
              {exportFormatStore.exportFormat === 'apkg'
                ? 'bg-emerald-500/30 text-emerald-300 border border-emerald-500/40'
                : 'bg-gray-700/60 text-gray-400 border border-gray-700'}">
              {t("flashcards.exportAPKGBadge")}
            </span>
          </div>
          <p class="text-xs text-gray-400 mt-1 leading-relaxed">{t("flashcards.exportAPKGDesc")}</p>
        </div>

        <!-- Anki Package / File Zip SVG Icon on the right -->
        <svg class="hidden sm:block w-8 h-8 transition-colors duration-200 shrink-0 {exportFormatStore.exportFormat === 'apkg' ? 'text-emerald-400' : 'text-gray-500'}" fill="none" stroke="currentColor" viewBox="0 0 24 24">
          <path stroke-linecap="round" stroke-linejoin="round" stroke-width="1.5" d="M20 7l-8-4-8 4m16 0l-8 4m8-4v10l-8 4m0-10L4 7m8 4v10M4 7v10l8 4" />
        </svg>
      </button>

      <!-- TSV Option Button -->
      <button
        type="button"
        onclick={() => exportFormatStore.setExportFormat("tsv")}
        aria-pressed={exportFormatStore.exportFormat === "tsv"}
        class="flex-1 min-w-0 text-start p-2.5 sm:p-4 rounded-lg transition-all duration-200 select-none relative z-10 flex items-center justify-between gap-2 sm:gap-4 cursor-pointer"
      >
        <div class="flex-1 min-w-0">
          <div class="flex items-center gap-2 flex-wrap">
            <span class="text-sm font-bold transition-colors duration-200 {exportFormatStore.exportFormat === 'tsv' ? 'text-white' : 'text-gray-400 hover:text-gray-200'}">
              {t("flashcards.exportTSVTitle")}
            </span>
            <span class="text-[10px] px-1.5 py-0.5 rounded-full font-bold transition-all duration-200
              {exportFormatStore.exportFormat === 'tsv'
                ? 'bg-violet-500/30 text-violet-300 border border-violet-500/40'
                : 'bg-gray-700/60 text-gray-400 border border-gray-700'}">
              {t("flashcards.exportTSVBadge")}
            </span>
          </div>
          <p class="text-xs text-gray-400 mt-1 leading-relaxed">{t("flashcards.exportTSVDesc")}</p>
        </div>

        <!-- Folder SVG Icon on the right -->
        <svg class="hidden sm:block w-8 h-8 transition-colors duration-200 shrink-0 {exportFormatStore.exportFormat === 'tsv' ? 'text-violet-400' : 'text-gray-500'}" fill="none" stroke="currentColor" viewBox="0 0 24 24">
          <path stroke-linecap="round" stroke-linejoin="round" stroke-width="1.5" d="M3 7v10a2 2 0 002 2h14a2 2 0 002-2V9a2 2 0 00-2-2h-6l-2-2H5a2 2 0 00-2 2z" />
        </svg>
      </button>

      <!-- Anki Connect Option Button (Permanently visible) -->
      <button
        type="button"
        disabled={ankiStore.status === "offline"}
        title={ankiStore.status === "offline" ? t("flashcards.ankiRequired") : undefined}
        onclick={() => exportFormatStore.setExportFormat("anki")}
        aria-pressed={exportFormatStore.exportFormat === "anki"}
        class="disabled:cursor-not-allowed disabled:opacity-70 flex-1 min-w-0 text-start p-2.5 sm:p-4 rounded-lg transition-all duration-200 select-none relative z-10 flex items-center justify-between gap-2 sm:gap-4 cursor-pointer"
      >
        <div class="flex-1 min-w-0">
          <div class="flex items-center gap-2 flex-wrap">
            <span class="text-sm font-bold transition-colors duration-200 {exportFormatStore.exportFormat === 'anki' ? 'text-white' : 'text-gray-400 hover:text-gray-200'}">
              {t("flashcards.exportAnkiConnectTitle")}
            </span>
            <span class="text-[10px] px-1.5 py-0.5 rounded-full font-bold transition-all duration-200
              {exportFormatStore.exportFormat === 'anki'
                ? 'bg-cyan-500/30 text-cyan-300 border border-cyan-500/40'
                : 'bg-gray-700/60 text-gray-400 border border-gray-700'}">
              {t("flashcards.exportAnkiConnectBadge")}
            </span>
            {#if ankiStore.status === "online"}
              <span class="text-[10px] px-1.5 py-0.5 rounded-full font-bold bg-emerald-500/20 text-emerald-300 border border-emerald-500/30 flex items-center gap-1">
                🟢 {t("flashcards.ankiDetected")}
              </span>
            {:else}
              <span class="text-[10px] px-1.5 py-0.5 rounded-full font-bold bg-amber-500/20 text-amber-300 border border-amber-500/30 flex items-center gap-1">
                🟠 {t("flashcards.ankiOffline")}
              </span>
            {/if}
          </div>
          <p class="text-xs text-gray-400 mt-1 leading-relaxed">{t(ankiStore.status === "offline" ? "flashcards.ankiRequired" : "flashcards.exportAnkiConnectDesc")}</p>
        </div>

        <!-- Anki Connect/Flash SVG Icon on the right -->
        <svg class="hidden sm:block w-8 h-8 transition-colors duration-200 shrink-0 {exportFormatStore.exportFormat === 'anki' ? 'text-cyan-400' : 'text-gray-500'}" fill="none" stroke="currentColor" viewBox="0 0 24 24">
          <path stroke-linecap="round" stroke-linejoin="round" stroke-width="1.5" d="M13 10V3L4 14h7v7l9-11h-7z" />
        </svg>
      </button>
    </div>

    <!-- Secondary Fallback Hierarchy Selector when AnkiConnect is selected -->
    {#if exportFormatStore.exportFormat === 'anki'}
      <ExportFallbackSelector
        value={exportFormatStore.fallbackFormat}
        onchange={(value) => exportFormatStore.setFallbackFormat(value)}
        className="mt-4 border-t border-white/10 pt-4"
      />
    {/if}
  </div>
{/if}

<div class="overview-resources gap-6 mb-6 items-stretch">
  <!-- CPU Cores Card -->
  <div class="glass-card p-4 flex flex-col justify-between">
    {#if uiMode.expertMode}
      <div>
        <div class="flex items-center gap-3 mb-4">
          <div class="w-9 h-9 rounded-lg bg-orange-500/20 text-orange-300 flex items-center justify-center shrink-0">
            <svg class="w-5 h-5" fill="none" stroke="currentColor" viewBox="0 0 24 24">
              <path
                stroke-linecap="round"
                stroke-linejoin="round"
                stroke-width="2"
                d="M9 3v2m6-2v2M9 19v2m6-2v2M5 9H3m2 6H3m18-6h-2m2 6h-2M7 19h10a2 2 0 002-2V7a2 2 0 00-2-2H7a2 2 0 00-2 2v10a2 2 0 002 2zM9 9h6v6H9V9z"
              />
            </svg>
          </div>
          <div>
            <h3 class="text-sm font-bold text-white">{t("settings.cpuCoresExpertTitle")}</h3>
          </div>
        </div>

        <!-- Granular CPU slider -->
        <div class="mb-5">
          <span class="block text-xs text-gray-400 mb-2 font-medium">
            {t("settings.cpuCoresSliderLabel")}
          </span>
          <div class="flex items-center gap-4">
            <div class="mx-2 min-w-0 flex-1">
              <input
                type="range"
                min={cpuRamStore.minCpuCores}
                max={cpuRamStore.maxCpuCores}
                value={cpuRamStore.cpuCores}
                class="slider-resource w-full cursor-pointer"
                oninput={(e) => cpuRamStore.setCores(parseInt((e.target as HTMLInputElement).value))}
              />
              <!-- Tick marks — dynamic, proportionally distributed across core range -->
              <div class="relative mt-1.5" style="height: 22px;">
                {#each Array(Math.max(1, cpuRamStore.maxCpuCores - cpuRamStore.minCpuCores + 1)) as _, i}
                  {@const cpuSpan = cpuRamStore.maxCpuCores - cpuRamStore.minCpuCores}
                  {@const val = cpuRamStore.minCpuCores + i}
                  {@const pct = cpuSpan > 0 ? ((val - cpuRamStore.minCpuCores) / cpuSpan) * 100 : 0}
                  {#if val === cpuRamStore.minCpuCores || val === cpuRamStore.maxCpuCores || (val - cpuRamStore.minCpuCores) % cpuRamStore.cpuTickStep === 0}
                    <div class="absolute flex flex-col items-center gap-0.5" style="left: {pct}%; transform: translateX(-50%);">
                      <div class="w-px h-1.5 {val === cpuRamStore.cpuCores ? 'bg-white/60' : 'bg-white/20'}"></div>
                      <span class="text-[9px] {val === cpuRamStore.cpuCores ? 'text-white/70' : 'text-white/25'}">{val}</span>
                    </div>
                  {/if}
                {/each}
              </div>
            </div>
            <span class="text-white font-mono bg-white/10 px-2.5 py-1 rounded-lg text-xs shrink-0 self-start">
              {cpuRamStore.cpuCores} / {cpuRamStore.maxCpuCores}
            </span>
          </div>
        </div>

        <!-- RAM Memory slider -->
        <div class="pt-4 border-t border-white/5">
          <div class="flex items-center justify-between mb-2">
            <span class="block text-xs text-gray-400 font-medium">
              {t("settings.ramLimitLabel")}
            </span>
            <span class="text-white font-mono bg-white/10 px-2.5 py-1 rounded-lg text-xs shrink-0">
              {cpuRamStore.ramLimitMb === 0
                ? t("settings.ramNoLimitBadge")
                : cpuRamStore.ramLimitMb >= 1024
                  ? `${(cpuRamStore.ramLimitMb / 1024).toFixed(cpuRamStore.ramLimitMb % 1024 === 0 ? 0 : 1)} GB`
                  : `${cpuRamStore.ramLimitMb} MB`}
            </span>
          </div>
          <div class="mx-2">
            <input
              type="range"
              min={0}
              max={cpuRamStore.maxRamMb}
              step={64}
              value={cpuRamStore.ramLimitMb}
              class="slider-resource w-full cursor-pointer"
              oninput={(e) => cpuRamStore.setRamLimitMb(parseInt((e.target as HTMLInputElement).value))}
            />
            <!-- Tick marks: dynamic nice step — ~6 equidistant ticks based on system RAM -->
            <div class="relative mt-1.5" style="height: 22px;">
              {#each cpuRamStore.ramTicksMb as v}
                {@const pct = cpuRamStore.maxRamMb > 0 ? (v / cpuRamStore.maxRamMb) * 100 : 0}
                <div class="absolute flex flex-col items-center gap-0.5" style="left: {pct}%; transform: translateX(-50%);">
                  <div class="w-px h-1.5 {cpuRamStore.ramLimitMb === v ? 'bg-white/60' : 'bg-white/20'}"></div>
                  <span class="text-[9px] {cpuRamStore.ramLimitMb === v ? 'text-white/70' : 'text-white/25'} whitespace-nowrap">
                    {v === 0
                      ? t("settings.ramTickNone")
                      : v >= 1024 ? `${v / 1024}G` : `${v}M`}
                  </span>
                </div>
              {/each}
            </div>
          </div>
        </div>
      </div>
    {:else}
      <div>
        <div class="flex items-center gap-3 mb-3">
          <div class="w-9 h-9 rounded-lg bg-orange-500/20 text-orange-300 flex items-center justify-center shrink-0">
            <svg class="w-5 h-5" fill="none" stroke="currentColor" viewBox="0 0 24 24">
              <path
                stroke-linecap="round"
                stroke-linejoin="round"
                stroke-width="2"
                d="M9 3v2m6-2v2M9 19v2m6-2v2M5 9H3m2 6H3m18-6h-2m2 6h-2M7 19h10a2 2 0 002-2V7a2 2 0 00-2-2H7a2 2 0 00-2 2v10a2 2 0 002 2zM9 9h6v6H9V9z"
              />
            </svg>
          </div>
          <div>
            <h3 class="text-sm font-bold text-white">{t("settings.cpuCoresEasyTitle")}</h3>
          </div>
        </div>
        <div class="cpu-presets gap-2.5">
          <button
            onclick={() => cpuRamStore.setCpuPreset("eco")}
            class="p-3 rounded-xl text-center transition-all duration-200 border text-xs cursor-pointer {cpuRamStore.activeCpuPreset === 'eco'
              ? 'bg-orange-500/20 border-orange-500/50 text-white'
              : 'bg-white/5 hover:bg-white/10 border-transparent text-gray-400 hover:text-white'}"
          >
            <span class="block mb-1 text-white">
              <svg class="w-4 h-4 mx-auto" fill="none" stroke="currentColor" viewBox="0 0 24 24">
                <path stroke-linecap="round" stroke-linejoin="round" stroke-width="1.8" d="M5 14c0-5.523 4.477-10 10-10h4v4c0 5.523-4.477 10-10 10H5v-4z" />
                <path stroke-linecap="round" stroke-linejoin="round" stroke-width="1.8" d="M7 17c2.5-2.5 5.5-4.5 9-6" />
              </svg>
            </span>
            <span class="font-semibold block">{t("flashcards.cpuEco")}</span>
          </button>
          <button
            onclick={() => cpuRamStore.setCpuPreset("balanced")}
            class="p-3 rounded-xl text-center transition-all duration-200 border text-xs cursor-pointer {cpuRamStore.activeCpuPreset === 'balanced'
              ? 'bg-orange-500/20 border-orange-500/50 text-white'
              : 'bg-white/5 hover:bg-white/10 border-transparent text-gray-400 hover:text-white'}"
          >
            <span class="block mb-1 text-white">
              <svg class="w-4 h-4 mx-auto" fill="none" stroke="currentColor" viewBox="0 0 24 24">
                <path stroke-linecap="round" stroke-linejoin="round" stroke-width="1.8" d="M12 4v16" />
                <path stroke-linecap="round" stroke-linejoin="round" stroke-width="1.8" d="M6 7h12" />
                <path stroke-linecap="round" stroke-linejoin="round" stroke-width="1.8" d="M8 7l-3 5h6L8 7z" />
                <path stroke-linecap="round" stroke-linejoin="round" stroke-width="1.8" d="M16 7l-3 5h6l-3-5z" />
              </svg>
            </span>
            <span class="font-semibold block">{t("flashcards.cpuBalanced")}</span>
          </button>
          <button
            onclick={() => cpuRamStore.setCpuPreset("performance")}
            class="p-3 rounded-xl text-center transition-all duration-200 border text-xs cursor-pointer {cpuRamStore.activeCpuPreset === 'performance'
              ? 'bg-orange-500/20 border-orange-500/50 text-white'
              : 'bg-white/5 hover:bg-white/10 border-transparent text-gray-400 hover:text-white'}"
          >
            <span class="block mb-1 text-white">
              <svg class="w-4 h-4 mx-auto" fill="none" stroke="currentColor" viewBox="0 0 24 24">
                <path stroke-linecap="round" stroke-linejoin="round" stroke-width="1.8" d="M5 16l5-5 3 3 6-7" />
                <path stroke-linecap="round" stroke-linejoin="round" stroke-width="1.8" d="M14 7h5v5" />
              </svg>
            </span>
            <span class="font-semibold block">{t("flashcards.cpuPerformance")}</span>
          </button>
          <button
            onclick={() => cpuRamStore.setCpuPreset("full")}
            class="p-3 rounded-xl text-center transition-all duration-200 border text-xs cursor-pointer {cpuRamStore.activeCpuPreset === 'full'
              ? 'bg-orange-500/20 border-orange-500/50 text-white'
              : 'bg-white/5 hover:bg-white/10 border-transparent text-gray-400 hover:text-white'}"
          >
            <span class="block mb-1 text-white">
              <svg class="w-4 h-4 mx-auto" fill="none" stroke="currentColor" viewBox="0 0 24 24">
                <path stroke-linecap="round" stroke-linejoin="round" stroke-width="1.8" d="M11 3L6 13h5l-1 8 8-12h-5l2-6h-4z" />
              </svg>
            </span>
            <span class="font-semibold block">{t("flashcards.cpuFullPower")}</span>
          </button>
        </div>
      </div>
    {/if}
  </div>

  <!-- Aggiornamenti Card -->
  <div class="flex h-full flex-col gap-3">
  <UpdateSettingsCard />
  <div class="glass-card p-4 flex-1">
    <div class="flex flex-wrap items-start justify-between gap-4">
      <div class="flex items-start gap-3">
        <span class="flex h-9 w-9 shrink-0 items-center justify-center rounded-lg bg-sky-500/15 text-sky-300">
          <svg class="h-5 w-5" fill="none" stroke="currentColor" viewBox="0 0 24 24"><path stroke-linecap="round" stroke-linejoin="round" stroke-width="2" d="M4 7h16v12H4zM7 7V4h10v3M8 12h8m-8 4h5"/></svg>
        </span>
        <div><h3 class="text-sm font-bold text-white">{t("settings.backup.title")}</h3></div>
      </div>
      <div class="flex shrink-0 gap-2">
        <button type="button" class="btn-secondary px-3 py-2 text-xs" disabled={configBusy} onclick={importConfiguration}><svg aria-hidden="true" class="inline-block size-4 me-1.5" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"><path d="M12 3v12m-5-5 5 5 5-5M4 16v4h16v-4"/></svg>{t("settings.backup.import")}</button>
        <button type="button" class="btn-secondary px-3 py-2 text-xs" disabled={configBusy} onclick={exportConfiguration}><svg aria-hidden="true" class="inline-block size-4 me-1.5" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"><path d="M12 15V3m-5 5 5-5 5 5M4 16v4h16v-4"/></svg>{t("settings.backup.export")}</button>
      </div>
    </div>
    <p class="mt-4 border-t border-white/5 pt-3 text-xs leading-relaxed text-gray-300">{t("settings.backup.warning")}</p>
    {#if configMessage}<p class="mt-2 text-xs text-indigo-200">{configMessage}</p>{/if}
  </div>
  </div>
</div>

{#if !aiStore.killSwitchActive}
  <McpSettingsCard />
{/if}

<style>
  .export-format-pill {
    width: calc((100% - 24px) / 3);
    transform: translateX(calc(var(--pill-idx, 0) * (100% + 8px)));
  }

  :global([dir="rtl"]) .export-format-pill,
  .export-format-pill:dir(rtl) {
    transform: translateX(calc(var(--pill-idx, 0) * -1 * (100% + 8px)));
  }

  .ui-language-grid {
    display: grid;
    grid-template-columns: repeat(auto-fill, minmax(11.5rem, 1fr));
    gap: 0.75rem;
    width: 100%;
  }

  .overview-resources {
    display: grid;
    grid-template-columns: repeat(auto-fit, minmax(min(100%, 28rem), 1fr));
  }
  .overview-resources > :global(*) { min-width: 0; }
  .cpu-presets {
    display: grid;
    grid-template-columns: repeat(auto-fit, minmax(min(100%, 7rem), 1fr));
  }

  .ui-language-button {
    min-width: 0;
  }

  .language-flag-large img {
    display: block;
    width: 2rem;
    height: 1.35rem;
    object-fit: cover;
    border-radius: 3px;
  }
</style>
