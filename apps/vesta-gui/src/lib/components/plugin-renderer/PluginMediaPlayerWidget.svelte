<script lang="ts">
  import { locale } from "$lib/i18n";
  import type { MediaPlayerWidget } from "$lib/services/pluginClient";
  import PluginWidgetIcon from "./PluginWidgetIcon.svelte";
  import { isLocalMediaPath } from "./pluginTree";

  interface Props {
    node: MediaPlayerWidget;
    resolveMediaSrc: (raw: string | undefined) => string | undefined;
    failedMediaPaths: Record<string, boolean>;
    mediaElementErrors: Record<string, boolean>;
    onMediaError: (errorKey: string) => void;
  }

  let { node, resolveMediaSrc, failedMediaPaths, mediaElementErrors, onMediaError }: Props = $props();

  let t = $derived($locale);
  let rawSrc = $derived(node.src?.trim());
  let resolvedSrc = $derived(resolveMediaSrc(rawSrc));
  let resolvedPoster = $derived(resolveMediaSrc(node.poster));
  let errorKey = $derived(`${node.id ?? ""}:${resolvedSrc ?? rawSrc ?? ""}`);
  let hasMediaError = $derived(
    !rawSrc ||
      (isLocalMediaPath(rawSrc) ? !!failedMediaPaths[rawSrc] : !resolvedSrc) ||
      !!mediaElementErrors[errorKey]
  );
</script>

<div class="flex flex-col gap-2 w-full rounded-xl border border-white/10 bg-white/[0.02] p-3">
  {#if node.title || node.caption}
    <div class="flex flex-col gap-0.5">
      {#if node.title}
        <span class="text-sm font-semibold text-white">{node.title}</span>
      {/if}
      {#if node.caption}
        <span class="text-xs text-gray-400">{node.caption}</span>
      {/if}
    </div>
  {/if}
  {#if hasMediaError}
    <div role="status" class="flex items-center gap-2 rounded-xl bg-rose-500/10 border border-rose-500/20 px-3 py-2 text-xs text-rose-300">
      <PluginWidgetIcon name="film" class="w-4 h-4 shrink-0" />
      <span>{t("sync.playbackFailed")}</span>
    </div>
  {:else if resolvedSrc}
    {#if node.kind === "audio"}
      <audio
        controls
        src={resolvedSrc}
        loop={node.loop}
        muted={node.muted}
        class="w-full"
        onerror={() => onMediaError(errorKey)}
      ></audio>
    {:else}
      <!-- svelte-ignore a11y_media_has_caption -->
      <video
        controls
        playsinline
        src={resolvedSrc}
        poster={resolvedPoster}
        loop={node.loop}
        muted={node.muted}
        class="w-full rounded-xl bg-black/40"
        style={node.height ? `max-height: ${typeof node.height === "number" ? `${node.height}px` : node.height};` : undefined}
        onerror={() => onMediaError(errorKey)}
      ></video>
    {/if}
  {/if}
</div>
