<script module lang="ts">
  export {
    applyPatchToTree,
    isSafeExternalUrl,
    normalizePagination,
  } from "./plugin-renderer/pluginTree";
</script>

<script lang="ts">
  import { onDestroy, onMount, untrack, type Snippet } from "svelte";
  import { get } from "svelte/store";
  import {
    pluginRender,
    pluginDispatchEvent,
    type ButtonWidget,
    type CheckboxWidget,
    type PathInputWidget,
    type PasswordInputWidget,
    type PluginFooter,
    type PluginPatch,
    type TextInputWidget,
    type WidgetNode,
  } from "$lib/services/pluginClient";
  import { currentLanguage, locale } from "$lib/i18n";
  import { pluginsStore } from "$lib/stores/pluginsStore.svelte";
  import { snackbar } from "$lib/stores/snackbarStore.svelte";
  import { uiMode } from "$lib/stores/uiModeStore.svelte";
  import { settledScroll } from "$lib/utils/settledScroll";
  import { setupWebviewDragDrop } from "$lib/utils/dragDrop";
  import FooterActions from "$lib/components/FooterActions.svelte";
  import PathPickerField from "$lib/components/PathPickerField.svelte";
  import PathPreviewModal from "$lib/modals/PathPreviewModal.svelte";
  import SearchableSelect from "$lib/components/SearchableSelect.svelte";
  import PluginWidgetIcon from "./plugin-renderer/PluginWidgetIcon.svelte";
  import PluginHintAndLink from "./plugin-renderer/PluginHintAndLink.svelte";
  import PluginTextFieldWidget from "./plugin-renderer/PluginTextFieldWidget.svelte";
  import PluginListWidget from "./plugin-renderer/PluginListWidget.svelte";
  import PluginMediaPlayerWidget from "./plugin-renderer/PluginMediaPlayerWidget.svelte";
  import PluginPaginationWidget from "./plugin-renderer/PluginPaginationWidget.svelte";
  import PluginSettingsWidget from "./plugin-renderer/PluginSettingsWidget.svelte";
  import PluginFileOutputWidget from "./plugin-renderer/PluginFileOutputWidget.svelte";
  import {
    applyPatchToFooter,
    applyPatchToTree,
    buildLanguageSelectOptions,
    cardAccentClasses,
    collectMediaPlayerPaths,
    collectWidgetDefaults,
    findButton,
    findWidget,
    footerNodes,
    formatGap,
    getButtonVariantClass,
    getImageAspectClass,
    getRowAlign,
    getRowChildClass,
    getRowChildStyle,
    getTextSizeClass,
    getTextVariantClass,
    hasFileDrop,
    hasFooterContent,
    headerButtons,
    inTitleBar,
    isMissingRequiredInput,
    isSafeExternalUrl,
    visibleRowChildren,
  } from "./plugin-renderer/pluginTree";
  import {
    browsePluginPath,
    copyPluginPath,
    createMediaUrlResolver,
    openPluginPath,
    openSafeUrl,
    pulseOutline,
    resolvePathDefaultDirs,
    savePluginSettings,
    triggerPluginSnackbar,
  } from "./plugin-renderer/pluginRuntime";

  interface Props {
    pluginId: string;
    screen?: string;
    embedded?: boolean;
    onValues?: (values: Record<string, unknown> | null) => void;
    active?: boolean;
    initialRoot?: WidgetNode | null;
    header?: Snippet<[Snippet, () => void, boolean]>;
    fallbackFooter?: Snippet;
    onExit?: () => void;
  }

  let {
    pluginId,
    screen = "main",
    embedded = false,
    onValues,
    active = true,
    initialRoot = null,
    header,
    fallbackFooter,
    onExit,
  }: Props = $props();

  let t = $derived($locale);
  let activeProgress = $derived(pluginsStore.getProgress(pluginId));
  let currentScreen = $state(untrack(() => screen));
  let previousScreens = $state<string[]>([]);
  let uiRoot = $state<WidgetNode | null>(null);
  let uiFooter = $state<PluginFooter | null>(null);
  let values = $state<Record<string, any>>({});
  let renderer: HTMLDivElement;
  let scrollContainer = $state<HTMLDivElement | null>(null);
  let loading = $state(false);
  let actionLoading = $state<string | null>(null);
  let error = $state<string | null>(null);
  let expandedPathNode = $state<PathInputWidget | null>(null);
  let revealedPasswords = $state<Record<string, boolean>>({});
  let brokenImages = $state<Record<string, boolean>>({});
  let resolvedMediaUrls = $state<Record<string, string>>({});
  let failedMediaPaths = $state<Record<string, boolean>>({});
  let mediaElementErrors = $state<Record<string, boolean>>({});
  const initializedDefaultDirs = new Set<string>();
  const mediaResolver = createMediaUrlResolver();

  $effect(() => {
    if (onValues) {
      const current = uiRoot && !loading && !error && !actionLoading ? $state.snapshot(values) : null;
      untrack(() => onValues?.(current));
    }
  });

  function clearMediaErrorState(): void {
    brokenImages = {};
    failedMediaPaths = {};
    mediaElementErrors = {};
  }

  $effect(() => {
    const paths: string[] = [];
    collectMediaPlayerPaths(uiRoot, paths);
    for (const node of footerNodes(uiFooter)) collectMediaPlayerPaths(node, paths);
    if (paths.length > 0) void mediaResolver.resolveLocalMediaUrls(paths, resolvedMediaUrls, failedMediaPaths);
  });

  let lastRoot: WidgetNode | null = null;
  $effect(() => {
    if (initialRoot && initialRoot !== lastRoot) {
      lastRoot = initialRoot;
      clearMediaErrorState();
      uiRoot = initialRoot;
      collectWidgetDefaults(uiRoot, values, true);
      void resolvePathDefaultDirs(uiRoot, values, initializedDefaultDirs);
      triggerPluginSnackbar({ root: initialRoot });
    }
  });

  let lastPluginScreenKey = untrack(() => `${pluginId}:${screen}`);
  $effect(() => {
    const nextKey = `${pluginId}:${screen}`;
    if (nextKey !== lastPluginScreenKey) {
      lastPluginScreenKey = nextKey;
      clearMediaErrorState();
    }
  });

  function syncTreeState(root: WidgetNode | null, footer: PluginFooter | null, syncPagination = false): void {
    if (root) {
      collectWidgetDefaults(root, values, syncPagination);
      void resolvePathDefaultDirs(root, values, initializedDefaultDirs);
    }
    for (const node of footerNodes(footer)) {
      collectWidgetDefaults(node, values, syncPagination);
      void resolvePathDefaultDirs(node, values, initializedDefaultDirs);
    }
  }

  export function applyPatch(patch: PluginPatch): void {
    if (patch.values) Object.assign(values, patch.values);
    if (uiRoot) uiRoot = applyPatchToTree(uiRoot, patch);
    if (uiFooter) uiFooter = applyPatchToFooter(uiFooter, patch);
    syncTreeState(uiRoot, uiFooter);
  }

  function applyRootAndFooter(root?: WidgetNode | null, footer?: PluginFooter | null, patch?: PluginPatch): void {
    if (root) {
      clearMediaErrorState();
      uiRoot = root;
      uiFooter = hasFooterContent(footer) ? footer! : null;
      syncTreeState(uiRoot, uiFooter, true);
    } else if (footer !== undefined) {
      uiFooter = hasFooterContent(footer) ? footer : null;
      syncTreeState(null, uiFooter, true);
    }
    if (patch) applyPatch(root ? { values: patch.values } : patch);
  }

  let disposed = false;

  onDestroy(() => {
    disposed = true;
  });

  async function loadScreen(targetScreen = currentScreen): Promise<boolean> {
    if (disposed || !pluginId || loading || actionLoading !== null) return false;
    loading = true;
    error = null;
    try {
      const res = await pluginRender(pluginId, targetScreen, {}, get(currentLanguage), uiMode.expertMode);
      if (disposed) return false;
      triggerPluginSnackbar(res);
      if (!res?.root) return false;
      currentScreen = targetScreen;
      applyRootAndFooter(res.root, res.footer);
      return true;
    } catch (e: any) {
      if (disposed) return false;
      error = e?.message || String(e);
      if (uiRoot) snackbar.show(error ?? "", "error");
      return false;
    } finally {
      if (!disposed) loading = false;
    }
  }

  async function goBack() {
    if (disposed || loading || actionLoading !== null) return;
    const previous = previousScreens.at(-1);
    if (!previous) onExit?.();
    else if (await loadScreen(previous) && !disposed) previousScreens = previousScreens.slice(0, -1);
  }

  const acceptsFileDrop = $derived(hasFileDrop(uiRoot) || footerNodes(uiFooter).some(hasFileDrop));
  $effect(() => {
    if (!active || !acceptsFileDrop) return;
    return setupWebviewDragDrop({
      isActive: () => active,
      setDraggingOver: () => {},
      onDrop(paths, position) {
        if (!position || paths.length !== 1 || actionLoading !== null) return;
        const target = document.elementFromPoint(position.x, position.y)?.closest<HTMLElement>("[data-plugin-file-drop]");
        if (!target || !renderer?.contains(target)) return;
        const node = findWidget(uiRoot, uiFooter, target.dataset.pluginFileDrop ?? "");
        if (node?.type !== "pathInput" || !node.drop || node.disabled || node.pickerType !== "file") return;
        const path = paths[0];
        const extensions = node.filters?.flatMap(filter => filter.extensions) ?? [];
        if (extensions.length && !extensions.some(ext => ext === "*" || path.toLowerCase().endsWith("." + ext.toLowerCase()))) return;
        values[node.id] = path;
        void handleAction(node.id, "change");
      },
    });
  });

  function activateButton(node: ButtonWidget) {
    if (loading || actionLoading !== null) return;
    if ((node.disabled || isMissingRequiredInput(node, values)) && node.disabledFocus) {
      const target = Array.from(renderer.querySelectorAll<HTMLElement>("[id]"))
        .find(element => element.id === `widget-${node.disabledFocus}`);
      if (target) {
        target.focus();
        pulseOutline(target);
      }
      return;
    }
    void handleAction(node.id);
  }

  function handleSubmitTextField(node: TextInputWidget | PasswordInputWidget): void {
    const button = node.submitAction ? findButton(uiRoot, uiFooter, node.submitAction) : undefined;
    if (button) activateButton(button);
    else void handleAction(node.submitAction || node.id, node.submitAction ? "click" : "submit");
  }

  function toggleCheckbox(node: CheckboxWidget): void {
    if (node.disabled) return;
    values[node.id] = !values[node.id];
    void handleAction(node.id, "change");
  }

  export async function handleAction(widgetId: string, eventType: string = "click"): Promise<void> {
    if (disposed || loading || actionLoading !== null) return;
    const button = findButton(uiRoot, uiFooter, widgetId);
    if (button && (button.disabled || isMissingRequiredInput(button, values))) return;
    actionLoading = widgetId;
    error = null;
    try {
      const res = await pluginDispatchEvent(
        pluginId,
        {
          screen: currentScreen,
          widgetId,
          eventType,
          values: $state.snapshot(values),
          expertMode: uiMode.expertMode,
        },
        get(currentLanguage),
        uiMode.expertMode
      );
      if (disposed) return;
      if (res) {
        triggerPluginSnackbar(res);
        if (res.root && typeof res.screen === "string" && res.screen.trim() && res.screen !== currentScreen) {
          previousScreens = [...previousScreens, currentScreen];
          currentScreen = res.screen;
        }
        applyRootAndFooter(res.root, res.footer, res.patch);
        if (res.root && res.scrollTop) scrollContainer?.scrollTo?.({ top: 0, behavior: "smooth" });
      }
    } catch (e: any) {
      if (disposed) return;
      const msg = e?.message || String(e);
      error = msg;
      snackbar.show(msg, "error");
    } finally {
      if (!disposed) actionLoading = null;
    }
  }

  $effect(() => {
    if (active && pluginId && !initialRoot) untrack(() => { if (!uiRoot) void loadScreen(); });
  });

  onMount(() => {
    const handleUpdate = (e: Event) => {
      if (disposed) return;
      const detail = (e as CustomEvent).detail;
      if (detail && detail.pluginId === pluginId && ((!embedded && !detail.screen) || detail.screen === currentScreen)) {
        applyRootAndFooter(detail.root, detail.footer, detail.patch);
      }
    };
    window.addEventListener("vesta-plugin-ui-update", handleUpdate);
    return () => window.removeEventListener("vesta-plugin-ui-update", handleUpdate);
  });
