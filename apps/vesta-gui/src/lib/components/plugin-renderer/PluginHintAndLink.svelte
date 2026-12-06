<script lang="ts">
  import PluginWidgetIcon from "./PluginWidgetIcon.svelte";
  import { openSafeUrl } from "./pluginRuntime";
  import { isSafeExternalUrl, resolveHintAndLink } from "./pluginTree";

  interface Props {
    hint?: string | { text?: string; link?: { label: string; url: string } };
    helpText?: string;
    link?: { label: string; url: string };
    strongLink?: boolean;
  }

  let { hint, helpText, link, strongLink = false }: Props = $props();

  let info = $derived(resolveHintAndLink(hint, helpText, link));
</script>

{#if info.text || info.link}
  <div class="flex flex-wrap items-center gap-2 mt-0.5">
    {#if info.text}
      <span class="text-xs text-gray-500">{info.text}</span>
    {/if}
    {#if info.link}
      <a
        href={isSafeExternalUrl(info.link.url) ? info.link.url : undefined}
        target="_blank"
        rel="noopener noreferrer"
        onclick={(e) => { e.preventDefault(); openSafeUrl(info.link?.url); }}
        class="text-indigo-400 hover:text-indigo-300 hover:underline inline-flex items-center gap-1 text-xs {strongLink ? 'font-semibold' : 'font-medium'} transition-colors cursor-pointer"
      >
        <PluginWidgetIcon name="external" class={strongLink ? "w-3.5 h-3.5" : "w-3 h-3"} />
        {info.link.label}
      </a>
    {/if}
  </div>
{/if}
