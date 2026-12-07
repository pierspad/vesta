import { downloadDir } from "@tauri-apps/api/path";
import { openUrl } from "@tauri-apps/plugin-opener";
import { pluginsStore } from "$lib/stores/pluginsStore.svelte";
import { snackbar } from "$lib/stores/snackbarStore.svelte";
import { writeClipboard } from "$lib/utils/clipboard";
import { guardedOpen } from "$lib/utils/dialogGuard";
import { invokeCommand } from "$lib/services/tauriClient";
import type { PathInputWidget, PluginSettingField, WidgetNode } from "$lib/services/pluginClient";
import { isLocalMediaPath, isSafeExternalUrl } from "./pluginTree";

/** Opens an external URL in the system browser after scheme validation. */
export function openSafeUrl(url: string | undefined | null): void {
  if (!isSafeExternalUrl(url)) return;
  void openUrl(url!.trim()).catch((e: any) => snackbar.show(e?.message || String(e), "error"));
}

/** Creates a local media server URL resolver that caches server connection info. */
export function createMediaUrlResolver() {
  let mediaServerInfoPromise: Promise<[number, string] | null> | null = null;

  function resolveMediaSrc(
    raw: string | undefined,
    resolvedMediaUrls: Record<string, string>
  ): string | undefined {
    if (!raw) return undefined;
    const trimmed = raw.trim();
    if (!trimmed) return undefined;
    if (isLocalMediaPath(trimmed)) return resolvedMediaUrls[trimmed];
    if (isSafeExternalUrl(trimmed)) return trimmed;
    return undefined;
  }

  async function resolveLocalMediaUrls(
    paths: string[],
    resolvedMediaUrls: Record<string, string>,
    failedMediaPaths: Record<string, boolean>
  ): Promise<void> {
    const pending = [...new Set(paths)].filter(
      (p) => isLocalMediaPath(p) && !resolvedMediaUrls[p] && !failedMediaPaths[p]
    );
    if (!pending.length) return;
    try {
      if (!mediaServerInfoPromise) {
        mediaServerInfoPromise = invokeCommand<[number, string]>("get_media_server_info")
          .then((res) => (Array.isArray(res) && res.length >= 2 ? res : null))
          .catch(() => null);
      }
      const info = await mediaServerInfoPromise;
      if (!info) {
        mediaServerInfoPromise = null;
        for (const p of pending) failedMediaPaths[p] = true;
        return;
      }
      const [port, token] = info;
      for (const p of pending) {
        resolvedMediaUrls[p] =
          `http://127.0.0.1:${port}/media?path=${encodeURIComponent(p)}&token=${encodeURIComponent(token)}`;
      }
    } catch {
      mediaServerInfoPromise = null;
      for (const p of pending) failedMediaPaths[p] = true;
    }
  }

  return { resolveMediaSrc, resolveLocalMediaUrls };
}

/** Resolves default Downloads directory values for pathInput widgets once per widget ID. */
export async function resolvePathDefaultDirs(
  node: WidgetNode | null | undefined,
  values: Record<string, any>,
  initializedDefaultDirs: Set<string>
): Promise<void> {
  if (!node) return;
  if (
    node.type === "pathInput" &&
    node.defaultDir === "downloads" &&
    !node.defaultValue &&
    !values[node.id] &&
    !initializedDefaultDirs.has(node.id)
  ) {
    initializedDefaultDirs.add(node.id);
    try {
      const dir = await downloadDir();
      if (dir && !values[node.id]) {
        values[node.id] = dir;
      }
    } catch {
      // Fallback gracefully in non-Tauri or test environments
    }
  }
  if ("children" in node && Array.isArray(node.children)) {
    for (const child of node.children) {
      void resolvePathDefaultDirs(child, values, initializedDefaultDirs);
    }
  }
}

/** Displays a snackbar notification attached to a plugin response, root, or patch. */
export function triggerPluginSnackbar(res: any): void {
  if (!res || typeof res !== "object") return;
  const item =
    res.snackbar ||
    res.notification ||
    res.root?.snackbar ||
    res.root?.notification ||
    (res.patch as any)?.snackbar ||
    (res.patch as any)?.notification;
  if (!item) return;

  const message = typeof item === "string" ? item : item.message || item.text || item.msg;
  if (!message || typeof message !== "string") return;

  const rawType =
    (typeof item === "object" ? item.type || item.variant || item.level : "info")?.toLowerCase?.() ||
    "info";
  if (rawType === "success") {
    snackbar.success(message);
  } else if (rawType === "error" || rawType === "danger") {
    snackbar.error(message);
  } else if (rawType === "warning" || rawType === "warn") {
    snackbar.warning(message);
  } else {
    snackbar.info(message);
  }
}

/** Briefly pulses an amber focus ring around a target element when reduced motion is off. */
export function pulseOutline(target: HTMLElement): void {
  if (!target.animate || window.matchMedia("(prefers-reduced-motion: reduce)").matches) return;
  for (const animation of target.getAnimations?.() ?? []) animation.cancel();
  target.animate(
    [
      { boxShadow: "0 0 0 0 transparent" },
      { boxShadow: "0 0 0 3px var(--color-amber-400)" },
      { boxShadow: "0 0 0 0 transparent" },
    ],
    { duration: 420, iterations: 2 }
  );
}

/** Svelte action that pulses a password field on mount or when a missing-value warning becomes active. */
export function pulseMissingPassword(
  target: HTMLElement,
  warning: string | undefined,
): { update: (next: string | undefined) => void } {
  let activeWarning = Boolean(warning);
  if (activeWarning) pulseOutline(target);
  return {
    update(next: string | undefined) {
      const nextActive = Boolean(next);
      if (!activeWarning && nextActive) {
        pulseOutline(target);
      }
      activeWarning = nextActive;
    },
  };
}

/** Opens the guarded file/folder picker for a pathInput widget and triggers change on selection. */
export async function browsePluginPath(
  node: PathInputWidget,
  currentValue: string | undefined,
  onSelected: (path: string) => void
): Promise<void> {
  const isDirectory = node.pickerType !== "file";
  try {
    const selected = await guardedOpen({
      directory: isDirectory,
      multiple: false,
      defaultPath: currentValue || undefined,
      filters: node.filters,
    });
    if (selected && typeof selected === "string") {
      onSelected(selected);
    }
  } catch (e: any) {
    snackbar.show(e?.message || String(e), "error");
  }
}

/** Persists plugin settings fields from the active values map. */
export async function savePluginSettings(
  pluginId: string,
  fields: PluginSettingField[],
  values: Record<string, any>
): Promise<void> {
  const subset: Record<string, any> = {};
  for (const f of fields) {
    if (values[f.id] !== undefined) {
      subset[f.id] = values[f.id];
    }
  }
  await pluginsStore.saveSettings(pluginId, subset);
}

/** Copies a plugin output file path to the system clipboard. */
export async function copyPluginPath(path: string, copiedLabel: string): Promise<void> {
  await writeClipboard(path, copiedLabel);
}

/** Opens a plugin output file or its containing folder via the Tauri backend. */
export async function openPluginPath(path: string, folder = false): Promise<void> {
  try {
    await invokeCommand("open_output_path", { path, folder });
  } catch (e: any) {
    snackbar.show(e?.message || String(e), "error");
  }
}
