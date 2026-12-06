<script lang="ts">
  import { locale } from "$lib/i18n";
  import type { PaginationWidget } from "$lib/services/pluginClient";
  import { normalizePagination } from "./pluginTree";

  interface Props {
    node: PaginationWidget;
    pageValue: unknown;
    disabled: boolean;
    onPageChange: (nextPage: number) => void;
  }

  let { node, pageValue, disabled, onPageChange }: Props = $props();

  let t = $derived($locale);
  let pagination = $derived(normalizePagination(pageValue ?? node.page, node.totalPages));
  let totalPages = $derived(pagination.totalPages);
  let currentPage = $derived(pagination.currentPage);
  let prevDisabled = $derived(!!node.disabled || currentPage <= 1 || disabled);
  let nextDisabled = $derived(!!node.disabled || currentPage >= totalPages || disabled);
</script>

<div id="widget-{node.id}" class="flex items-center justify-center gap-3 py-1" data-plugin-pagination={node.id}>
  <button
    type="button"
    class="btn-secondary btn-compact inline-flex items-center gap-1 disabled:opacity-50"
    aria-label={t("sync.pagination.prev")}
    disabled={prevDisabled}
    onclick={() => onPageChange(Math.max(1, currentPage - 1))}
  >
    <svg aria-hidden="true" class="w-3.5 h-3.5" fill="none" stroke="currentColor" viewBox="0 0 24 24">
      <path stroke-linecap="round" stroke-linejoin="round" stroke-width="2" d="M15 19l-7-7 7-7" />
    </svg>
    <span>{t("sync.pagination.prev")}</span>
  </button>
  <span class="text-xs font-medium text-gray-300 tabular-nums">
    {t("sync.pageSlash", { current: currentPage, total: totalPages })}
    {#if node.totalItems !== undefined}
      <span class="text-gray-400">({node.totalItems})</span>
    {/if}
  </span>
  <button
    type="button"
    class="btn-secondary btn-compact inline-flex items-center gap-1 disabled:opacity-50"
    aria-label={t("sync.pagination.next")}
    disabled={nextDisabled}
    onclick={() => onPageChange(Math.min(totalPages, currentPage + 1))}
  >
    <span>{t("sync.pagination.next")}</span>
    <svg aria-hidden="true" class="w-3.5 h-3.5" fill="none" stroke="currentColor" viewBox="0 0 24 24">
      <path stroke-linecap="round" stroke-linejoin="round" stroke-width="2" d="M9 5l7 7-7 7" />
    </svg>
  </button>
</div>
