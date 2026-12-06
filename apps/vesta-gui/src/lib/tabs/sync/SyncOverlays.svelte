<script lang="ts">
  import { locale } from "$lib/i18n";
  import AutoSyncOverlay from "$lib/components/AutoSyncOverlay.svelte";
  import ConfirmDialog from "$lib/modals/ConfirmDialog.svelte";
  import PathPreviewModal from "$lib/modals/PathPreviewModal.svelte";
  import SyncSubtitleContextMenu from "./SyncSubtitleContextMenu.svelte";
  import type { SubtitleInfo } from "./syncFormatters";

  interface Props {
    isDraggingOver: boolean;
    subtitleContextMenu: { x: number; y: number; sub: SubtitleInfo } | null;
    syncEditBusy: boolean;
    showPluginHandoffConfirm: boolean;
    showResetModal: boolean;
    expandedPathField: "srt" | "media" | null;
    srtPath: string;
    videoPath: string;
    onCancelAutoSync: () => void;
    onCloseContextMenu: () => void;
    onRemoveAnchor: (id: number) => void;
    onPlaySub: (sub: SubtitleInfo) => void;
    onGoToSub: (sub: SubtitleInfo) => void;
    onCancelPluginHandoff: () => void;
    onConfirmPluginHandoff: () => void;
    onCancelReset: () => void;
    onConfirmReset: () => void;
    onClosePathPreview: () => void;
  }

  let {
    isDraggingOver,
    subtitleContextMenu,
    syncEditBusy,
    showPluginHandoffConfirm,
    showResetModal,
    expandedPathField,
    srtPath,
    videoPath,
    onCancelAutoSync,
    onCloseContextMenu,
    onRemoveAnchor,
    onPlaySub,
    onGoToSub,
    onCancelPluginHandoff,
    onConfirmPluginHandoff,
    onCancelReset,
    onConfirmReset,
    onClosePathPreview,
  }: Props = $props();

  let t = $derived($locale);
</script>

{#if isDraggingOver}
  <div
    class="absolute inset-0 z-50 bg-indigo-500/10 border-2 border-dashed border-indigo-400 rounded-2xl flex items-center justify-center pointer-events-none"
  >
    <div class="text-center">
      <svg
        class="w-16 h-16 mx-auto mb-3 text-indigo-400"
        fill="none"
        stroke="currentColor"
        viewBox="0 0 24 24"
        ><path
          stroke-linecap="round"
          stroke-linejoin="round"
          stroke-width="2"
          d="M7 16a4 4 0 01-.88-7.903A5 5 0 1115.9 6L16 6a5 5 0 011 9.9M15 13l-3-3m0 0l-3 3m3-3v12"
        /></svg
      >
      <p class="text-lg font-medium text-indigo-300">
        {t("sync.dropFileHere")}
      </p>
      <p class="text-sm text-gray-400 mt-1">{t("sync.dropFileHint")}</p>
    </div>
  </div>
{/if}

<AutoSyncOverlay onCancel={onCancelAutoSync} />

{#if subtitleContextMenu}
  <SyncSubtitleContextMenu
    contextMenu={subtitleContextMenu}
    {syncEditBusy}
    onClose={onCloseContextMenu}
    {onRemoveAnchor}
    onPlay={onPlaySub}
    onGoTo={onGoToSub}
  />
{/if}

<ConfirmDialog
  show={showPluginHandoffConfirm}
  title={t("common.replaceFilesTitle")}
  message={t("common.replaceFilesMessage")}
  confirmText={t("common.confirm")}
  cancelText={t("common.cancel")}
  on:cancel={onCancelPluginHandoff}
  on:confirm={onConfirmPluginHandoff}
/>

<ConfirmDialog
  show={showResetModal && !syncEditBusy}
  title={t("sync.resetSync")}
  message={t("sync.confirmReset")}
  confirmText={t("common.confirm")}
  cancelText={t("sync.cancelReset")}
  variant="danger"
  on:cancel={onCancelReset}
  on:confirm={onConfirmReset}
/>

<PathPreviewModal
  isOpen={!!expandedPathField}
  title={expandedPathField === "srt" ? t("sync.inputSrtFile") : t("sync.inputMediaFile")}
  value={expandedPathField === "srt" ? srtPath : videoPath}
  onclose={onClosePathPreview}
/>
