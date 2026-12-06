<script lang="ts">
  import { locale } from "$lib/i18n";
  import { formatSyncMediaError } from "$lib/utils/syncMediaError";
  import type { SubtitleInfo } from "./syncFormatters";

  interface Props {
    element?: HTMLMediaElement | null;
    src: string | null;
    wizardSubtitle: SubtitleInfo | null;
    offsetAdjustment: number;
    hasAutoPaused?: boolean;
    currentVideoTime?: number;
    isPlaying?: boolean;
    audioDuration?: number;
    audioError?: string | null;
    onDebug?: (message: string, payload?: Record<string, unknown>) => void;
  }

  let {
    element = $bindable<HTMLMediaElement | null>(null),
    src,
    wizardSubtitle,
    offsetAdjustment,
    hasAutoPaused = $bindable(false),
    currentVideoTime = $bindable(0),
    isPlaying = $bindable(false),
    audioDuration = $bindable(0),
    audioError = $bindable<string | null>(null),
    onDebug,
  }: Props = $props();

  let t = $derived($locale);
</script>

<!-- svelte-ignore a11y_media_has_caption -->
<video
  bind:this={element}
  src={src || undefined}
  class="hidden"
  preload="metadata"
  ontimeupdate={() => {
    if (element) {
      currentVideoTime = element.currentTime;
      if (wizardSubtitle && !element.paused && !hasAutoPaused) {
        const endSec = (wizardSubtitle.synced_end_ms + offsetAdjustment) / 1000;
        if (element.currentTime >= endSec + 0.5) {
          element.pause();
          hasAutoPaused = true;
        }
      }
    }
  }}
  onplay={() => {
    isPlaying = true;
    onDebug?.("audio:onplay", {
      currentTime: element?.currentTime,
      duration: element?.duration,
    });
  }}
  onpause={() => {
    isPlaying = false;
    onDebug?.("audio:onpause", {
      currentTime: element?.currentTime,
    });
  }}
  onloadedmetadata={() => {
    if (element) audioDuration = element.duration;
    audioError = null;
    onDebug?.("audio:onloadedmetadata", {
      duration: element?.duration,
      src,
    });
  }}
  onerror={(e) => {
    const el = e.currentTarget as HTMLMediaElement;
    const mediaErr = el?.error;
    const code = mediaErr?.code || 0;
    const msg = mediaErr?.message || "";
    audioError = formatSyncMediaError(code, msg, t);
    onDebug?.("audio:onerror", {
      code,
      message: msg,
    });
  }}
  oncanplay={() => {
    audioError = null;
    onDebug?.("audio:oncanplay", {
      currentTime: element?.currentTime,
      readyState: element?.readyState,
    });
  }}
  onseeking={() => {
    onDebug?.("audio:onseeking", { currentTime: element?.currentTime });
  }}
  onseeked={() => {
    onDebug?.("audio:onseeked", { currentTime: element?.currentTime });
  }}
></video>
