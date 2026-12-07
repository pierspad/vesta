<script lang="ts">
  import type { Snippet } from "svelte";

  /**
   * Fixed bottom bar for tabs. The visual contract (h-[92px], top border,
   * gray-900 background) is already identical in FlashcardsTab, SyncTab,
   * RefineTab, TranscribeTab, TranslateTab, and AlignTab — extracted here
   * so each tab doesn't rewrite it by hand (and diverge, as happened with
   * Settings' "Reset to Defaults" button).
   */
  interface Props {
    /** "between" (default, secondary action on left + primary on right), "end", or "center". */
    justify?: "between" | "end" | "center";
    wrap?: boolean;
    left?: Snippet;
    right?: Snippet;
    /** Third centered group (e.g., Autosync in SyncTab). When present, left/right/center become 3 flex-1 columns (start/center/end) instead of sharing `justify`. */
    center?: Snippet;
    /** Absolute layer behind left/right, e.g., the animated progress overlay in Transcribe/Translate. */
    background?: Snippet;
  }

  let { justify = "between", wrap = false, left, right, center, background }: Props = $props();

  const justifyClass = {
    between: "justify-between",
    end: "justify-end",
    center: "justify-center",
  } as const;
</script>

<div data-footer-actions class="{wrap ? 'min-h-[92px] flex-wrap py-3' : 'h-[92px]'} border-t border-white/10 bg-gray-900 flex items-center {justifyClass[justify]} gap-4 px-6 shrink-0 z-40 relative">
  {#if background}
    {@render background()}
  {/if}
  {#if center}
    <div class="footer-group flex items-center gap-3 justify-start flex-1 min-w-0">
      {#if left}{@render left()}{/if}
    </div>
    <div class="footer-group flex items-center justify-center shrink-0 max-w-full">
      {@render center()}
    </div>
    <div class="footer-group flex items-center gap-3 justify-end flex-1 min-w-0">
      {#if right}{@render right()}{/if}
    </div>
  {:else}
    {#if left}
      {@render left()}
    {/if}
    {#if right}
      {@render right()}
    {/if}
  {/if}
</div>


<style>
  @media (max-width: 960px) {
    [data-footer-actions] {
      height: auto;
      min-height: 92px;
      flex-wrap: wrap;
      gap: 0.5rem;
      padding: 0.5rem;
    }

    .footer-group {
      flex: 1 1 auto;
      flex-wrap: wrap;
      gap: 0.5rem;
      max-inline-size: 100%;
    }
  }
</style>
