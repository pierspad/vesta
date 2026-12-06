<script lang="ts">
  import { locale } from "$lib/i18n";
  import type { PluginSettingField, SettingsWidget } from "$lib/services/pluginClient";
  import PluginHintAndLink from "./PluginHintAndLink.svelte";
  import PluginWidgetIcon from "./PluginWidgetIcon.svelte";

  interface Props {
    node: SettingsWidget;
    values: Record<string, any>;
    revealedPasswords: Record<string, boolean>;
    expertMode: boolean;
    onValueChange: (id: string, val: any) => void;
    onToggleReveal: (key: string) => void;
    onSave: (fields: PluginSettingField[]) => void | Promise<void>;
  }

  let {
    node,
    values,
    revealedPasswords,
    expertMode,
    onValueChange,
    onToggleReveal,
    onSave,
  }: Props = $props();

  let t = $derived($locale);
</script>

<div class="flex flex-col gap-4 p-4 rounded-xl border border-white/10 bg-white/[0.02] w-full">
  <h3 class="text-sm font-semibold text-white">{t("plugins.pluginSettings")}</h3>
  {#each node.fields as field}
    {#if !field.expertOnly || expertMode}
      {#if field.type === "checkbox"}
        <button
          type="button"
          role="checkbox"
          aria-checked={Boolean(values[field.id])}
          class="flex items-center gap-3 p-3 rounded-xl border transition-all text-left cursor-pointer {Boolean(values[field.id]) ? 'border-indigo-500/50 bg-indigo-500/10 text-white' : 'border-white/10 bg-white/[0.03] text-gray-300 hover:bg-white/[0.06]'}"
          onclick={() => onValueChange(field.id, !values[field.id])}
        >
          <div class="w-5 h-5 rounded-lg border flex items-center justify-center transition-colors {Boolean(values[field.id]) ? 'border-indigo-400 bg-indigo-600 text-white' : 'border-white/20 bg-black/20 text-transparent'}">
            <svg class="w-3.5 h-3.5" fill="none" stroke="currentColor" stroke-width="2.5" viewBox="0 0 24 24"><path stroke-linecap="round" stroke-linejoin="round" d="M5 13l4 4L19 7"/></svg>
          </div>
          <div class="flex flex-col">
            <span class="text-sm font-medium">{field.label}</span>
            {#if field.description}
              <span class="text-xs text-gray-400">{field.description}</span>
            {/if}
          </div>
        </button>
      {:else}
        <div class="flex flex-col gap-1.5 w-full">
          <label for="setting-{field.id}" class="text-xs font-medium text-gray-400">{field.label}</label>
          <div class="relative w-full">
            <input
              id="setting-{field.id}"
              type={field.type === "password" ? (revealedPasswords[`setting:${field.id}`] ? "text" : "password") : field.type === "number" ? "number" : "text"}
              value={values[field.id] ?? ""}
              oninput={(e) => onValueChange(field.id, field.type === "number" && e.currentTarget.value !== "" ? Number(e.currentTarget.value) : e.currentTarget.value)}
              placeholder={field.description ?? ""}
              class="h-10 px-3 {field.type === 'password' ? 'pr-10' : ''} w-full rounded-xl border border-white/10 bg-white/5 text-sm text-gray-100 placeholder-gray-500 focus:border-indigo-500 focus:ring-1 focus:ring-indigo-500 outline-none transition-colors"
            />
            {#if field.type === "password"}
              <button
                type="button"
                aria-pressed={!!revealedPasswords[`setting:${field.id}`]}
                aria-label={t("settings.toggleVisibility")}
                title={t("settings.toggleVisibility")}
                onclick={() => onToggleReveal(`setting:${field.id}`)}
                class="absolute inset-y-0 right-0 flex items-center pr-3 text-gray-400 hover:text-gray-200 transition-colors cursor-pointer"
              >
                <PluginWidgetIcon name="passwordToggle" revealed={!!revealedPasswords[`setting:${field.id}`]} />
              </button>
            {/if}
          </div>
          <PluginHintAndLink
            hint={field.hint}
            helpText={field.helpText ?? field.description}
            link={field.link}
            strongLink={true}
          />
        </div>
      {/if}
    {/if}
  {/each}
  <div class="flex justify-end pt-2">
    <button
      type="button"
      class="btn-primary text-xs px-4 py-2"
      onclick={() => onSave(node.fields)}
    >
      {t("plugins.saveSettings")}
    </button>
  </div>
</div>
