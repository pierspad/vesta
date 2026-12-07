<script lang="ts">
  import type { Snippet } from "svelte";

  /**
   * Standard card header: icon + colored title (+ optional badge/status
   * on the right) + optional subtitle. Mirrors the pattern already used in
   * ExperimentalTab/FlashcardsTab, extracted into a component so each tab
   * doesn't reimplement it differently.
   *
   * `accent` picks the title/icon color from the shades already used in
   * the app to distinguish sections (amber for filters, sky blue for
   * AnkiConnect, etc.).
   */
  type Accent = "amber" | "sky" | "emerald" | "violet" | "rose" | "indigo" | "gray";

  interface Props {
    title: string;
    subtitle?: string;
    accent?: Accent;
    /** SVG path (24x24, stroke) for the icon in the badge to the left of the title. */
    iconPath?: string;
    /** Free-form content rendered to the right of the title (status badge, etc.). */
    trailing?: Snippet;
  }

  let { title, subtitle = "", accent = "gray", iconPath = "", trailing }: Props = $props();

  const accentText: Record<Accent, string> = {
    amber: "text-amber-300",
    sky: "text-sky-300",
    emerald: "text-emerald-300",
    violet: "text-violet-300",
    rose: "text-rose-300",
    indigo: "text-indigo-400",
    gray: "text-gray-200",
  };
  const accentIcon: Record<Accent, string> = {
    amber: "text-amber-400",
    sky: "text-sky-400",
    emerald: "text-emerald-400",
    violet: "text-violet-400",
    rose: "text-rose-400",
    indigo: "text-indigo-400",
    gray: "text-gray-400",
  };
</script>

<div class="flex flex-col gap-1">
  <div class="flex items-center gap-2.5">
    {#if iconPath}
      <svg class="w-5 h-5 {accentIcon[accent]}" fill="none" stroke="currentColor" viewBox="0 0 24 24">
        <path stroke-linecap="round" stroke-linejoin="round" stroke-width="2" d={iconPath} />
      </svg>
    {/if}
    <h2 class="text-base font-bold {accentText[accent]}">{title}</h2>
    {#if trailing}
      {@render trailing()}
    {/if}
  </div>
  {#if subtitle}
    <p class="text-xs text-gray-400 leading-relaxed">{subtitle}</p>
  {/if}
</div>
