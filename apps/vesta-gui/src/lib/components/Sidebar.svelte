<script lang="ts">
  import { supportLogStore } from "$lib/stores/supportLogStore.svelte";
  import SidebarToggle from "$lib/components/SidebarToggle.svelte";
  import { invokeCommand as invoke } from "$lib/services/tauriClient";
  import { onMount } from "svelte";
  import fireplaceIcon from "../../assets/fireplace.svg";
  import authorAvatar from "../../assets/avatar.png";
  import { version } from "../../../package.json";
  import { locale } from "$lib/i18n";
  import { aiStore } from "$lib/stores/aiStore.svelte";
  import { guidanceStore } from "$lib/stores/guidanceStore.svelte";
  import { uiMode } from "$lib/stores/uiModeStore.svelte";
  import { updateCheckerStore } from "$lib/stores/updateCheckerStore.svelte";
  import {
    getStoredSettingsActionState,
    SETTINGS_ACTION_REQUIRED_EVENT,
    type SettingsActionNotificationDetail,
  } from "$lib/utils/settingsNotifications";
  import NotificationInbox from "$lib/components/NotificationInbox.svelte";
  import * as vestaConfig from "$lib/config/vestaConfig";
  import { markSettingsNotificationRead } from "$lib/utils/settingsNotifications";
  import SupportModal from "$lib/modals/SupportModal.svelte";
  import { snackbar } from "$lib/stores/snackbarStore.svelte";

  interface Props {
    activeTab: string;
    onTabChange: (tab: string) => void;
    onSettingsAction?: (section: "overview" | "llm" | "whisper" | "itt", targetId: string) => void;
    onTabPreload?: (tab: string) => void;
    collapsed?: boolean;
    onToggleCollapse?: () => void;
    settingsSection?: "overview" | "llm" | "whisper" | "itt" | "language" | "anki" | "diagnostics" | "shortcuts";
    lastActiveMainTab?: string;
  }

  let { activeTab, onTabChange, onTabPreload, onSettingsAction, collapsed = false, onToggleCollapse, settingsSection = $bindable("overview"), lastActiveMainTab = "flashcards" }: Props = $props();
  
  let t = $derived($locale);

  let appVersion = $state<string>("");

  let appVersionNum = $state("");
  let appLicense = $state("");

  const repoUrl = "https://github.com/vesta-learning/vesta";
  let showSupportModal = $state(false);
  let showInbox = $state(false);
  let seenUpdate = $state(vestaConfig.getItem("vesta-inbox-seen-update") || "");
  function openInbox() {
    showInbox = true;
    markSettingsNotificationRead();
    if (hasUpdateNotification) {
      seenUpdate = updateCheckerStore.latestVersion;
      vestaConfig.setItem("vesta-inbox-seen-update", seenUpdate);
    }
  }

  let releasesUrl = $derived(
    appVersionNum
      ? `https://github.com/vesta-learning/vesta/releases/tag/${appVersionNum}`
      : "https://github.com/vesta-learning/vesta/releases"
  );
  const licenseUrl = "https://github.com/vesta-learning/vesta/blob/main/LICENSE";
  const authorUrl = "https://pierspad.com";
  const authorIconUrl = authorAvatar;
  let hasUpdateNotification = $derived(updateCheckerStore.updateStatus === "available");
  let hasSettingsActionNotification = $state(false);
  let settingsNotificationRead = $state(false);
  let settingsHash = $state("");
  let inboxUnread = $derived((hasSettingsActionNotification && !settingsNotificationRead) || (hasUpdateNotification && seenUpdate !== updateCheckerStore.latestVersion));
  let needsWhisperDot = $derived(settingsHash.includes("whisper-model-missing:v1"));
  let needsLlmDot = $derived(settingsHash.includes("llm-default-unready:v1"));
  let needsIttDot = $derived(settingsHash.includes("itt-model-missing:v1"));
  let experimentalUnlocked = $state(vestaConfig.getItem("vesta-experimental-unlocked") === "true");
  let logoClicks: number[] = [];

  function handleLogoClick() {
    const now = Date.now();
    logoClicks = logoClicks.filter((time) => now - time < 4000);
    logoClicks.push(now);
    if (logoClicks.length >= 7) {
      logoClicks = [];
      experimentalUnlocked = true;
      vestaConfig.setItem("vesta-experimental-unlocked", "true");
      snackbar.show(t("settings.experimentalUnlocked"), "info");
      window.dispatchEvent(new CustomEvent("vesta-experimental-toggled", { detail: { unlocked: true } }));
    }
  }

  function formatLicense(license: string): string {
    return license.replace(/-only$/i, "").trim();
  }

  $effect(() => {
    if (!uiMode.expertMode) {
      if (settingsSection === "language" || settingsSection === "anki") {
        settingsSection = "overview";
      }
    }
  });

  onMount(() => {
    const initial = getStoredSettingsActionState();
    hasSettingsActionNotification = initial.required;
    settingsNotificationRead = initial.read;
    settingsHash = initial.hash || "";

    const handleSettingsActionRequired = (event: Event) => {
      const detail = (event as CustomEvent<SettingsActionNotificationDetail>).detail;
      if (typeof detail === "boolean") {
        hasSettingsActionNotification = detail;
        return;
      }

      hasSettingsActionNotification = detail.required;
      settingsNotificationRead = detail.read;
      settingsHash = detail.hash || "";
    };

    const handleExperimentalToggled = (event: Event) => {
      const detail = (event as CustomEvent).detail;
      if (detail && typeof detail.unlocked === "boolean") {
        experimentalUnlocked = detail.unlocked;
      }
    };

    window.addEventListener(SETTINGS_ACTION_REQUIRED_EVENT, handleSettingsActionRequired);
    window.addEventListener("vesta-experimental-toggled", handleExperimentalToggled);

    updateCheckerStore.init();

    invoke<{ version: string; name: string; license: string }>("get_app_info")
      .then((info) => {
        appVersionNum = `v${info.version}`;
        appLicense = formatLicense(info.license);
        appVersion = `v${info.version} • Tauri + Svelte • ${formatLicense(info.license)}`;
      })
      .catch(() => {
        appVersion = "vesta";
        appVersionNum = `v${version}`;
        appLicense = "GPL-3.0";
      });

    return () => {
      window.removeEventListener(SETTINGS_ACTION_REQUIRED_EVENT, handleSettingsActionRequired);
      window.removeEventListener("vesta-experimental-toggled", handleExperimentalToggled);
    };
  });
</script>

