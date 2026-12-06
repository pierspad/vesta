<script lang="ts">
  import { locale } from "$lib/i18n";
  import type { FileOutputWidget } from "$lib/services/pluginClient";
  import PluginWidgetIcon from "./PluginWidgetIcon.svelte";

  interface Props {
    node: FileOutputWidget;
    onCopyPath: (path: string) => void | Promise<void>;
    onOpenPath: (path: string, folder?: boolean) => void | Promise<void>;
  }

  let { node, onCopyPath, onOpenPath }: Props = $props();

  let t = $derived($locale);
</script>

<div class="flex items-center justify-between p-3 rounded-xl border border-white/10 bg-white/[0.03] gap-3 w-full">
  <div class="flex flex-col min-w-0 flex-1">
    {#if node.label}
      <span class="text-xs text-gray-400 mb-0.5">{node.label}</span>
    {/if}
    <span class="text-xs font-mono text-gray-200 truncate">{node.path}</span>
  </div>
  <div class="flex items-center gap-1.5 shrink-0">
    <button
      type="button"
      class="p-2 rounded-lg bg-white/5 hover:bg-white/10 text-gray-300 hover:text-white transition-colors"
      title={t("plugins.copyPath")}
      aria-label={t("plugins.copyPath")}
      onclick={() => onCopyPath(node.path)}
    >
      <PluginWidgetIcon name="file" class="w-4 h-4" />
    </button>
    <button
      type="button"
      class="p-2 rounded-lg bg-white/5 hover:bg-white/10 text-gray-300 hover:text-white transition-colors"
      title={t("common.openOutputFile")}
      aria-label={t("common.openOutputFile")}
      onclick={() => onOpenPath(node.path)}
    >
      <PluginWidgetIcon name="external" class="w-4 h-4" />
    </button>
    <button
      type="button"
      class="p-2 rounded-lg bg-white/5 hover:bg-white/10 text-gray-300 hover:text-white transition-colors"
      title={t("common.openOutputFolder")}
      aria-label={t("common.openOutputFolder")}
      onclick={() => onOpenPath(node.path, true)}
    >
      <PluginWidgetIcon name="folder" class="w-4 h-4" />
    </button>
  </div>
</div>
