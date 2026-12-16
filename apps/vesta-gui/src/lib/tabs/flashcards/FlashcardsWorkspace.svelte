<script lang="ts">
  import type { Snippet } from "svelte";
  import WorkflowWorkspace from "$lib/components/WorkflowWorkspace.svelte";
  import type { PanelId } from "$lib/utils/flashcardLayout";
  let { columns, easyMode, files, sentences, panel }: {
    columns: 1 | 2 | 3; easyMode: boolean; files: Snippet; sentences?: Snippet; panel: Snippet<[PanelId]>;
  } = $props();

  // Tall panels scroll until their preview reaches the bottom of the viewport.
  // Keep one scroll container and never remount the audio player on resize.
  function pinPreview(node: HTMLElement) {
    const viewport = node.closest<HTMLElement>("[data-workflow-scroll]");
    if (!viewport || typeof ResizeObserver === "undefined") return;
    const observer = new ResizeObserver(() => {
      const offset = Math.min(0, viewport.clientHeight - node.offsetHeight - 8);
      node.style.setProperty("--preview-offset", offset + "px");
    });
    observer.observe(viewport);
    observer.observe(node);
    return { destroy: () => observer.disconnect() };
  }
</script>

<WorkflowWorkspace {files} fitFiles>
  <div class="panels-grid" data-columns={columns} data-easy={easyMode} role="list">
    <div use:pinPreview class="audio-panel relative min-w-0 self-start z-40" role="listitem">{@render panel("audioClips")}</div>
    <div class="secondary">
      <div class="visuals">
        <div class="relative min-w-0 z-30" role="listitem">{@render panel("snapshots")}</div>
        <div class="relative min-w-0 z-20" role="listitem">{@render panel("videoClips")}</div>
      </div>
      <div class="relative min-w-0 z-10 space-y-4" role="listitem">
        {#if !easyMode}{@render panel("cardFilters")}{/if}
        {@render sentences?.()}
      </div>
    </div>
  </div>
</WorkflowWorkspace>

<style>
  .panels-grid :global(.glass-card) {
    background: var(--control-menu-bg);
    backdrop-filter: none;
    -webkit-backdrop-filter: none;
  }
  .panels-grid { display: grid; gap: 1rem; align-items: start; grid-template-columns: minmax(0, 1fr); }
  .secondary, .visuals { display: contents; min-width: 0; }
  .panels-grid[data-columns="2"] { grid-template-columns: repeat(2, minmax(0, 1fr)); }
  .panels-grid[data-columns="2"] .secondary,
  .panels-grid[data-columns="2"] .visuals,
  .panels-grid[data-columns="3"] .visuals { display: flex; flex-direction: column; gap: 1rem; }
  .panels-grid[data-columns="3"] { grid-template-columns: repeat(3, minmax(0, 1fr)); }

  .panels-grid:not([data-columns="1"]) .audio-panel {
    position: sticky;
    top: var(--preview-offset, 0px);
  }
  .panels-grid[data-columns="1"] { gap: .75rem; }
</style>