<aside class="{collapsed ? 'w-20' : 'w-[18rem]'} bg-gray-900 border-e border-white/10 flex shrink-0 flex-col transition-[width] duration-200 ease-out relative will-change-[width]">
  <button
    onclick={onToggleCollapse}
    class="absolute -end-3 top-6 w-6 h-6 bg-gray-800 border border-white/20 rounded-full flex items-center justify-center text-gray-400 hover:text-white hover:bg-gray-700 transition-all z-10 shadow-lg"
    aria-label={collapsed ? t("nav.expandSidebar") : t("nav.collapseSidebar")}
  >
    <svg class="w-3 h-3 transition-transform rtl:-scale-x-100 {collapsed ? 'rotate-180' : ''}" fill="none" stroke="currentColor" viewBox="0 0 24 24">
      <path stroke-linecap="round" stroke-linejoin="round" stroke-width="2" d="M15 19l-7-7 7-7" />
    </svg>
  </button>

  <div class="h-[89px] min-h-[89px] max-h-[89px] border-b border-white/10 flex items-center shrink-0 {collapsed ? 'justify-center px-2' : 'ps-[32px] pe-4'}">
    {#if activeTab === "settings"}
      <button
        onclick={() => {
          onTabChange(lastActiveMainTab);
        }}
        class="flex items-center gap-4 group cursor-pointer focus:outline-none {collapsed ? 'w-8 h-8 justify-center' : 'w-full text-start'}"
        title={collapsed ? t("nav.settings") : undefined}
        aria-label={collapsed ? t("nav.settings") : undefined}
      >
        <div class="w-8 h-8 rounded-lg bg-white/5 flex items-center justify-center flex-shrink-0 group-hover:bg-white/10 transition-all duration-100 ease-out border border-white/10">
          <svg class="w-4.5 h-4.5 text-gray-400 group-hover:text-white transition-all duration-100 ease-out rtl:-scale-x-100" fill="none" stroke="currentColor" viewBox="0 0 24 24">
            <path stroke-linecap="round" stroke-linejoin="round" stroke-width="2.5" d="M10.5 19.5 3 12m0 0 7.5-7.5M3 12h18" />
          </svg>
        </div>
        {#if !collapsed}
          <span class="text-lg font-bold text-gray-300 group-hover:text-white transition-all duration-100 ease-out ms-1">{t("nav.settings")}</span>
        {/if}
      </button>
    {:else}
      <div class="flex items-center gap-3 w-full {collapsed ? 'justify-center' : ''}">
        <button
          onclick={() => onTabChange("settings")} onmouseenter={() => onTabPreload?.("settings")} onfocus={() => onTabPreload?.("settings")}
          class="brand-settings-toggle-btn text-gray-400 hover:text-white transition-all duration-100 ease-out focus:outline-none flex items-center justify-center w-8 h-8 rounded-lg bg-white/5 hover:bg-white/10 border border-white/10 relative shrink-0 cursor-pointer {guidanceStore.isSettingsButtonPulsing ? 'requirement-pulse' : ''}"
          title={t("nav.settings")}
          aria-label={t("nav.settings")}
        >
          <svg class="w-4.5 h-4.5" fill="none" stroke="currentColor" viewBox="0 0 24 24">
            <path stroke-linecap="round" stroke-linejoin="round" stroke-width="2" d="M10.325 4.317c.426-1.756 2.924-1.756 3.35 0a1.724 1.724 0 002.573 1.066c1.543-.94 3.31.826 2.37 2.37a1.724 1.724 0 001.065 2.572c1.756.426 1.756 2.924 0 3.35a1.724 1.724 0 00-1.066 2.573c.94 1.543-.826 3.31-2.37 2.37a1.724 1.724 0 00-2.572 1.065c-.426 1.756-2.924 1.756-3.35 0a1.724 1.724 0 00-2.573-1.066c-1.543.94-3.31-.826-2.37-2.37a1.724 1.724 0 00-1.065-2.572c-1.756-.426-1.756-2.924 0-3.35a1.724 1.724 0 001.066-2.573c-.94-1.543.826-3.31 2.37-2.37.996.608 2.296.07 2.572-1.065z" />
            <path stroke-linecap="round" stroke-linejoin="round" stroke-width="2" d="M15 12a3 3 0 11-6 0 3 3 0 016 0z" />
          </svg>
        </button>

        {#if !collapsed}
          <button
            type="button"
            onclick={handleLogoClick}
            class="flex items-center gap-3 text-start select-none border border-transparent cursor-pointer bg-transparent p-0 focus:outline-none"
            aria-label={t("app.title")}
          >
            <div class="w-14 h-14 rounded-xl flex items-center justify-center flex-shrink-0 relative overflow-visible ms-2">
              <div class="absolute -inset-1 bg-orange-500/20 rounded-full blur-md z-0 pointer-events-none"></div>
              <img src={fireplaceIcon} alt="vesta" class="w-14 h-14 drop-shadow-[0_0_8px_rgba(249,115,22,0.45)] relative z-10 select-none" />
            </div>
            <div class="relative z-10">
              <h1 class="text-2xl font-bold tracking-wider bg-gradient-to-r from-amber-400 via-orange-400 to-red-400 bg-clip-text text-transparent select-none">
                {t("app.title")}
              </h1>
            </div>
          </button>
        {/if}
      </div>
    {/if}
  </div>

  <nav class="flex-1 min-h-0 overflow-y-auto scrollbar-thin p-3 flex flex-col justify-start gap-2">

    {#if activeTab === "settings"}
      <!-- Settings navigation buttons -->
      <button
        class="w-full flex gap-3.5 items-center {collapsed ? 'px-2 justify-center' : 'px-3.5'} h-[60px] rounded-xl transition-all duration-100 ease-out border border-transparent cursor-pointer {settingsSection === 'overview'
          ? 'bg-gradient-to-r from-sky-600 to-sky-700 text-white shadow-lg shadow-sky-500/22 border-sky-500/30 bg-clip-padding'
          : 'text-gray-400 hover:bg-sky-500/10 hover:text-sky-400 hover:border-sky-500/20'}"
        onclick={() => settingsSection = "overview"}
        aria-current={settingsSection === "overview" ? "page" : undefined}
        title={collapsed ? t("settings.section.overview") : undefined}
        aria-label={collapsed ? t("settings.section.overview") : undefined}
      >
        <div class="w-9 h-9 rounded-xl {settingsSection === 'overview' ? 'bg-white/20' : 'bg-white/5'} flex items-center justify-center flex-shrink-0 relative transition-all duration-100 ease-out border border-white/5">
          <svg class="w-5 h-5" fill="none" stroke="currentColor" viewBox="0 0 24 24">
            <path stroke-linecap="round" stroke-linejoin="round" stroke-width="2" d="M4 6a2 2 0 012-2h2a2 2 0 012 2v2a2 2 0 01-2 2H6a2 2 0 01-2-2V6zM14 6a2 2 0 012-2h2a2 2 0 012 2v2a2 2 0 01-2 2h-2a2 2 0 01-2-2V6zM4 16a2 2 0 012-2h2a2 2 0 012 2v2a2 2 0 01-2 2H6a2 2 0 01-2-2v-2zM14 16a2 2 0 012-2h2a2 2 0 012 2v2a2 2 0 01-2 2h-2a2 2 0 01-2-2v-2z" />
          </svg>
        </div>
        {#if !collapsed}
          <div class="text-start flex-1 min-w-0 leading-tight">
            <span class="block text-[15px] font-semibold">{t("settings.section.overview")}</span>
          </div>
        {/if}
      </button>

      {#if !aiStore.killSwitchActive}
        <button
          class="w-full flex gap-3.5 items-center {collapsed ? 'px-2 justify-center' : 'px-3.5'} h-[60px] rounded-xl transition-all duration-100 ease-out border border-transparent cursor-pointer {settingsSection === 'llm'
            ? 'bg-gradient-to-r from-indigo-600 to-indigo-700 text-white shadow-lg shadow-indigo-500/22 border-indigo-500/30 bg-clip-padding'
            : 'text-gray-400 hover:bg-indigo-500/10 hover:text-indigo-400 hover:border-indigo-500/20'} {guidanceStore.isSectionPulsing('llm') ? 'requirement-pulse' : ''}"
          onclick={() => settingsSection = "llm"}
          aria-current={settingsSection === "llm" ? "page" : undefined}
          title={collapsed ? t("settings.section.llm") : undefined}
          aria-label={collapsed ? t("settings.section.llm") : undefined}
        >
          <div class="w-9 h-9 rounded-xl {settingsSection === 'llm' ? 'bg-white/20' : 'bg-white/5'} flex items-center justify-center flex-shrink-0 relative transition-all duration-100 ease-out border border-white/5">
            <svg class="w-5 h-5" fill="none" stroke="currentColor" viewBox="0 0 24 24">
              <path stroke-linecap="round" stroke-linejoin="round" stroke-width="2" d="M9 3h6m-7 4h8a3 3 0 013 3v7a3 3 0 01-3 3H8a3 3 0 01-3-3v-7a3 3 0 01-3-3zm4 3v4m-2-2h4" />
            </svg>
            {#if needsLlmDot}
              <span class="absolute -top-0.5 -end-0.5 w-2.5 h-2.5 rounded-full bg-amber-400 ring-2 ring-gray-900"></span>
            {/if}
          </div>
          {#if !collapsed}
            <div class="text-start flex-1 min-w-0 leading-tight">
              <span class="block text-[15px] font-semibold">{t("settings.section.llm")}</span>
            </div>
          {/if}
        </button>

        <button
          class="w-full flex gap-3.5 items-center {collapsed ? 'px-2 justify-center' : 'px-3.5'} h-[60px] rounded-xl transition-all duration-100 ease-out border border-transparent cursor-pointer {settingsSection === 'whisper'
            ? 'bg-gradient-to-r from-cyan-600 to-cyan-700 text-white shadow-lg shadow-cyan-500/22 border-cyan-500/30 bg-clip-padding'
            : 'text-gray-400 hover:bg-cyan-500/10 hover:text-cyan-400 hover:border-cyan-500/20'} {guidanceStore.isSectionPulsing('whisper') ? 'requirement-pulse' : ''}"
          onclick={() => settingsSection = "whisper"}
          aria-current={settingsSection === "whisper" ? "page" : undefined}
          title={collapsed ? t("settings.section.whisper") : undefined}
          aria-label={collapsed ? t("settings.section.whisper") : undefined}
        >
          <div class="w-9 h-9 rounded-xl {settingsSection === 'whisper' ? 'bg-white/20' : 'bg-white/5'} flex items-center justify-center flex-shrink-0 relative transition-all duration-100 ease-out border border-white/5">
            <svg class="w-5 h-5" fill="none" stroke="currentColor" viewBox="0 0 24 24">
              <path stroke-linecap="round" stroke-linejoin="round" stroke-width="2" d="M12 18a6 6 0 006-6V7a6 6 0 10-12 0v5a6 6 0 006 6zm0 0v3m-4 0h8" />
            </svg>
            {#if needsWhisperDot}
              <span class="absolute -top-0.5 -end-0.5 w-2.5 h-2.5 rounded-full bg-amber-400 ring-2 ring-gray-900"></span>
            {/if}
          </div>
          {#if !collapsed}
            <div class="text-start flex-1 min-w-0 leading-tight">
              <span class="block text-[15px] font-semibold">{t("settings.section.whisper")}</span>
            </div>
          {/if}
        </button>

        <button
          class="w-full flex gap-3.5 items-center {collapsed ? 'px-2 justify-center' : 'px-3.5'} h-[60px] rounded-xl transition-all duration-100 ease-out border border-transparent cursor-pointer {settingsSection === 'itt'
            ? 'bg-gradient-to-r from-violet-600 to-violet-700 text-white shadow-lg shadow-violet-500/22 border-violet-500/30 bg-clip-padding'
            : 'text-gray-400 hover:bg-violet-500/10 hover:text-violet-400 hover:border-violet-500/20'} {guidanceStore.isSectionPulsing('itt') ? 'requirement-pulse' : ''}"
          onclick={() => settingsSection = "itt"}
          aria-current={settingsSection === "itt" ? "page" : undefined}
          title={collapsed ? t("settings.section.itt") : undefined}
          aria-label={collapsed ? t("settings.section.itt") : undefined}
        >
          <div class="w-9 h-9 rounded-xl {settingsSection === 'itt' ? 'bg-white/20' : 'bg-white/5'} flex items-center justify-center flex-shrink-0 relative transition-all duration-100 ease-out border border-white/5">
            <svg class="w-5 h-5" fill="none" stroke="currentColor" viewBox="0 0 24 24">
              <path stroke-linecap="round" stroke-linejoin="round" stroke-width="2" d="M3 5a2 2 0 012-2h14a2 2 0 012 2v14a2 2 0 01-2 2H5a2 2 0 01-2-2V5zm4 10h10M7 11h6m-4-4h.01" />
            </svg>
            {#if needsIttDot}
              <span class="absolute -top-0.5 -end-0.5 w-2.5 h-2.5 rounded-full bg-amber-400 ring-2 ring-gray-900"></span>
            {/if}
          </div>
          {#if !collapsed}
            <div class="text-start flex-1 min-w-0 leading-tight">
              <span class="block text-[15px] font-semibold">{t("settings.section.itt")}</span>
            </div>
          {/if}
        </button>
      {/if}

      {#if uiMode.expertMode}
        <button
          class="w-full flex gap-3.5 items-center {collapsed ? 'px-2 justify-center' : 'px-3.5'} h-[60px] rounded-xl transition-all duration-100 ease-out border border-transparent cursor-pointer {settingsSection === 'language'
            ? 'bg-gradient-to-r from-emerald-600 to-emerald-700 text-white shadow-lg shadow-emerald-500/22 border-emerald-500/30 bg-clip-padding'
            : 'text-gray-400 hover:bg-emerald-500/10 hover:text-emerald-400 hover:border-emerald-500/20'}"
          onclick={() => settingsSection = "language"}
          aria-current={settingsSection === "language" ? "page" : undefined}
          title={collapsed ? t("settings.section.language") : undefined}
          aria-label={collapsed ? t("settings.section.language") : undefined}
        >
          <div class="w-9 h-9 rounded-xl {settingsSection === 'language' ? 'bg-white/20' : 'bg-white/5'} flex items-center justify-center flex-shrink-0 relative transition-all duration-100 ease-out border border-white/5">
            <svg class="w-5 h-5" fill="none" stroke="currentColor" viewBox="0 0 24 24">
              <path stroke-linecap="round" stroke-linejoin="round" stroke-width="2" d="M3 5h12M9 3v2m1 9a18 18 0 01-4-5m7 12l5-10 5 10m-9-4h8" />
            </svg>
          </div>
          {#if !collapsed}
            <div class="text-start flex-1 min-w-0 leading-tight">
              <span class="block text-[15px] font-semibold">{t("settings.section.language")}</span>
            </div>
          {/if}
        </button>

        <button
          class="w-full flex gap-3.5 items-center {collapsed ? 'px-2 justify-center' : 'px-3.5'} h-[60px] rounded-xl transition-all duration-100 ease-out border border-transparent cursor-pointer {settingsSection === 'anki'
            ? 'bg-gradient-to-r from-amber-600 to-amber-700 text-white shadow-lg shadow-amber-500/22 border-amber-500/30 bg-clip-padding'
            : 'text-gray-400 hover:bg-amber-500/10 hover:text-amber-400 hover:border-amber-500/20'}"
          onclick={() => settingsSection = "anki"}
          aria-current={settingsSection === "anki" ? "page" : undefined}
          title={collapsed ? t("settings.section.anki") : undefined}
          aria-label={collapsed ? t("settings.section.anki") : undefined}
        >
          <div class="w-9 h-9 rounded-xl {settingsSection === 'anki' ? 'bg-white/20' : 'bg-white/5'} flex items-center justify-center flex-shrink-0 relative transition-all duration-100 ease-out border border-white/5">
            <svg class="w-5 h-5" fill="none" stroke="currentColor" viewBox="0 0 24 24">
              <path stroke-linecap="round" stroke-linejoin="round" stroke-width="2" d="M5 7H3v14h14v-2M7 3h14v14H7z M14 5l1.2 3.5H19l-3 2.2 1.1 3.5-3.1-2.1-3.1 2.1 1.1-3.5-3-2.2h3.8z" />
            </svg>
          </div>
          {#if !collapsed}
            <div class="text-start flex-1 min-w-0 leading-tight">
              <span class="block text-[15px] font-semibold">{t("settings.section.anki")}</span>
            </div>
          {/if}
        </button>
      {/if}

      <button
        class="w-full flex gap-3.5 items-center {collapsed ? 'px-2 justify-center' : 'px-3.5'} h-[60px] rounded-xl transition-all duration-100 ease-out border border-transparent cursor-pointer {settingsSection === 'diagnostics'
          ? 'bg-gradient-to-r from-teal-600 to-cyan-700 text-white shadow-lg shadow-cyan-500/22 border-cyan-500/30 bg-clip-padding'
          : 'text-gray-400 hover:bg-cyan-500/10 hover:text-cyan-400 hover:border-cyan-500/20'}"
        onclick={() => settingsSection = "diagnostics"}
        aria-current={settingsSection === "diagnostics" ? "page" : undefined}
        title={collapsed ? t("settings.section.diagnostics") : undefined}
        aria-label={collapsed ? t("settings.section.diagnostics") : undefined}
      >
        <div class="w-9 h-9 rounded-xl {settingsSection === 'diagnostics' ? 'bg-white/20' : 'bg-white/5'} flex items-center justify-center flex-shrink-0 relative transition-all duration-100 ease-out border border-white/5">
          <svg class="w-5 h-5" fill="none" stroke="currentColor" viewBox="0 0 24 24" aria-hidden="true">
            <path stroke-linecap="round" stroke-linejoin="round" stroke-width="2" d="M4 6h16M4 12h16M4 18h16M8 4v4m8 2v4m-6 2v4" />
          </svg>
        </div>
        {#if !collapsed}
          <div class="text-start flex-1 min-w-0 leading-tight">
            <span class="block text-[15px] font-semibold">{t("settings.section.diagnostics")}</span>
          </div>
        {/if}
      </button>

      <button
        class="w-full flex gap-3.5 items-center {collapsed ? 'px-2 justify-center' : 'px-3.5'} h-[60px] rounded-xl transition-all duration-100 ease-out border border-transparent cursor-pointer {settingsSection === 'shortcuts'
          ? 'bg-gradient-to-r from-purple-600 to-purple-700 text-white shadow-lg shadow-purple-500/22 border-purple-500/30 bg-clip-padding'
          : 'text-gray-400 hover:bg-purple-500/10 hover:text-purple-400 hover:border-purple-500/20'}"
        onclick={() => settingsSection = "shortcuts"}
        aria-current={settingsSection === "shortcuts" ? "page" : undefined}
        title={collapsed ? t("settings.section.shortcuts") : undefined}
        aria-label={collapsed ? t("settings.section.shortcuts") : undefined}
      >
        <div class="w-9 h-9 rounded-xl {settingsSection === 'shortcuts' ? 'bg-white/20' : 'bg-white/5'} flex items-center justify-center flex-shrink-0 relative transition-all duration-100 ease-out border border-white/5">
          <svg class="w-5 h-5" fill="none" stroke="currentColor" viewBox="0 0 24 24">
            <path stroke-linecap="round" stroke-linejoin="round" stroke-width="2" d="M4 7a3 3 0 013-3h10a3 3 0 013 3v10a3 3 0 01-3 3H7a3 3 0 01-3-3V7zm4 2h2m2 0h2m2 0h2M7 13h2m2 0h2m2 0h2M7 17h6" />
          </svg>
        </div>
        {#if !collapsed}
          <div class="text-start flex-1 min-w-0 leading-tight">
            <span class="block text-[15px] font-semibold">{t("settings.section.shortcuts")}</span>
          </div>
        {/if}
      </button>
    {:else}
      <!-- 1. Flashcards -->
      <button
        class="order-1 w-full flex gap-3.5 items-center {collapsed ? 'px-2 justify-center' : 'px-3.5'} h-[60px] rounded-xl transition-all duration-100 ease-out border border-transparent cursor-pointer {activeTab ===
        'flashcards'
          ? 'bg-gradient-to-r from-amber-600 to-orange-700 text-white shadow-lg shadow-amber-500/22 shadow-orange-600/20 border-amber-500/30 bg-clip-padding'
          : 'text-gray-400 hover:bg-amber-500/10 hover:text-amber-400 hover:border-amber-500/20'}"
        onclick={() => onTabChange("flashcards")} onmouseenter={() => onTabPreload?.("flashcards")} onfocus={() => onTabPreload?.("flashcards")}
        aria-current={activeTab === "flashcards" ? "page" : undefined}
        title={collapsed ? t("nav.flashcards") : undefined}
        aria-label={collapsed ? t("nav.flashcards") : undefined}
      >
        <div class="w-9 h-9 rounded-xl {activeTab === 'flashcards' ? 'bg-white/20' : 'bg-white/5'} flex items-center justify-center flex-shrink-0 relative transition-all duration-100 ease-out border border-white/5">
          <svg
            class="w-5 h-5"
            fill="none"
            stroke="currentColor"
            viewBox="0 0 24 24"
          >
            <path
              stroke-linecap="round"
              stroke-linejoin="round"
              stroke-width="2"
              d="M19 11H5m14 0a2 2 0 012 2v6a2 2 0 01-2 2H5a2 2 0 01-2-2v-6a2 2 0 012-2m14 0V9a2 2 0 00-2-2M5 11V9a2 2 0 012-2m0 0V5a2 2 0 012-2h6a2 2 0 012 2v2M7 7h10"
            />
          </svg>
        </div>
        {#if !collapsed}
          <div class="text-start flex-1 min-w-0 leading-tight">
            <span class="block text-[15px] font-semibold {activeTab === 'flashcards' ? 'text-white' : ''}">{t("nav.flashcards")}</span>
          </div>
        {/if}
      </button>

      <!-- 2. Transcribe -->
      {#if !aiStore.killSwitchActive}
        <button
          class="order-4 w-full flex gap-3.5 items-center {collapsed ? 'px-2 justify-center' : 'px-3.5'} h-[60px] rounded-xl transition-all duration-100 ease-out border border-transparent cursor-pointer {activeTab ===
          'transcribe'
            ? 'bg-gradient-to-r from-teal-700 to-emerald-700 text-white shadow-lg shadow-teal-500/20 shadow-emerald-600/20 border-teal-500/30 bg-clip-padding'
            : 'text-gray-400 hover:bg-teal-500/10 hover:text-teal-400 hover:border-teal-500/20'}"
          onclick={() => onTabChange("transcribe")} onmouseenter={() => onTabPreload?.("transcribe")} onfocus={() => onTabPreload?.("transcribe")}
          aria-current={activeTab === "transcribe" ? "page" : undefined}
          title={collapsed ? t("nav.transcribe") : undefined}
          aria-label={collapsed ? t("nav.transcribe") : undefined}
        >
          <div class="w-9 h-9 rounded-xl {activeTab === 'transcribe' ? 'bg-white/20' : 'bg-white/5'} flex items-center justify-center flex-shrink-0 relative transition-all duration-100 ease-out border border-white/5">
            <svg
              class="w-5 h-5"
              fill="none"
              stroke="currentColor"
              viewBox="0 0 24 24"
            >
              <path
                stroke-linecap="round"
                stroke-linejoin="round"
                stroke-width="2"
                d="M19 11a7 7 0 01-7 7m0 0a7 7 0 01-7-7m7 7v4m0 0H8m4 0h4m-4-8a3 3 0 01-3-3V5a3 3 0 116 0v6a3 3 0 01-3 3z"
              />
            </svg>
          </div>
          {#if !collapsed}
            <div class="text-start flex-1 min-w-0 leading-tight">
              <span class="block text-[15px] font-semibold {activeTab === 'transcribe' ? 'text-white' : ''}">{t("nav.transcribe")}</span>
            </div>
          {/if}
        </button>
      {/if}

      <!-- 3. Translate -->
      {#if !aiStore.killSwitchActive}
        <button
          class="order-3 w-full flex gap-3.5 items-center {collapsed ? 'px-2 justify-center' : 'px-3.5'} h-[60px] rounded-xl transition-all duration-100 ease-out border border-transparent cursor-pointer {activeTab ===
          'translate'
            ? 'bg-gradient-to-r from-fuchsia-700 to-rose-700 text-white shadow-lg shadow-fuchsia-500/20 shadow-rose-600/20 border-fuchsia-500/30 bg-clip-padding'
            : 'text-gray-400 hover:bg-fuchsia-500/10 hover:text-fuchsia-400 hover:border-fuchsia-500/20'}"
          onclick={() => onTabChange("translate")} onmouseenter={() => onTabPreload?.("translate")} onfocus={() => onTabPreload?.("translate")}
          aria-current={activeTab === "translate" ? "page" : undefined}
          title={collapsed ? t("nav.translate") : undefined}
          aria-label={collapsed ? t("nav.translate") : undefined}
        >
          <div class="w-9 h-9 rounded-xl {activeTab === 'translate' ? 'bg-white/20' : 'bg-white/5'} flex items-center justify-center flex-shrink-0 relative transition-all duration-100 ease-out border border-white/5">
            <svg
              class="w-5 h-5"
              fill="none"
              stroke="currentColor"
              viewBox="0 0 24 24"
            >
              <path
                stroke-linecap="round"
                stroke-linejoin="round"
                stroke-width="2"
                d="M3 5h12M9 3v2m1.048 9.5A18.022 18.022 0 016.412 9m6.088 9h7M11 21l5-10 5 10M12.751 5C11.783 10.77 8.07 15.61 3 18.129"
              />
            </svg>
          </div>
          {#if !collapsed}
            <div class="text-start flex-1 min-w-0 leading-tight">
              <span class="block text-[15px] font-semibold">{t("nav.translate")}</span>
            </div>
          {/if}
        </button>
      {/if}

      <!-- 4. Synchronize -->
      <button
        class="order-2 w-full flex gap-3.5 items-center {collapsed ? 'px-2 justify-center' : 'px-3.5'} h-[60px] rounded-xl transition-all duration-100 ease-out border border-transparent cursor-pointer {activeTab ===
        'sync'
          ? 'bg-gradient-to-r from-sky-700 to-cyan-700 text-white shadow-lg shadow-cyan-500/20 shadow-sky-600/20 border-sky-500/30 bg-clip-padding'
          : 'text-gray-400 hover:bg-sky-500/10 hover:text-sky-400 hover:border-sky-500/20'}"
        onclick={() => onTabChange("sync")} onmouseenter={() => onTabPreload?.("sync")} onfocus={() => onTabPreload?.("sync")}
        aria-current={activeTab === "sync" ? "page" : undefined}
        title={collapsed ? t("nav.sync") : undefined}
        aria-label={collapsed ? t("nav.sync") : undefined}
      >
        <div class="w-9 h-9 rounded-xl {activeTab === 'sync' ? 'bg-white/20' : 'bg-white/5'} flex items-center justify-center flex-shrink-0 relative transition-all duration-100 ease-out border border-white/5">
          <svg
            class="w-5 h-5"
            fill="none"
            stroke="currentColor"
            viewBox="0 0 24 24"
          >
            <path
              stroke-linecap="round"
              stroke-linejoin="round"
              stroke-width="2"
              d="M12 8v4l3 3m6-3a9 9 0 11-18 0 9 9 0 0118 0z"
            />
          </svg>
        </div>
        {#if !collapsed}
          <div class="text-start flex-1 min-w-0 leading-tight">
            <span class="block text-[15px] font-semibold">{t("nav.sync")}</span>
          </div>
        {/if}
      </button>

      <!-- 5. Revise -->
      <button
        class="order-5 w-full flex gap-3.5 items-center {collapsed ? 'px-2 justify-center' : 'px-3.5'} h-[60px] rounded-xl transition-all duration-100 ease-out border border-transparent cursor-pointer {activeTab ===
        'align'
          ? 'bg-gradient-to-r from-violet-700 to-indigo-700 text-white shadow-lg shadow-violet-500/20 shadow-indigo-600/20 border-violet-500/30 bg-clip-padding'
          : 'text-gray-400 hover:bg-violet-500/10 hover:text-violet-400 hover:border-violet-500/20'}"
        onclick={() => onTabChange("align")} onmouseenter={() => onTabPreload?.("align")} onfocus={() => onTabPreload?.("align")}
        aria-current={activeTab === "align" ? "page" : undefined}
        title={collapsed ? t("nav.revision") : undefined}
        aria-label={collapsed ? t("nav.revision") : undefined}
      >
        <div class="w-9 h-9 rounded-xl {activeTab === 'align' ? 'bg-white/20' : 'bg-white/5'} flex items-center justify-center flex-shrink-0 relative transition-all duration-100 ease-out border border-white/5">
          <svg class="w-5 h-5" fill="none" stroke="currentColor" viewBox="0 0 24 24">
            <path stroke-linecap="round" stroke-linejoin="round" stroke-width="2" d="M4 6h16M4 12h16m-7 6h7"/>
          </svg>
        </div>
        {#if !collapsed}
          <div class="text-start flex-1 min-w-0 leading-tight">
            <span class="block text-[15px] font-semibold">{t("nav.revision")}</span>
          </div>
        {/if}
      </button>

      <!-- 6. Annotate -->
      <button
        class="order-6 w-full flex gap-3.5 items-center {collapsed ? 'px-2 justify-center' : 'px-3.5'} h-[60px] rounded-xl transition-all duration-100 ease-out border border-transparent cursor-pointer {activeTab ===
        'refine'
          ? 'bg-gradient-to-r from-rose-600 to-pink-700 text-white shadow-lg shadow-rose-500/22 shadow-pink-600/20 border-rose-500/30 bg-clip-padding'
          : 'text-gray-400 hover:bg-rose-500/10 hover:text-rose-400 hover:border-rose-500/20'}"
        onclick={() => onTabChange("refine")} onmouseenter={() => onTabPreload?.("refine")} onfocus={() => onTabPreload?.("refine")}
        aria-current={activeTab === "refine" ? "page" : undefined}
        title={collapsed ? t("nav.refine") : undefined}
        aria-label={collapsed ? t("nav.refine") : undefined}
      >
        <div class="w-9 h-9 rounded-xl {activeTab === 'refine' ? 'bg-white/20' : 'bg-white/5'} flex items-center justify-center flex-shrink-0 relative transition-all duration-100 ease-out border border-white/5">
          <svg class="w-5 h-5" fill="none" stroke="currentColor" viewBox="0 0 24 24">
            <path stroke-linecap="round" stroke-linejoin="round" stroke-width="2" d="M11 5H6a2 2 0 00-2 2v11a2 2 0 002 2h11a2 2 0 002-2v-5m-1.414-9.414a2 2 0 112.828 2.828L11.828 15H9v-2.828l8.586-8.586z" />
            <path stroke-linecap="round" stroke-linejoin="round" stroke-width="2" d="M19 8l1.5-1.5M19 4l1.5 1.5M16 5l1.5-1.5" />
          </svg>
        </div>
        {#if !collapsed}
          <div class="text-start flex-1 min-w-0 leading-tight">
            <span class="block text-[15px] font-semibold {activeTab === 'refine' ? 'text-white' : ''}">{t("nav.refine")}</span>
          </div>
        {/if}
      </button>

      <button
        class="order-7 w-full flex gap-3.5 items-center {collapsed ? 'px-2 justify-center' : 'px-3.5'} h-[60px] rounded-xl transition-all duration-100 ease-out border border-transparent cursor-pointer {activeTab === 'extract'
          ? 'bg-gradient-to-r from-teal-700 to-emerald-800 text-white shadow-lg shadow-teal-500/20 border-teal-500/30 bg-clip-padding'
          : 'text-gray-400 hover:bg-teal-500/10 hover:text-teal-300 hover:border-teal-500/20'}"
        onclick={() => onTabChange("extract")} onmouseenter={() => onTabPreload?.("extract")} onfocus={() => onTabPreload?.("extract")}
        aria-current={activeTab === "extract" ? "page" : undefined}
        title={collapsed ? t("nav.extract") : undefined}
        aria-label={collapsed ? t("nav.extract") : undefined}
      >
        <div class="w-9 h-9 rounded-xl {activeTab === 'extract' ? 'bg-white/20' : 'bg-white/5'} flex items-center justify-center shrink-0 border border-white/5">
          <svg class="w-5 h-5" fill="none" stroke="currentColor" stroke-width="1.7" viewBox="0 0 24 24">
            <path d="M4 4h16v12H4zM7 8h4m2 0h4M7 12h10M12 16v6m-3-3 3 3 3-3" />
          </svg>
        </div>
        {#if !collapsed}
          <div class="text-start flex-1 min-w-0 leading-tight">
            <span class="block text-[15px] font-semibold">{t("nav.extract")}</span>
          </div>
        {/if}
      </button>

      <!-- 8. Plugins -->
      <button
        class="order-8 w-full flex gap-3.5 items-center {collapsed ? 'px-2 justify-center' : 'px-3.5'} h-[60px] rounded-xl transition-all duration-100 ease-out border border-transparent cursor-pointer {(activeTab === 'plugins' || activeTab.startsWith('plugin:'))
          ? 'bg-gradient-to-r from-indigo-700 to-purple-800 text-white shadow-lg shadow-indigo-500/20 border-indigo-400/50 bg-clip-padding'
          : 'text-gray-400 hover:bg-indigo-500/10 hover:text-indigo-300 hover:border-indigo-500/20'}"
        onclick={() => onTabChange("plugins")} onmouseenter={() => onTabPreload?.("plugins")} onfocus={() => onTabPreload?.("plugins")}
        aria-current={(activeTab === "plugins" || activeTab.startsWith("plugin:")) ? "page" : undefined}
        title={collapsed ? t("nav.plugins") : undefined}
        aria-label={collapsed ? t("nav.plugins") : undefined}
      >
        <div class="w-9 h-9 rounded-xl {(activeTab === 'plugins' || activeTab.startsWith('plugin:')) ? 'bg-white/20' : 'bg-white/5'} flex items-center justify-center shrink-0 border border-white/5">
          <svg class="w-5 h-5" fill="none" stroke="currentColor" viewBox="0 0 24 24"><path stroke-linecap="round" stroke-linejoin="round" stroke-width="2" d="M11 4a2 2 0 114 0v1a1 1 0 001 1h3a1 1 0 011 1v3a1 1 0 01-1 1h-1a2 2 0 100 4h1a1 1 0 011 1v3a1 1 0 01-1 1h-3a1 1 0 01-1-1v-1a2 2 0 10-4 0v1a1 1 0 01-1 1H7a1 1 0 01-1-1v-3a1 1 0 00-1-1H4a2 2 0 110-4h1a1 1 0 001-1V7a1 1 0 011-1h3a1 1 0 001-1V4z"/></svg>
        </div>
        {#if !collapsed}
          <div class="text-start flex-1 min-w-0 leading-tight">
            <span class="block text-[15px] font-semibold {(activeTab === 'plugins' || activeTab.startsWith('plugin:')) ? 'text-white' : ''}">{t("nav.plugins")}</span>
          </div>
        {/if}
      </button>

      <!-- 9. Experimental -->
      {#if experimentalUnlocked}
        <button
          class="order-9 w-full flex gap-3.5 items-center {collapsed ? 'px-2 justify-center' : 'px-3.5'} h-[60px] rounded-xl transition-all duration-100 ease-out border border-transparent cursor-pointer {activeTab ===
          'experimental'
            ? 'bg-gradient-to-r from-amber-600 to-orange-700 text-white shadow-lg shadow-amber-500/22 shadow-orange-600/20 border-amber-500/30 bg-clip-padding'
            : 'text-gray-400 hover:bg-amber-500/10 hover:text-amber-400 hover:border-amber-500/20'}"
          onclick={() => onTabChange("experimental")} onmouseenter={() => onTabPreload?.("experimental")} onfocus={() => onTabPreload?.("experimental")}
          aria-current={activeTab === "experimental" ? "page" : undefined}
          title={collapsed ? t("nav.experimental") : undefined}
          aria-label={collapsed ? t("nav.experimental") : undefined}
        >
          <div class="w-9 h-9 rounded-xl {activeTab === 'experimental' ? 'bg-white/20' : 'bg-white/5'} flex items-center justify-center flex-shrink-0 relative transition-all duration-100 ease-out border border-white/5">
            <svg class="w-5 h-5" fill="none" stroke="currentColor" viewBox="0 0 24 24">
              <path stroke-linecap="round" stroke-linejoin="round" stroke-width="2" d="M19.428 15.428a2 2 0 00-1.022-.547l-2.387-.477a6 6 0 00-3.86.517l-.318.158a6 6 0 01-3.86.517L6.05 15.21a2 2 0 00-1.806.547M8 4h8l-1 1v5.172a2 2 0 00.586 1.414l5 5c1.26 1.26.367 3.414-1.415 3.414H4.828c-1.782 0-2.674-2.154-1.414-3.414l5-5A2 2 0 009 10.172V5L8 4z" />
            </svg>
          </div>
          {#if !collapsed}
            <div class="text-start flex-1 min-w-0 leading-tight">
              <span class="block text-[15px] font-semibold {activeTab === 'experimental' ? 'text-white' : ''}">{t("nav.experimental")}</span>
            </div>
          {/if}
        </button>
      {/if}
    {/if}

    <!-- Expert Mode + AI Kill Switch at the bottom of the nav -->
    <div class="order-10 mt-auto pt-2 flex flex-col gap-2 shrink-0">
      <button type="button" onclick={openInbox} aria-label={t("notifications.title")} aria-haspopup="dialog" aria-expanded={showInbox}
        title={collapsed ? t("notifications.title") : undefined}
        class="relative flex min-h-11 items-center gap-3 rounded-xl border border-white/10 bg-white/[0.03] px-3 py-2 text-sm font-semibold text-gray-300 transition-colors hover:border-indigo-400/30 hover:bg-indigo-500/10 hover:text-indigo-200 focus-visible:outline-2 focus-visible:outline-indigo-400 {collapsed ? 'justify-center' : ''}">
        <svg class="h-5 w-5 shrink-0" fill="none" stroke="currentColor" viewBox="0 0 24 24" aria-hidden="true"><path stroke-linecap="round" stroke-linejoin="round" stroke-width="1.8" d="M4 4h16v12l-4 4H8l-4-4V4zm0 10h5l2 3h2l2-3h5" /></svg>
        {#if !collapsed}<span>{t("notifications.title")}</span>{/if}
        {#if inboxUnread}<span class="absolute end-2 top-2 h-2 w-2 rounded-full {hasSettingsActionNotification && !settingsNotificationRead ? 'bg-amber-400' : 'bg-indigo-400'} ring-2 ring-gray-900"><span class="sr-only">{t("notifications.unread")}</span></span>{/if}
      </button>
      {#if supportLogStore.recording}
        <button type="button" onclick={() => { settingsSection = "diagnostics"; onTabChange("settings"); }} class="rounded-xl border border-rose-500/30 bg-rose-500/10 px-3 py-2 text-xs text-rose-300 flex items-center justify-center gap-2" title={supportLogStore.path || t("supportLogs.recording")} aria-label={t("supportLogs.recording")}>
          <span class="w-2 h-2 shrink-0 rounded-full bg-rose-500 animate-pulse"></span>
          {#if !collapsed}{t("supportLogs.recording")}{/if}
        </button>
      {/if}
      <SidebarToggle label={t("nav.expertMode")} title={uiMode.expertMode ? t("nav.expertModeOn") : t("nav.expertModeOff")}
        {collapsed} active={uiMode.expertMode} ontoggle={() => uiMode.toggleExpertMode()}
        iconPath="M10.5 6h9.75M10.5 6a1.5 1.5 0 11-3 0m3 0a1.5 1.5 0 10-3 0M3.75 6H7.5m3 12h9.75m-9.75 0a1.5 1.5 0 011.5 1.5m-1.5-1.5a1.5 1.5 0 10-3 0M3.75 18H7.5m9-6h3.75m-3.75 0a1.5 1.5 0 01-3 0m3 0a1.5 1.5 0 00-3 0m-9.75 0h9.75" />
      <SidebarToggle label={t("nav.aiKillSwitch")} title={aiStore.killSwitchActive ? t("nav.aiKillSwitchOn") : t("nav.aiKillSwitchOff")}
        {collapsed} active={aiStore.killSwitchActive} activity={aiStore.hasActiveAiProcess}
        ontoggle={() => aiStore.toggleKillSwitch()}
        iconPath="M9 3v2m6-2v2M9 19v2m6-2v2M5 9H3m2 6H3m18-6h-2m2 6h-2M7 19h10a2 2 0 002-2V7a2 2 0 00-2-2H7a2 2 0 00-2 2v10a2 2 0 002 2zM9 9h6v6H9V9z" />
    </div>
  </nav>

  <div class="h-[92px] px-4 border-t border-white/10 bg-gray-900 flex items-center shrink-0">
    <div class="w-full {collapsed ? 'flex items-center justify-center' : ''}">
      {#if collapsed}
        <a href={repoUrl} target="_blank" rel="noopener noreferrer" class="flex-shrink-0 transition-all hover:scale-110 active:scale-95 duration-150 flex items-center justify-center w-8 h-8 rounded-lg hover:bg-white/5 text-gray-400 hover:text-white border border-transparent hover:border-white/5" title={t("about.repository")} aria-label={t("about.repository")}>
          <svg class="w-6 h-6 shrink-0" fill="currentColor" viewBox="0 0 24 24" aria-hidden="true">
            <path fill-rule="evenodd" d="M12 2C6.477 2 2 6.484 2 12.017c0 4.425 2.865 8.18 6.839 9.504.5.092.682-.217.682-.483 0-.237-.008-.868-.013-1.703-2.782.605-3.369-1.343-3.369-1.343-.454-1.158-1.11-1.466-1.11-1.466-.908-.62.069-.608.069-.608 1.003.07 1.531 1.032 1.531 1.032.892 1.53 2.341 1.088 2.91.832.092-.647.35-1.088.636-1.338-2.22-.253-4.555-1.113-4.555-4.951 0-1.093.39-1.988 1.029-2.688-.103-.253-.446-1.272.098-2.65 0 0 .84-.27 2.75 1.05A9.564 9.564 0 0112 6.844c.85.004 1.705.115 2.504.337 1.909-1.296 2.747-1.027 2.747-1.027.546 1.379.202 2.398.1 2.651.64.7 1.028 1.595 1.028 2.688 0 3.848-2.339 4.695-4.566 4.943.359.309.678.92.678 1.855 0 1.338-.012 2.419-.012 2.747 0 .268.18.58.688.482A10.019 10.019 0 0022 12.017C22 6.484 17.522 2 12 2z" clip-rule="evenodd" />
          </svg>
        </a>
      {:else}
        <div class="flex items-center justify-between w-full">
          <div class="flex items-center gap-2.5 min-w-0">
            <a href={authorUrl} target="_blank" rel="noopener noreferrer" class="flex-shrink-0 transition-transform hover:scale-110 active:scale-95 duration-150 inline-block" title="Pierpaolo Spadafora">
              <img src={authorIconUrl} alt="Pierpaolo Spadafora" class="w-9 h-9 rounded-full border border-white/10 shadow-sm" />
            </a>
            <div class="flex flex-col gap-1 min-w-0">
              <button type="button" onclick={openInbox} class="text-start text-[15px] font-semibold text-gray-200 hover:text-indigo-400 transition-colors truncate leading-none">
                {appVersionNum || "…"}
              </button>
              <a href={licenseUrl} target="_blank" rel="noopener noreferrer" class="text-xs text-gray-400 hover:text-indigo-400 transition-colors leading-none">
                {appLicense || "GPL-3.0"}
              </a>
            </div>
          </div>

          <div class="flex items-center gap-1 shrink-0">
            <button type="button" onclick={() => showSupportModal = true} class="flex h-9 w-9 items-center justify-center rounded-lg border border-transparent text-gray-400 transition-colors duration-150 hover:border-pink-400/20 hover:bg-pink-500/10 hover:text-pink-300 cursor-pointer" title={t("about.sponsor")} aria-label={t("about.sponsor")}>
              <svg class="h-5 w-5" fill="none" stroke="currentColor" viewBox="0 0 24 24" aria-hidden="true"><path stroke-linecap="round" stroke-linejoin="round" stroke-width="1.8" d="M20.84 4.61a5.5 5.5 0 00-7.78 0L12 5.67l-1.06-1.06a5.5 5.5 0 00-7.78 7.78L12 21.23l8.84-8.84a5.5 5.5 0 000-7.78z" /></svg>
            </button>
            <a href={repoUrl} target="_blank" rel="noopener noreferrer" class="flex h-9 w-9 items-center justify-center rounded-lg border border-transparent text-gray-400 transition-colors duration-150 hover:border-white/5 hover:bg-white/5 hover:text-white" title={t("about.repository")} aria-label={t("about.repository")}>
              <svg class="h-6 w-6" fill="currentColor" viewBox="0 0 24 24" aria-hidden="true"><path fill-rule="evenodd" d="M12 2C6.477 2 2 6.484 2 12.017c0 4.425 2.865 8.18 6.839 9.504.5.092.682-.217.682-.483 0-.237-.008-.868-.013-1.703-2.782.605-3.369-1.343-3.369-1.343-.454-1.158-1.11-1.466-1.11-1.466-.908-.62.069-.608.069-.608 1.003.07 1.531 1.032 1.531 1.032.892 1.53 2.341 1.088 2.91.832.092-.647.35-1.088.636-1.338-2.22-.253-4.555-1.113-4.555-4.951 0-1.093.39-1.988 1.029-2.688-.103-.253-.446-1.272.098-2.65 0 0 .84-.27 2.75 1.05A9.564 9.564 0 0112 6.844c.85.004 1.705.115 2.504.337 1.909-1.296 2.747-1.027 2.747-1.027.546 1.379.202 2.398.1 2.651.64.7 1.028 1.595 1.028 2.688 0 3.848-2.339 4.695-4.566 4.943.359.309.678.92.678 1.855 0 1.338-.012 2.419-.012 2.747 0 .268.18.58.688.482A10.019 10.019 0 0022 12.017C22 6.484 17.522 2 12 2z" clip-rule="evenodd" /></svg>
            </a>
          </div>
        </div>
      {/if}
    </div>
  </div>
</aside>

<SupportModal show={showSupportModal} onclose={() => showSupportModal = false} />

{#if showInbox}
  <NotificationInbox hash={aiStore.killSwitchActive ? "" : settingsHash} releaseUrl={releasesUrl}
    onclose={() => showInbox = false}
    onsettings={(section) => { showInbox = false; if (onSettingsAction) onSettingsAction(section, `notification-${section}`); else { settingsSection = section; onTabChange("settings"); } }} />
{/if}
