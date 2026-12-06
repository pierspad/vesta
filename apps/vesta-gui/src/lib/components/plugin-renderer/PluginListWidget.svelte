<script lang="ts">
  import { currentLanguage } from "$lib/i18n";
  import { languageFlagUrl, localizedLanguageName } from "$lib/config/languages";
  import type { ListWidget } from "$lib/services/pluginClient";
  import PluginWidgetIcon from "./PluginWidgetIcon.svelte";
  import { getListThumbSizeClass, isSafeExternalUrl } from "./pluginTree";

  interface Props {
    node: ListWidget;
    actionLoading: string | null;
    brokenImages: Record<string, boolean>;
    onBrokenImage: (src: string) => void;
    onAction: (widgetId: string, eventType?: string) => void | Promise<void>;
  }

  let { node, actionLoading, brokenImages, onBrokenImage, onAction }: Props = $props();

  let isGrid = $derived(node.layout === "grid");
</script>

<div class="{isGrid ? 'grid grid-cols-1 sm:grid-cols-2 lg:grid-cols-3 gap-3' : 'flex flex-col gap-2'} w-full">
  {#each node.items as item (item.id)}
    {@const primary = item.actions?.find(action => action.id === item.primaryAction)}
    {@const defaultAction = primary ?? item.actions?.[0]}
    <!-- svelte-ignore a11y_no_static_element_interactions -->
    <div
      class="relative flex {isGrid ? 'flex-col items-stretch' : 'items-center justify-between'} p-3.5 rounded-xl border border-white/10 bg-white/[0.03] hover:bg-white/[0.05] transition-colors gap-3"
      ondblclick={(e) => {
        if (actionLoading !== null || !defaultAction) return;
        if ((e.target as HTMLElement | null)?.closest("button, a, input")) return;
        window.getSelection?.()?.removeAllRanges();
        void onAction(defaultAction.id, "click");
      }}
    >
      {#if primary}
        <button
          type="button"
          class="absolute inset-0 rounded-xl cursor-pointer focus-visible:outline-2"
          aria-label={item.title}
          disabled={actionLoading !== null}
          onclick={() => onAction(primary.id, "click")}
        ></button>
      {/if}
      {#if item.image || node.reserveImage}
        <div class="{getListThumbSizeClass(node.imageAspect, node.layout)} rounded-lg bg-black/30 shrink-0 grid place-items-center overflow-hidden text-gray-500">
          {#if item.image && isSafeExternalUrl(item.image) && !brokenImages[item.image]}
            <img
              src={item.image}
              alt=""
              loading="lazy"
              referrerpolicy="no-referrer"
              onerror={() => { if (item.image) onBrokenImage(item.image); }}
              class="w-full h-full object-cover"
            />
          {:else}
            <PluginWidgetIcon name="film" class="w-5 h-5" />
          {/if}
        </div>
      {/if}
      <div class="flex flex-col min-w-0 flex-1">
        <div class="flex items-center gap-2">
          <span class="text-sm font-semibold text-white truncate">{item.title}</span>
          {#if item.badge}
            <span class="px-2 py-0.5 rounded-md text-xs font-medium bg-indigo-500/20 text-indigo-300 border border-indigo-500/30 shrink-0">
              {item.badge}
            </span>
          {/if}
        </div>
        {#if item.language || item.subtitle || (item.meta && item.meta.length > 0)}
          {@const flagUrl = item.language ? languageFlagUrl(item.language) : null}
          {@const langName = item.language ? localizedLanguageName(item.language, $currentLanguage) : null}
          <div class="flex items-center gap-1.5 text-xs text-gray-400 mt-1 flex-wrap">
            {#if item.language && langName}
              <span class="inline-flex items-center gap-1.5 font-medium text-gray-200">
                {#if flagUrl}
                  <img src={flagUrl} alt="" class="w-4 h-3 object-cover rounded-[2px] shrink-0" />
                {/if}
                <span>{langName}</span>
              </span>
              {#if item.subtitle || (item.meta && item.meta.length > 0)}
                <span class="text-gray-600">•</span>
              {/if}
            {/if}
            {#if item.meta && item.meta.length > 0}
              <span>{item.meta.join(" • ")}</span>
              {#if item.subtitle}
                <span class="text-gray-600">•</span>
              {/if}
            {/if}
            {#if item.subtitle}
              <span class="truncate">{item.subtitle}</span>
            {/if}
          </div>
        {/if}
      </div>
      {#if item.actions && item.actions.length > 0}
        <div class="flex items-center gap-2 shrink-0 {isGrid ? 'justify-end mt-auto pt-1' : ''}">
          {#each item.actions as action}
            <button
              type="button"
              title={action.tooltip ?? (action.iconOnly ? action.label : undefined)}
              aria-label={action.iconOnly ? action.label : undefined}
              disabled={actionLoading !== null}
              class="relative text-xs font-semibold px-3 py-1.5 rounded-lg border transition-colors inline-flex items-center gap-1.5 cursor-pointer select-none {action.variant === 'primary' ? 'bg-indigo-600 hover:bg-indigo-500 text-white border-indigo-400/30 shadow-sm' : action.variant === 'accent' ? 'bg-cyan-600/85 hover:bg-cyan-500 text-white border-cyan-400/35 shadow-sm' : action.variant === 'success' ? 'bg-emerald-600/85 hover:bg-emerald-500 text-white border-emerald-400/35 shadow-sm' : action.variant === 'danger' ? 'bg-rose-600 hover:bg-rose-500 text-white border-rose-400/30' : 'bg-indigo-500/15 hover:bg-indigo-500/25 text-indigo-200 border-indigo-400/25'}"
              onclick={() => onAction(action.id, "click")}
            >
              {#if action.icon}
                <PluginWidgetIcon name={action.icon} class="w-3.5 h-3.5 shrink-0" />
              {/if}
              {#if !action.iconOnly || !action.icon}<span>{action.label}</span>{/if}
            </button>
          {/each}
        </div>
      {/if}
    </div>
  {/each}
</div>
