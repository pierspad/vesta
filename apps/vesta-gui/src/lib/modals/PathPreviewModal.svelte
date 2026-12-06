<script lang="ts">
  import { untrack } from "svelte";
  import { locale } from "$lib/i18n";
  import { focusTrap } from "$lib/actions/focusTrap";

  let t = $derived($locale);

  interface Props {
    isOpen: boolean;
    title: string;
    value: string;
    onclose: () => void;
    confirmText?: string;
    secondaryText?: string;
    onsecondary?: () => void;
    editable?: boolean;
    desc?: string;
    placeholder?: string;
    onsave?: (newValue: string) => boolean | Promise<boolean> | void | Promise<void>;
  }

  let {
    isOpen,
    title,
    value,
    onclose,
    confirmText = "OK",
    secondaryText,
    onsecondary,
    editable = false,
    desc,
    placeholder,
    onsave,
  }: Props = $props();

  let isEditing = $state(false);
  let editValue = $state("");
  let saving = $state(false);
  let wasOpen = false;

  // Reset editValue and isEditing state only when modal transitions open
  $effect(() => {
    if (isOpen && !wasOpen) {
      editValue = untrack(() => value);
      isEditing = false;
      saving = false;
    }
    wasOpen = isOpen;
  });

  function handleClose() {
    if (!saving) onclose();
  }

  async function handlePrimaryClick() {
    if (saving) return;
    if (isEditing && onsave) {
      saving = true;
      try {
        const result = await onsave(editValue);
        if (result === false) {
          return; // Validation failed, keep editing
        }
      } finally {
        saving = false;
      }
    }
    onclose();
  }

  function handleSecondaryClick() {
    if (saving) return;
    if (editable) {
      if (isEditing) {
        // Cancel editing
        isEditing = false;
        editValue = value;
      } else {
        // Start editing
        isEditing = true;
        editValue = value;
      }
    } else {
      onsecondary?.();
    }
  }
</script>

{#if isOpen}
  <!-- svelte-ignore a11y_no_static_element_interactions -->
  <div
    use:focusTrap={{ enabled: true, onEscape: handleClose }}
    class="fixed inset-0 z-50 bg-black/60 flex items-center justify-center p-6"
    role="dialog"
    aria-modal="true"
    aria-label={title}
    tabindex="-1"
    onclick={handleClose}
    onkeydown={(e) => {
      if (e.key === "Escape") handleClose();
    }}
  >
    <!-- svelte-ignore a11y_no_static_element_interactions -->
    <div
      class="bg-gray-900 border border-gray-700 rounded-xl w-full max-w-2xl p-5 animate-fade-in"
      onclick={(e) => e.stopPropagation()}
      onkeydown={(e) => { if (e.key !== "Escape") e.stopPropagation(); }}
    >
      <div class="flex items-center justify-between mb-3">
        <h3 class="text-sm font-semibold text-gray-300">{title}</h3>
        <button
          type="button"
          onclick={handleClose}
          disabled={saving}
          aria-label={t("common.close")}
          class="text-gray-400 hover:text-white text-lg leading-none disabled:opacity-50">✕</button
        >
      </div>

      {#if isEditing}
        <div class="flex flex-col">
          {#if desc}
            <p class="text-xs text-gray-400 mb-2">{desc}</p>
          {/if}
          <input
            type="text"
            bind:value={editValue}
            placeholder={placeholder || ""}
            class="input-modern path-value w-full text-sm font-mono"
            onkeydown={(e) => {
              if (e.key === "Enter" && !saving) handlePrimaryClick();
            }}
          />
        </div>
      {:else}
        <div class="input-modern path-value">
          <p class="text-sm font-mono select-all leading-relaxed">
            {value || "—"}
          </p>
        </div>
      {/if}

      {#if isEditing || editable || (secondaryText && onsecondary)}
        <div class="mt-4 flex justify-end gap-2">
          {#if editable}
            {#if isEditing}
              <button
                type="button"
                onclick={handleSecondaryClick}
                disabled={saving}
                class="btn-secondary py-1.5 px-4 text-xs disabled:opacity-50"
              >
                {t("common.cancel")}
              </button>
            {:else}
              <button
                type="button"
                onclick={handleSecondaryClick}
                class="inline-flex items-center gap-1.5 rounded-lg py-1.5 px-4 text-xs font-medium text-amber-300 bg-amber-500/15 hover:bg-amber-500/25 border border-amber-500/35 hover:border-amber-400/60 transition-colors cursor-pointer shadow-sm"
              >
                <svg class="w-3.5 h-3.5" fill="none" stroke="currentColor" viewBox="0 0 24 24">
                  <path stroke-linecap="round" stroke-linejoin="round" stroke-width="2" d="M15.232 5.232l3.536 3.536m-2.036-5.036a2.5 2.5 0 113.536 3.536L6.5 21.036H3v-3.572L16.732 3.732z" />
                </svg>
                <span>{secondaryText || t("transcribe.editPath")}</span>
              </button>
            {/if}
          {:else if secondaryText && onsecondary}
            <button
              type="button"
              onclick={handleSecondaryClick}
              class="btn-secondary py-1.5 px-4 text-xs"
            >
              {secondaryText}
            </button>
          {/if}

          {#if isEditing}
            <button
              type="button"
              onclick={handlePrimaryClick}
              disabled={saving}
              class="btn-primary py-1.5 px-4 text-xs disabled:opacity-50"
            >
              {t("settings.modal.save")}
            </button>
          {/if}
        </div>
      {/if}
    </div>
  </div>
{/if}

