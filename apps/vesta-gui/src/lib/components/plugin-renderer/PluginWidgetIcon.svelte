<script module lang="ts">
  let tmdbIconSeq = 0;
</script>

<script lang="ts">
  interface Props {
    name: string;
    class?: string;
    gradSuffix?: string;
    revealed?: boolean;
  }

  let { name, class: cls = "w-4 h-4", gradSuffix, revealed = false }: Props = $props();

  const instanceSeq = ++tmdbIconSeq;
  let gradId = $derived(
    gradSuffix ? `tmdb-grad-${instanceSeq}-${gradSuffix}` : `tmdb-grad-${instanceSeq}`
  );
</script>

{#if name === "passwordToggle"}
  {#if revealed}
    <svg class="w-4 h-4" aria-hidden="true" fill="none" stroke="currentColor" viewBox="0 0 24 24">
      <path stroke-linecap="round" stroke-linejoin="round" stroke-width="2" d="M13.875 18.825A10.05 10.05 0 0112 19c-4.478 0-8.268-2.943-9.543-7a9.97 9.97 0 011.563-3.029m5.858.908a3 3 0 114.243 4.243M9.878 9.878l4.242 4.242M9.88 9.88l-3.29-3.29m7.532 7.532l3.29 3.29M3 3l3.59 3.59m0 0A9.953 9.953 0 0112 5c4.478 0 8.268 2.943 9.543 7a10.025 10.025 0 01-4.132 5.411m0 0L21 21" />
    </svg>
  {:else}
    <svg class="w-4 h-4" aria-hidden="true" fill="none" stroke="currentColor" viewBox="0 0 24 24">
      <path stroke-linecap="round" stroke-linejoin="round" stroke-width="2" d="M15 12a3 3 0 11-6 0 3 3 0 016 0z" />
      <path stroke-linecap="round" stroke-linejoin="round" stroke-width="2" d="M2.458 12C3.732 7.943 7.523 5 12 5c4.478 0 8.268 2.943 9.542 7-1.274 4.057-5.064 7-9.542 7-4.477 0-8.268-2.943-9.542-7z" />
    </svg>
  {/if}
{:else if name === "clear"}
  <svg class={cls} aria-hidden="true" fill="none" stroke="currentColor" viewBox="0 0 24 24"><path stroke-linecap="round" stroke-width="2" d="m6 6 12 12M18 6 6 18"/></svg>
{:else if name === "trash"}
  <svg class={cls} aria-hidden="true" fill="none" stroke="currentColor" viewBox="0 0 24 24"><path stroke-linecap="round" stroke-linejoin="round" stroke-width="2" d="M4 7h16M9 7V4h6v3m3 0-1 13H7L6 7m4 4v5m4-5v5"/></svg>
{:else if name === "save"}
  <svg class={cls} aria-hidden="true" fill="none" stroke="currentColor" viewBox="0 0 24 24"><path stroke-linejoin="round" stroke-width="2" d="M5 3h12l4 4v12a2 2 0 0 1-2 2H5a2 2 0 0 1-2-2V5a2 2 0 0 1 2-2Zm2 0v6h10V3M7 21v-8h10v8"/></svg>
{:else if name === "search"}
  <svg class={cls} fill="none" stroke="currentColor" viewBox="0 0 24 24"><path stroke-linecap="round" stroke-linejoin="round" stroke-width="2" d="M21 21l-6-6m2-5a7 7 0 11-14 0 7 7 0 0114 0z"/></svg>
{:else if name === "folder"}
  <svg class={cls} fill="none" stroke="currentColor" viewBox="0 0 24 24"><path stroke-linecap="round" stroke-linejoin="round" stroke-width="2" d="M3 7v10a2 2 0 002 2h14a2 2 0 002-2V9a2 2 0 00-2-2h-6l-2-2H5a2 2 0 00-2 2z"/></svg>
{:else if name === "file"}
  <svg class={cls} fill="none" stroke="currentColor" viewBox="0 0 24 24"><path stroke-linecap="round" stroke-linejoin="round" stroke-width="2" d="M9 12h6m-6 4h6m2 5H7a2 2 0 01-2-2V5a2 2 0 012-2h5.586a1 1 0 01.707.293l5.414 5.414a1 1 0 01.293.707V19a2 2 0 01-2 2z"/></svg>
{:else if name === "film"}
  <svg class={cls} fill="none" stroke="currentColor" viewBox="0 0 24 24"><path stroke-linecap="round" stroke-linejoin="round" stroke-width="2" d="M7 4v16M17 4v16M3 8h4m10 0h4M3 12h18M3 16h4m10 0h4M4 20h16a1 1 0 001-1V5a1 1 0 00-1-1H4a1 1 0 00-1 1v14a1 1 0 001 1z"/></svg>
{:else if name === "subtitles"}
  <svg class={cls} fill="none" stroke="currentColor" viewBox="0 0 24 24"><path stroke-linecap="round" stroke-linejoin="round" stroke-width="2" d="M7 8h10M7 12h4m1 0h5M7 16h8M5 4h14a2 2 0 012 2v12a2 2 0 01-2 2H5a2 2 0 01-2-2V6a2 2 0 012-2z"/></svg>
{:else if name === "settings"}
  <svg class={cls} fill="none" stroke="currentColor" viewBox="0 0 24 24"><path stroke-linecap="round" stroke-linejoin="round" stroke-width="2" d="M10.325 4.317c.426-1.756 2.924-1.756 3.35 0a1.724 1.724 0 002.573 1.066c1.543-.94 3.31.826 2.37 2.37a1.724 1.724 0 001.065 2.572c1.756.426 1.756 2.924 0 3.35a1.724 1.724 0 00-1.066 2.573c.94 1.543-.826 3.31-2.37 2.37a1.724 1.724 0 00-2.572 1.065c-.426 1.756-2.924 1.756-3.35 0a1.724 1.724 0 00-2.573-1.066c-1.543.94-3.31-.826-2.37-2.37a1.724 1.724 0 00-1.065-2.572c-1.756-.426-1.756-2.924 0-3.35a1.724 1.724 0 001.066-2.573c-.94-1.543.826-3.31 2.37-2.37.996.608 2.296.07 2.572-1.065z"/><path stroke-linecap="round" stroke-linejoin="round" stroke-width="2" d="M15 12a3 3 0 11-6 0 3 3 0 016 0z"/></svg>
{:else if name === "download"}
  <svg class={cls} fill="none" stroke="currentColor" viewBox="0 0 24 24"><path stroke-linecap="round" stroke-linejoin="round" stroke-width="2" d="M4 16v1a3 3 0 003 3h10a3 3 0 003-3v-1m-4-4l-4 4m0 0l-4-4m4 4V4"/></svg>
{:else if name === "cards"}
  <svg class={cls} aria-hidden="true" fill="none" stroke="currentColor" viewBox="0 0 24 24"><path stroke-linecap="round" stroke-linejoin="round" stroke-width="2" d="M7 3h10M5 7h14M4 11h16v9H4z"/></svg>
{:else if name === "sparkles"}
  <svg class={cls} fill="none" stroke="currentColor" viewBox="0 0 24 24"><path stroke-linecap="round" stroke-linejoin="round" stroke-width="2" d="M5 3v4M3 5h4M6 17v4m-2-2h4m5-16l2.286 6.857L21 12l-5.714 2.143L13 21l-2.286-6.857L5 12l5.714-2.143L13 3z"/></svg>
{:else if name === "info"}
  <svg class={cls} fill="none" stroke="currentColor" viewBox="0 0 24 24"><path stroke-linecap="round" stroke-linejoin="round" stroke-width="2" d="M13 16h-1v-4h-1m1-4h.01M21 12a9 9 0 11-18 0 9 9 0 0118 0z"/></svg>
{:else if name === "check"}
  <svg class={cls} fill="none" stroke="currentColor" viewBox="0 0 24 24"><path stroke-linecap="round" stroke-linejoin="round" stroke-width="2" d="M5 13l4 4L19 7"/></svg>
{:else if name === "refresh"}
  <svg class={cls} fill="none" stroke="currentColor" viewBox="0 0 24 24"><path stroke-linecap="round" stroke-linejoin="round" stroke-width="2" d="M4 4v5h.582m15.356 2A8.001 8.001 0 004.582 9m0 0H9m11 11v-5h-.581m0 0a8.003 8.003 0 01-15.357-2m15.357 2H15"/></svg>
{:else if name === "external"}
  <svg class={cls} fill="none" stroke="currentColor" viewBox="0 0 24 24"><path stroke-linecap="round" stroke-linejoin="round" stroke-width="2" d="M10 6H6a2 2 0 00-2 2v10a2 2 0 002 2h10a2 2 0 002-2v-4M14 4h6m0 0v6m0-6L10 14"/></svg>
{:else if name === "key"}
  <svg class={cls} fill="none" stroke="currentColor" viewBox="0 0 24 24"><path stroke-linecap="round" stroke-linejoin="round" stroke-width="2" d="M15 7a2 2 0 012 2m4 0a6 6 0 01-7.743 5.743L11 17H9v2H7v2H4a1 1 0 01-1-1v-2.586a1 1 0 01.293-.707l5.964-5.964A6 6 0 1121 9z"/></svg>
{:else if name === "globe"}
  <svg class={cls} fill="none" stroke="currentColor" viewBox="0 0 24 24"><path stroke-linecap="round" stroke-linejoin="round" stroke-width="2" d="M21 12a9 9 0 01-9 9m9-9a9 9 0 00-9-9m9 9H3m9 9a9 9 0 01-9-9m9 9c1.657 0 3-4.03 3-9s-1.343-9-3-9m0 18c-1.657 0-3-4.03-3-9s1.343-9 3-9m-9 9a9 9 0 019-9"/></svg>
{:else if name === "tmdb"}
  <svg class="h-4 w-auto shrink-0" viewBox="0 0 190 138" xmlns="http://www.w3.org/2000/svg">
    <defs>
      <linearGradient id={gradId} y1="0" x1="0" y2="138" x2="190" gradientUnits="userSpaceOnUse">
        <stop stop-color="#90cea1" offset="0"/>
        <stop stop-color="#3cbec9" offset="0.56"/>
        <stop stop-color="#00b3e5" offset="1"/>
      </linearGradient>
    </defs>
    <rect width="190" height="138" rx="24" fill="#0d253f"/>
    <path fill="url(#{gradId})" d="M26 30h34v10H48v32H38V40H26V30zm40 0h12l10 22 10-22h12v42h-10V47l-8 18h-8l-8-18v25H66V30zm54 0h18c12 0 20 8 20 21s-8 21-20 21h-18V30zm10 10v22h8c6 0 10-4 10-11s-4-11-10-11h-8zm34-10h20a10 10 0 010 20h-20V30zm0 82h-22a10 10 0 010-20h22a10 10 0 010 20zm-58 0H26V76h18c11 0 18 7 18 18s-7 18-18 18zm-8-26v16h8c5 0 8-3 8-8s-3-8-8-8h-8zm36-10h20c7 0 12 4 12 10 0 4-2 7-6 8 5 1 8 4 8 9 0 6-5 9-13 9H74V76zm10 8v6h9c2 0 4-1 4-3s-2-3-4-3h-9zm0 14v6h10c3 0 4-1 4-3s-1-3-4-3H84z"/>
  </svg>
{:else if name === "imdb"}
  <svg class="h-4 w-auto shrink-0" viewBox="0 0 64 32" xmlns="http://www.w3.org/2000/svg">
    <rect width="64" height="32" rx="5" fill="#F5C518"/>
    <path fill="#000000" d="M8 7h5v18H8V7zm9 0h6.5l2.5 11 2.5-11H35v18h-4.2V13l-3 12h-3.6l-3-12v12H17V7zm21 0h6.8c4.4 0 6.7 2.5 6.7 6.8v4.4c0 4.3-2.3 6.8-6.7 6.8H38V7zm4.8 3.6v10.8h1.6c1.6 0 2.3-.9 2.3-2.9v-5c0-2-.7-2.9-2.3-2.9h-1.6zM53 7h4.4v5.8c.7-.9 1.6-1.4 2.7-1.4 2.2 0 3.4 1.6 3.4 4.5v4.7c0 2.9-1.2 4.6-3.4 4.6-1.2 0-2.1-.5-2.8-1.5V25H53V7zm4.4 8.5v5.2c0 1 .4 1.5 1.1 1.5s1.1-.5 1.1-1.5v-5.2c0-1-.4-1.5-1.1-1.5s-1.1.5-1.1 1.5z"/>
  </svg>
{/if}