</script>

{#snippet renderNode(node: WidgetNode, inHeader = false)}
  {#if !node.hidden && (!node.expertOnly || uiMode.expertMode) && (!header || !inTitleBar(node) || inHeader)}
    {#if node.type === "column"}
      <div class="flex flex-col w-full" style="gap: {formatGap(node.gap)}">
        {#each node.children as child}{@render renderNode(child)}{/each}
      </div>

    {:else if node.type === "row"}
      <div class="flex flex-row flex-wrap w-full {getRowAlign(node.align)}" style="gap: {formatGap(node.gap)}">
        {#each visibleRowChildren(node, uiMode.expertMode, !!header) as child, index}
          {#if index > 0 && node.separator === "or"}
            <span class="self-center text-sm" style:color="var(--muted)">{t("common.or")}</span>
          {/if}
          <div class={getRowChildClass(child)} style={getRowChildStyle(child)}>{@render renderNode(child)}</div>
        {/each}
      </div>

    {:else if node.type === "card"}
      <div class="glass-card p-5 flex flex-col gap-4 w-full">
        {#if node.title || node.subtitle || node.icon}
          <div class="flex flex-col gap-1">
            {#if node.title || node.icon}
              <h3 class="text-base font-semibold flex items-center gap-2 {cardAccentClasses[node.accent ?? 'indigo'] ?? 'text-indigo-400'}">
                {#if node.icon}<PluginWidgetIcon name={node.icon} class="w-5 h-5 shrink-0" />{/if}
                {#if node.title}<span>{node.title}</span>{/if}
              </h3>
            {/if}
            {#if node.subtitle}<p class="text-xs text-gray-400">{node.subtitle}</p>{/if}
          </div>
        {/if}
        {#each node.children ?? [] as child}{@render renderNode(child)}{/each}
      </div>

    {:else if node.type === "text"}
      <p class="{getTextVariantClass(node.variant)} {getTextSizeClass(node.size)} leading-relaxed" class:plugin-warning-text={node.variant === "warning"}>{node.text}</p>

    {:else if node.type === "heading"}
      <div class="flex items-center gap-2">
        {#if node.icon}
          <PluginWidgetIcon name={node.icon} class={node.level === 1 ? "w-6 h-6 text-indigo-400 shrink-0" : "w-4 h-4 text-indigo-400 shrink-0"} />
        {/if}
        {#if node.level === 1}<h1 class="text-2xl font-bold text-white tracking-tight">{node.text}</h1>
        {:else if node.level === 3}<h3 class="text-base font-semibold text-gray-200">{node.text}</h3>
        {:else if node.level === 4}<h4 class="text-sm font-semibold text-gray-300">{node.text}</h4>
        {:else}<h2 class="text-lg font-semibold text-white">{node.text}</h2>{/if}
      </div>

    {:else if node.type === "link" || node.type === "externalLink"}
      <a href={isSafeExternalUrl(node.url) ? node.url : undefined} target="_blank" rel="noopener noreferrer"
        onclick={(e) => { e.preventDefault(); openSafeUrl(node.url); }}
        class="text-indigo-400 hover:text-indigo-300 hover:underline inline-flex items-center gap-1.5 text-xs font-semibold transition-colors cursor-pointer">
        <PluginWidgetIcon name={node.icon || "external"} class="w-3.5 h-3.5 shrink-0" />
        {node.label}
      </a>

    {:else if node.type === "textArea"}
      <div class="field flex flex-col gap-1.5 w-full">
        <label for="widget-{node.id}" class="text-xs font-medium text-gray-300">{node.label}</label>
        <textarea id="widget-{node.id}" bind:value={values[node.id]} rows={Math.min(20, Math.max(2, Math.floor(node.rows || 4)))}
          maxlength={node.maxLength} placeholder={node.placeholder} title={node.tooltip} disabled={node.disabled}
          readonly={node.readOnly} class="input-modern w-full resize-y px-3 py-2 text-sm"></textarea>
      </div>

    {:else if node.type === "textInput"}
      <PluginTextFieldWidget {node} value={values[node.id] ?? ""} onValueChange={(v) => { values[node.id] = v; }} onSubmit={handleSubmitTextField} />

    {:else if node.type === "passwordInput"}
      <PluginTextFieldWidget {node} value={values[node.id] ?? ""} revealed={!!revealedPasswords[node.id]}
        onValueChange={(v) => { values[node.id] = v; }}
        onToggleReveal={() => { revealedPasswords[node.id] = !revealedPasswords[node.id]; }}
        onSubmit={handleSubmitTextField} />

    {:else if node.type === "numberInput"}
      <div class="field flex flex-col gap-1.5 w-full">
        {#if node.label}<label for="widget-{node.id}" class="text-xs font-medium text-gray-400">{node.label}</label>{/if}
        <input id="widget-{node.id}" type="number" min={node.min} max={node.max} step={node.step} disabled={node.disabled}
          bind:value={values[node.id]}
          class="h-10 px-3 rounded-xl border border-white/10 bg-white/5 text-sm text-gray-100 placeholder-gray-500 focus:border-indigo-500 focus:ring-1 focus:ring-indigo-500 outline-none transition-colors disabled:opacity-50" />
        <PluginHintAndLink hint={node.hint} helpText={node.helpText} link={node.link} />
      </div>

    {:else if node.type === "select"}
      <div class="field flex flex-col gap-1.5 w-full">
        {#if node.label}<label for="widget-{node.id}" class="text-xs font-medium text-gray-400">{node.label}</label>{/if}
        <div id="widget-{node.id}">
          <SearchableSelect options={(node.options ?? []).map((opt) => ({ value: opt.value, label: opt.label }))}
            value={String(values[node.id] ?? node.defaultValue ?? "")}
            onchange={(val) => { values[node.id] = val; void handleAction(node.id, "change"); }}
            disabled={node.disabled} searchable={(node.options?.length ?? 0) > 6}
            ariaLabel={node.label ?? node.id} noResultsText={t("common.noResults")} />
        </div>
        <PluginHintAndLink hint={node.hint} helpText={node.helpText} link={node.link} />
      </div>

    {:else if node.type === "segmented"}
      <div class="flex flex-col gap-1.5">
        {#if node.label}<span class="text-xs font-medium text-gray-400">{node.label}</span>{/if}
        <div class="inline-flex p-1 rounded-xl bg-black/40 border border-white/10 gap-1 self-start">
          {#each node.options as opt}
            {@const selected = (values[node.id] ?? node.defaultValue) === opt.value}
            <button type="button" disabled={node.disabled} title={opt.tooltip}
              class="px-3 py-1.5 rounded-lg text-xs font-medium transition-all inline-flex items-center gap-1.5 cursor-pointer {selected ? 'bg-indigo-600 text-white shadow-sm' : 'text-gray-400 hover:text-gray-200 hover:bg-white/5'} disabled:opacity-50"
              onclick={() => { values[node.id] = opt.value; void handleAction(node.id, "change"); }}>
              {#if opt.icon}<PluginWidgetIcon name={opt.icon} class="w-3.5 h-3.5 shrink-0" />{/if}
              <span>{opt.label}</span>
              {#if opt.badge}
                <span class="ml-1 px-1.5 py-0.5 rounded text-[10px] {selected ? 'bg-white/20 text-white' : 'bg-white/10 text-gray-400'}">{opt.badge}</span>
              {/if}
            </button>
          {/each}
        </div>
      </div>

    {:else if node.type === "pathInput"}
      {@const droppable = node.pickerType === "file" && node.drop && !node.disabled}
      <div class="field flex flex-col gap-1 w-full" class:plugin-file-drop={droppable} data-plugin-file-drop={droppable ? node.id : undefined}>
        <PathPickerField label={node.compact ? "" : (node.label ?? "")} value={values[node.id] ?? ""}
          placeholder={node.placeholder ?? t(node.pickerType === "file" ? "plugins.chooseFile" : "plugins.chooseFolder")}
          browseTitle={t("common.browse")} disabled={node.disabled} browseFirst={node.pickerType !== "file"}
          clearLabel={node.clearable !== false && !node.compact && node.pickerType !== "file" ? t("common.clearField") : undefined}
          containerClass={node.compact ? "w-full min-w-0" : ""}
          onexpand={() => { expandedPathNode = node; }}
          onbrowse={() => browsePluginPath(node, values[node.id], (selected) => { values[node.id] = selected; void handleAction(node.id, "change"); })}
          onclear={node.clearable !== false ? () => { values[node.id] = ""; void handleAction(node.id, "change"); } : undefined} />
        {#if droppable}<p class="text-xs text-gray-400">{node.dropHint ?? t("sync.dropFileHere")}</p>{/if}
        <PluginHintAndLink hint={node.hint} helpText={node.helpText} link={node.link} />
      </div>

    {:else if node.type === "languageSelect"}
      <div class="field flex flex-col gap-1.5 w-full" title={node.tooltip}>
        {#if node.label}<label for="widget-{node.id}" class="text-xs font-medium text-gray-400">{node.label}</label>{/if}
        <SearchableSelect options={buildLanguageSelectOptions(node)} value={values[node.id] ?? node.defaultValue ?? "en"}
          onchange={(val) => { values[node.id] = val; void handleAction(node.id, "change"); }}
          disabled={node.disabled} placeholder={node.placeholder ?? t("flashcards.noteTypeLanguagePlaceholder")}
          ariaLabel={node.label} portal={true} />
        <PluginHintAndLink hint={node.hint} helpText={node.helpText} link={node.link} />
      </div>

    {:else if node.type === "checkbox"}
      <button type="button" role="checkbox" aria-checked={Boolean(values[node.id])} disabled={node.disabled} title={node.tooltip}
        class="flex items-center gap-3 p-3 rounded-xl border transition-all text-left cursor-pointer {Boolean(values[node.id]) ? 'border-indigo-500/50 bg-indigo-500/10 text-white' : 'border-white/10 bg-white/[0.03] text-gray-300 hover:bg-white/[0.06]'} disabled:opacity-50"
        onclick={() => toggleCheckbox(node)}
        onkeydown={(e) => { if (e.key === " " || e.key === "Enter") { e.preventDefault(); toggleCheckbox(node); } }}>
        <div class="w-5 h-5 rounded-lg border flex items-center justify-center transition-colors {Boolean(values[node.id]) ? 'border-indigo-400 bg-indigo-600 text-white' : 'border-white/20 bg-black/20 text-transparent'}">
          <svg class="w-3.5 h-3.5" fill="none" stroke="currentColor" stroke-width="2.5" viewBox="0 0 24 24"><path stroke-linecap="round" stroke-linejoin="round" d="M5 13l4 4L19 7"/></svg>
        </div>
        <span class="text-sm font-medium">{node.label}</span>
      </button>

    {:else if node.type === "button"}
      {@const blocked = !!node.disabled || isMissingRequiredInput(node, values) || loading || actionLoading !== null}
      <button type="button" id="widget-{node.id}" data-plugin-button={node.id}
        disabled={blocked && !(!loading && actionLoading === null && node.disabledFocus)}
        aria-disabled={blocked || undefined} title={node.disabled ? node.disabledTooltip ?? node.tooltip : node.tooltip}
        class="relative inline-flex items-center justify-center gap-1.5 font-medium h-10 px-4 text-xs rounded-xl transition-colors disabled:opacity-50 aria-disabled:opacity-50 cursor-pointer disabled:cursor-not-allowed {getButtonVariantClass(node.variant)}"
        onclick={() => activateButton(node)}>
        {#if actionLoading === node.id}
          <svg class="animate-spin -ml-1 mr-1.5 h-3.5 w-3.5 text-white" fill="none" viewBox="0 0 24 24"><circle class="opacity-25" cx="12" cy="12" r="10" stroke="currentColor" stroke-width="4"></circle><path class="opacity-75" fill="currentColor" d="M4 12a8 8 0 018-8V0C5.373 0 0 5.373 0 12h4zm2 5.291A7.962 7.962 0 014 12H0c0 3.042 1.135 5.824 3 7.938l3-2.647z"></path></svg>
        {:else if node.icon}<PluginWidgetIcon name={node.icon} class="w-3.5 h-3.5 shrink-0" gradSuffix={node.id} />{/if}
        {#if node.status === "attention" || node.status === "ready"}
          <span aria-hidden="true" class="plugin-status-dot" class:attention={node.status === "attention"}></span>
        {/if}
        <span>{node.label}</span>
      </button>

    {:else if node.type === "list"}
      <PluginListWidget {node} {actionLoading} {brokenImages} onBrokenImage={(src) => { brokenImages[src] = true; }} onAction={handleAction} />

    {:else if node.type === "table"}
      <div class="w-full overflow-x-auto rounded-xl border border-white/10">
        <table class="w-full text-left text-sm border-collapse">
          <thead class="bg-white/5 border-b border-white/10 text-xs font-semibold text-gray-300 uppercase">
            <tr>{#each node.headers as header}<th scope="col" class="px-4 py-3">{header}</th>{/each}</tr>
          </thead>
          <tbody class="divide-y divide-white/5">
            {#each node.rows as row}
              <tr class="hover:bg-white/[0.02] transition-colors">{#each row as cell}<td class="px-4 py-3 text-gray-200">{cell}</td>{/each}</tr>
            {/each}
          </tbody>
        </table>
      </div>

    {:else if node.type === "image"}
      {@const aspectClass = getImageAspectClass(node.aspect)}
      <div class="w-full overflow-hidden rounded-xl">
        {#if node.src && isSafeExternalUrl(node.src) && !brokenImages[node.src]}
          <img src={node.src} alt={node.alt ?? ""} width={node.width} height={node.height} referrerpolicy="no-referrer"
            onerror={() => { brokenImages[node.src] = true; }}
            class="max-w-full rounded-xl {aspectClass} {node.fit === 'cover' ? 'object-cover w-full h-full' : 'object-contain'}" />
        {:else}
          <div class="grid max-w-full place-items-center rounded-xl bg-black/20 text-gray-500 {aspectClass}"
            style:width={node.width ? `${node.width}px` : undefined} style:height={node.height ? `${node.height}px` : undefined}>
            <PluginWidgetIcon name="film" class="w-8 h-8" />
          </div>
        {/if}
      </div>

    {:else if node.type === "mediaPlayer"}
      <PluginMediaPlayerWidget {node} resolveMediaSrc={(raw) => mediaResolver.resolveMediaSrc(raw, resolvedMediaUrls)}
        {failedMediaPaths} {mediaElementErrors} onMediaError={(key) => { mediaElementErrors[key] = true; }} />

    {:else if node.type === "pagination"}
      <PluginPaginationWidget {node} pageValue={values[node.id]} disabled={loading || actionLoading !== null}
        onPageChange={(nextPage) => { values[node.id] = nextPage; void handleAction(node.id, "change"); }} />

    {:else if node.type === "progress"}
      {@render progressBar(node.value ?? 0, node.max ?? 100, node.label ?? "")}

    {:else if node.type === "fileOutput"}
      <PluginFileOutputWidget {node} onCopyPath={(path) => copyPluginPath(path, t("common.copied"))} onOpenPath={openPluginPath} />

    {:else if node.type === "divider"}
      <hr class="w-full border-t border-white/10 my-2" />

    {:else if node.type === "settings"}
      <PluginSettingsWidget {node} {values} {revealedPasswords} expertMode={uiMode.expertMode}
        onValueChange={(id, val) => { values[id] = val; }}
        onToggleReveal={(key) => { revealedPasswords[key] = !revealedPasswords[key]; }}
        onSave={(fields) => savePluginSettings(pluginId, fields, values)} />
    {/if}
  {/if}
{/snippet}

{#snippet progressBar(value: number, max = 100, label = "", showHeaderWithoutLabel = false, progressId?: string)}
  {@const ratio = Math.min(100, Math.max(0, (value / (max > 0 ? max : 100)) * 100))}
  {@const percent = Math.round(ratio)}
  <div class="w-full flex flex-col gap-1.5" role="progressbar" aria-valuenow={percent} aria-valuemin={0} aria-valuemax={100}
    aria-label={label || progressId || undefined} data-plugin-progress={progressId}>
    {#if label || showHeaderWithoutLabel}
      <div class="flex justify-between text-xs text-gray-400"><span>{label}</span><span>{percent}%</span></div>
    {/if}
    <div class="w-full h-2 rounded-full bg-white/10 overflow-hidden">
      <div class="h-full bg-indigo-500 rounded-full transition-all duration-200" style="width: {ratio}%"></div>
    </div>
  </div>
{/snippet}

{#snippet actions()}
  {#each headerButtons(uiRoot, uiMode.expertMode) as button (button.id)}{@render renderNode(button, true)}{/each}
{/snippet}

{#snippet footerLeft()}<div class="flex items-center gap-3 min-w-0 flex-1">{#each uiFooter?.left ?? [] as child}{@render renderNode(child)}{/each}</div>{/snippet}
{#snippet footerCenter()}<div class="flex items-center gap-3">{#each uiFooter?.center ?? [] as child}{@render renderNode(child)}{/each}</div>{/snippet}
{#snippet footerRight()}<div class="flex items-center gap-3 shrink-0">{#each uiFooter?.right ?? [] as child}{@render renderNode(child)}{/each}</div>{/snippet}

<div bind:this={renderer} class="w-full {embedded ? 'min-w-0' : 'h-full'} flex flex-col">
  {@render header?.(actions, () => { void goBack(); }, loading || actionLoading !== null)}
  <div bind:this={scrollContainer} use:settledScroll class="plugin-renderer select-text w-full flex-1 min-h-0 flex flex-col {embedded ? 'max-h-80 py-2' : 'p-6 [scrollbar-gutter:stable]'} overflow-y-auto overscroll-contain">
    {#if activeProgress.length > 0}
      <div class="mb-4 flex flex-col gap-2 shrink-0" data-testid="plugin-active-progress">
        {#each activeProgress as entry (entry.id)}{@render progressBar(entry.value, 100, entry.label, true, entry.id)}{/each}
      </div>
    {/if}
    {#if loading && !uiRoot}
      <div class="flex-1 flex flex-col items-center justify-center gap-3 text-sm text-gray-400">
        <div class="skeleton w-48 h-6 rounded-lg"></div><div class="skeleton w-72 h-10 rounded-xl"></div><div class="skeleton w-64 h-32 rounded-xl"></div>
      </div>
    {:else if error && !uiRoot}
      <div class="flex-1 flex flex-col items-center justify-center gap-3 text-center p-6">
        <div class="w-12 h-12 rounded-2xl bg-rose-500/10 border border-rose-500/20 text-rose-400 flex items-center justify-center">
          <svg class="w-6 h-6" fill="none" stroke="currentColor" viewBox="0 0 24 24"><path stroke-linecap="round" stroke-linejoin="round" stroke-width="2" d="M12 9v2m0 4h.01m-6.938 4h13.856c1.54 0 2.502-1.667 1.732-3L13.732 4c-.77-1.333-2.694-1.333-3.464 0L3.34 16c-.77 1.333.192 3 1.732 3z"/></svg>
        </div>
        <p class="text-sm font-semibold text-rose-400">{error}</p>
        <button class="btn-secondary text-xs px-4 py-2 mt-2" onclick={() => loadScreen()}>{t("common.retry")}</button>
      </div>
    {:else if uiRoot}
      {@render renderNode(uiRoot)}
    {:else}
      <div class="flex-1 flex flex-col items-center justify-center gap-2 text-gray-500 text-sm"><p>{t("plugins.emptyScreen")}</p></div>
    {/if}
  </div>
  {#if hasFooterContent(uiFooter)}
    <FooterActions
      justify={uiFooter?.left?.length ? "between" : uiFooter?.center?.length ? "center" : "end"}
      left={uiFooter?.left?.length ? footerLeft : undefined}
      center={uiFooter?.center?.length ? footerCenter : undefined}
      right={uiFooter?.right?.length ? footerRight : undefined} />
  {:else if fallbackFooter}
    <FooterActions>{#snippet left()}<div class="w-full flex items-center justify-between gap-4">{@render fallbackFooter()}</div>{/snippet}</FooterActions>
  {/if}
  <PathPreviewModal
    isOpen={!!expandedPathNode}
    title={expandedPathNode?.label || t(expandedPathNode?.pickerType === "file" ? "plugins.chooseFile" : "plugins.chooseFolder")}
    value={expandedPathNode ? String(values[expandedPathNode.id] ?? "") : ""}
    editable={expandedPathNode ? !expandedPathNode.disabled : false}
    placeholder={expandedPathNode?.placeholder ?? ""}
    onclose={() => { expandedPathNode = null; }}
    onsave={(newValue) => { if (!expandedPathNode) return; values[expandedPathNode.id] = newValue; void handleAction(expandedPathNode.id, "change"); }} />
</div>

<style>
  .plugin-action { background: var(--control-bg); border: 1px solid var(--control-border); }
  .plugin-action:hover:not(:disabled):not([aria-disabled="true"]) { background: var(--control-focus-bg); }
  .plugin-action-primary { background: var(--accent); color: var(--accent-text); border-color: var(--accent); }
  .plugin-action-primary:hover:not(:disabled):not([aria-disabled="true"]) { background: var(--accent-strong); }
  .plugin-workflow-flashcards { --workflow-action-color: var(--workflow-flashcards); }
  .plugin-workflow-synchronize { --workflow-action-color: var(--workflow-synchronize); }
  .plugin-workflow-action { color: var(--workflow-action-color); background: color-mix(in srgb, var(--workflow-action-color) 10%, var(--surface-2)); border-color: color-mix(in srgb, var(--workflow-action-color) 30%, transparent); }
  .plugin-workflow-action:hover:not(:disabled):not([aria-disabled="true"]) { background: color-mix(in srgb, var(--workflow-action-color) 18%, var(--surface-2)); }
  .plugin-workflow-action:focus-visible { outline: 2px solid var(--workflow-action-color); outline-offset: 3px; }
  .plugin-action-accent { --action-fill: var(--color-cyan-600); color: var(--text); }
  .plugin-action-danger { --action-fill: var(--color-rose-700); color: var(--text); }
  .plugin-action-success { --action-fill: var(--color-emerald-600); color: var(--text); }
  :is(.plugin-action-accent, .plugin-action-danger, .plugin-action-success) { background: color-mix(in srgb, var(--action-fill) 78%, var(--surface-2)); border-color: color-mix(in srgb, var(--action-fill) 90%, var(--surface-2)); }
  :is(.plugin-action-accent, .plugin-action-danger, .plugin-action-success):hover:not(:disabled):not([aria-disabled="true"]) { background: color-mix(in srgb, var(--action-fill) 90%, var(--surface-2)); }
  .plugin-action:disabled { background: var(--control-bg); border-color: var(--control-border); color: var(--muted); }
  .plugin-settings-button { color: var(--text); }
  .plugin-settings-button:focus-visible { outline: 2px solid var(--color-amber-400); outline-offset: 3px; }
  .plugin-file-drop { border: 1px dashed var(--control-border); border-radius: 0.75rem; padding: 0.75rem; }
  .plugin-status-dot { position: absolute; inset-block-start: -0.12rem; inset-inline-end: -0.12rem; pointer-events: none; box-shadow: 0 0 0 2px var(--bg); inline-size: 0.45rem; block-size: 0.45rem; border-radius: 50%; background: var(--done); }
  .plugin-status-dot.attention { background: var(--color-amber-400); }
  .plugin-warning-text { color: var(--color-amber-400); }
</style>
