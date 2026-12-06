<script lang="ts">
  import { locale } from "$lib/i18n";
  import type { PasswordInputWidget, TextInputWidget } from "$lib/services/pluginClient";
  import PluginHintAndLink from "./PluginHintAndLink.svelte";
  import PluginWidgetIcon from "./PluginWidgetIcon.svelte";
  import { pulseMissingPassword } from "./pluginRuntime";

  interface Props {
    node: TextInputWidget | PasswordInputWidget;
    value: string;
    revealed?: boolean;
    onValueChange: (val: string) => void;
    onToggleReveal?: () => void;
    onSubmit: (node: TextInputWidget | PasswordInputWidget) => void;
  }

  let {
    node,
    value,
    revealed = false,
    onValueChange,
    onToggleReveal,
    onSubmit,
  }: Props = $props();

  let t = $derived($locale);
  let isPassword = $derived(node.type === "passwordInput");
  let warning = $derived(!String(value ?? "").trim() ? node.emptyWarning : undefined);
  let labelIcon = $derived((node as any).labelIcon as string | undefined);
  let iconTooltip = $derived(
    node.labelTooltip ||
      node.tooltip ||
      (node.icon === "tmdb" || labelIcon === "tmdb"
        ? "TMDB ID"
        : node.icon === "imdb" || labelIcon === "imdb"
          ? "IMDb ID"
          : undefined)
  );
  let hasInlineIcon = $derived(!!node.icon && node.icon !== "tmdb" && node.icon !== "imdb");
</script>

<div class="field flex flex-col gap-1.5 w-full">
  {#if node.label}
    <label for="widget-{node.id}" class="text-xs font-medium text-gray-300 flex items-center gap-1.5">
      {#if labelIcon}
        <span class="inline-flex items-center shrink-0" title={iconTooltip}>
          <PluginWidgetIcon name={labelIcon} class="w-4 h-4 shrink-0" gradSuffix={node.id} />
        </span>
      {:else if node.icon === "tmdb" || node.icon === "imdb"}
        <span class="inline-flex items-center shrink-0" title={iconTooltip}>
          <PluginWidgetIcon name={node.icon} class="w-4 h-4 shrink-0" gradSuffix={node.id} />
        </span>
      {/if}
      <span>{node.label}</span>
      {#if isPassword && warning}
        <span aria-hidden="true" class="plugin-field-dot" title={warning}></span>
      {/if}
    </label>
  {/if}
  <div class="relative w-full">
    {#if hasInlineIcon && node.icon}
      <div class="pointer-events-none absolute inset-y-0 left-0 flex items-center pl-3 text-gray-400">
        <PluginWidgetIcon name={node.icon} class="w-4 h-4" />
      </div>
    {/if}
    <input
      id="widget-{node.id}"
      type={isPassword ? (revealed ? "text" : "password") : "text"}
      use:pulseMissingPassword={isPassword ? warning : undefined}
      aria-describedby={warning ? `widget-${node.id}-warning` : undefined}
      class:plugin-input-warning={!!warning}
      disabled={node.disabled}
      placeholder={node.placeholder ?? ""}
      title={node.tooltip}
      value={value}
      oninput={(e) => onValueChange(e.currentTarget.value)}
      onkeydown={(e) => {
        if (e.key === "Enter" && !node.disabled) {
          e.preventDefault();
          onSubmit(node);
        }
      }}
      class="h-10 px-3 {isPassword ? 'pr-10' : ''} {hasInlineIcon ? 'pl-9' : ''} rounded-xl border border-white/10 bg-white/5 text-sm text-gray-100 placeholder-gray-500 focus:border-indigo-500 focus:ring-1 focus:ring-indigo-500 outline-none transition-colors disabled:opacity-50 w-full"
    />
    {#if isPassword}
      <button
        type="button"
        disabled={node.disabled}
        aria-pressed={revealed}
        aria-label={t("settings.toggleVisibility")}
        title={t("settings.toggleVisibility")}
        onclick={() => onToggleReveal?.()}
        class="absolute inset-y-0 right-0 flex items-center pr-3 text-gray-400 hover:text-gray-200 transition-colors cursor-pointer disabled:opacity-50 disabled:cursor-not-allowed"
      >
        <PluginWidgetIcon name="passwordToggle" {revealed} />
      </button>
    {/if}
  </div>
  {#if warning}
    {#if isPassword}
      <span id="widget-{node.id}-warning" class="sr-only">{warning}</span>
    {:else}
      <span id="widget-{node.id}-warning" class="text-xs plugin-warning-text">{warning}</span>
    {/if}
  {/if}
  <PluginHintAndLink hint={node.hint} helpText={node.helpText} link={node.link} />
</div>

<style>
  .plugin-field-dot {
    flex: none;
    inline-size: 0.4rem;
    block-size: 0.4rem;
    border-radius: 50%;
    background: var(--color-amber-400);
  }
  .plugin-input-warning {
    border-color: var(--color-amber-400);
  }
  .plugin-warning-text {
    color: var(--color-amber-400);
  }
</style>
