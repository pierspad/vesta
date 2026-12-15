<script lang="ts">
  import type { Snippet } from "svelte";
  import { settledScroll } from "$lib/utils/settledScroll";
  let { files, children, fitFiles = false, fillViewport = false }: { files: Snippet; children: Snippet; fitFiles?: boolean; fillViewport?: boolean } = $props();
</script>

<div class="flex min-h-0 min-w-0 flex-1 flex-col gap-4" data-testid="workflow-workspace">
  <div class="min-h-0 shrink-0 overflow-y-auto overscroll-contain {fitFiles ? 'flex flex-col max-h-[min(60%,max(20rem,45%))]' : 'max-h-[45%]'}" data-testid="pinned-files">{@render files()}</div>
  <div use:settledScroll class="min-h-0 flex-1 {fillViewport ? 'flex flex-col' : ''} overflow-y-auto overscroll-contain scrollbar-thin pr-2 pb-2" data-testid="settings-scroll" data-workflow-scroll>
    {@render children()}
  </div>
</div>
