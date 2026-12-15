<script lang="ts">
  import { onDestroy } from "svelte";
  import { currentLanguage } from "$lib/i18n";
  import type { PluginExtension, PluginFilterRequest } from "$lib/services/pluginClient";
  import { pluginsStore } from "$lib/stores/pluginsStore.svelte";
  import { uiMode } from "$lib/stores/uiModeStore.svelte";
  import ToggleRow from "./ToggleRow.svelte";


  interface Props {
    point: PluginExtension["type"];
    active: boolean;
    requests?: PluginFilterRequest[];
  }

  let { point, active, requests = $bindable() }: Props = $props();
  let selected = $state<Record<string, boolean>>({});
  let inputs = $state<Record<string, Record<string, unknown> | null>>({});
  const filters = $derived(point === "flashcards.filter");
  const entries = $derived(uiMode.expertMode ? pluginsStore.enabledPlugins.flatMap(plugin =>
    (plugin.manifest.extensions ?? []).filter(ext => ext.type === point).map(ext => ({
      plugin, ext, key: [plugin.id, plugin.version, plugin.updatedAt, ext.id].join(":"),
    }))
  ) : []);

  $effect(() => {
    if (filters) {
      requests = entries.filter(({ key }) => selected[key]).map(({ plugin, ext, key }) => ({
        pluginId: plugin.id, id: ext.id, locale: $currentLanguage, values: $state.snapshot(inputs[key] ?? null),
      }));
    }
  });

  onDestroy(() => {
    if (filters) requests = [];
  });
</script>

{#each entries as { plugin, ext, key } (key)}
  <section class={filters ? "space-y-2" : "glass-card min-w-0 p-4"} data-extension={point}>
    <ToggleRow label={plugin.name + " · " + ext.label} wrapLabel accent="amber"
      checked={!!selected[key]} onchange={(checked) => { inputs[key] = null; selected[key] = checked; }} />
    {#if selected[key]}
      {#await import("./PluginRenderer.svelte") then module}
        <module.default embedded {active} pluginId={plugin.id} screen={ext.id}
          onValues={filters ? (values) => { inputs[key] = values; } : undefined} />
      {/await}
    {/if}
  </section>
{/each}
