/**
 * Shared helpers for the tiered LLM system (Translate, Annotate/Refine, …).
 *
 * Single source of truth for:
 *  - building the `tiers` payload passed to Tauri commands
 *    (resolving referenced API keys by id);
 *  - verifying that at least one endpoint is usable before starting a run
 *    (including pinging local servers).
 *
 * Unavailability reasons are typed codes: each tab maps them to its own
 * i18n strings.
 */

import { supportsCapability, type ApiKeyConfig } from "$lib/config/apiKeys";
import { type Tier } from "$lib/config/translationTiers";
import { providers } from "$lib/config/llmProviders";
import { ocrModelsStore } from "$lib/stores/ocrModelsStore.svelte";
import { fetchModelsFromEndpoint } from "$lib/services/modelDiscovery";
import { t } from "$lib/i18n";

/** Serialized entry for Tauri commands (serde contract with `vesta_translate::TierEntry`). */
export interface TierEntryPayload {
  provider: string;
  model: string;
  api_key: string | null;
  api_url: string | null;
  rpm: number | null;
  max_requests: number | null;
}

/**
 * Builds the tiered payload by resolving referenced API keys.
 * Returns `null` if no entry is usable.
 */
export function buildTiersPayload(
  tiers: Tier[],
  apiKeys: ApiKeyConfig[],
  capability: "llm" | "itt" = "llm",
): TierEntryPayload[][] | null {
  const out: TierEntryPayload[][] = [];
  for (const tier of tiers) {
    const entries: TierEntryPayload[] = [];
    for (const e of tier.entries) {
      if (capability === "itt" && (e.provider === "local_ocr" || e.apiKeyId === "local_ocr")) {
        const requestedId = e.model?.trim() || ocrModelsStore.defaultOcrModel;
        const localModel =
          ocrModelsStore.ocrModels.find((m) => m.id === requestedId && m.downloaded) ??
          ocrModelsStore.ocrModels.find((m) => m.downloaded);
        if (!localModel) continue;
        entries.push({
          provider: "local_ocr",
          model: localModel.id,
          api_key: null,
          api_url: null,
          rpm: null,
          max_requests: null,
        });
        continue;
      }
      if (!e.model || !e.model.trim()) continue;
      const key = apiKeys.find((k) => k.id === e.apiKeyId) || (e.provider === "local" ? apiKeys.find(k => k.id === "local") : undefined);
      if (key?.capabilities && !supportsCapability(key, capability)) continue;
      const provider = e.provider || key?.apiType || "google";
      const apiKeyVal = key?.apiKey?.trim() || null;
      const apiUrl = key?.apiUrl?.trim() || providers[provider]?.defaultApiUrl || null;
      // Remote entries without a valid key are skipped.
      if (!apiKeyVal && provider !== "local" && provider !== "custom") continue;
      entries.push({
        provider,
        model: e.model.trim(),
        api_key: apiKeyVal,
        api_url: apiUrl,
        rpm: e.rpm ?? null,
        max_requests: e.maxRequests ?? null,
      });
    }
    if (entries.length > 0) out.push(entries);
  }
  return out.length > 0 ? out : null;
}

/** Reason why tiers are currently unavailable. */
export type TiersUnavailableReason =
  | "noneConfigured"
  | "localOffline"
  | "keyMissing"
  | "incomplete"
  | "unknown";

export type TiersAvailability =
  | { available: true }
  | { available: false; reason: TiersUnavailableReason };

/**
 * Verifies that at least one tier endpoint is usable:
 * local/custom providers are pinged (`/models`), while remote ones
 * require a valid key.
 */
export async function checkTiersAvailability(
  tiers: Tier[],
  apiKeys: ApiKeyConfig[],
): Promise<TiersAvailability> {
  const configuredEntries = tiers.flatMap((tier) =>
    tier.entries.filter((e) => e.model && e.model.trim()),
  );
  if (configuredEntries.length === 0) {
    return { available: false, reason: "noneConfigured" };
  }

  let hasOnlineLocal = false;
  let hasValidRemote = false;
  let hasKeyMissing = false;
  let hasOfflineLocal = false;
  let hasIncomplete = false;
  // Multiple configured models may use the same local/custom server. Probe
  // each endpoint once per availability check while preserving per-entry
  // credential and capability validation above.
  const probes = new Map<string, Promise<boolean>>();

  await Promise.all(
    configuredEntries.map(async (e) => {
      const key = apiKeys.find((k) => k.id === e.apiKeyId) || (e.provider === "local" ? apiKeys.find(k => k.id === "local") : undefined);
      if (key?.capabilities && !supportsCapability(key, "llm")) { hasIncomplete = true; return; }
      const provider = e.provider || key?.apiType || "google";
      const apiKeyVal = key?.apiKey?.trim() || null;

      if (provider === "local" || provider === "custom") {
        const apiUrl = key?.apiUrl?.trim() || providers[provider]?.defaultApiUrl || "";
        if (!apiUrl.trim()) {
          hasIncomplete = true;
          return;
        }
        const probeKey = JSON.stringify([apiUrl, apiKeyVal || ""]);
        let probe = probes.get(probeKey);
        if (!probe) {
          probe = fetchModelsFromEndpoint(apiUrl, apiKeyVal || "", 2000)
            .then((models) => Boolean(models && models.length > 0))
            .catch((error) => {
              // A reachable server may omit discovery while supporting manual model IDs.
              return Boolean(error && typeof error === "object" && "status" in error && [404, 405].includes(Number(error.status)));
            });
          probes.set(probeKey, probe);
        }
        if (await probe) hasOnlineLocal = true;
        else hasOfflineLocal = true;
      } else if (!apiKeyVal) {
        hasKeyMissing = true;
      } else {
        hasValidRemote = true;
      }
    }),
  );

  if (hasOnlineLocal || hasValidRemote) return { available: true };
  if (hasOfflineLocal && !hasKeyMissing && !hasIncomplete) {
    return { available: false, reason: "localOffline" };
  }
  if (hasKeyMissing && !hasOfflineLocal && !hasIncomplete) {
    return { available: false, reason: "keyMissing" };
  }
  if (hasIncomplete && !hasOfflineLocal && !hasKeyMissing) {
    return { available: false, reason: "incomplete" };
  }
  if (hasOfflineLocal) return { available: false, reason: "localOffline" };
  return { available: false, reason: "unknown" };
}

/**
 * Translates a `TiersUnavailableReason` into the UI message to display.
 * RefineTab and TranslateTab were repeating the same switch statement —
 * in practice they resolve to the same i18n keys, so the mapping is shared
 * here; only the "unknown" case fallback stays per-caller (each tab has
 * a different generic error message).
 */
export function tiersUnavailableMessage(
  reason: TiersUnavailableReason,
  fallbackKey: string = "tiers.noneConfigured",
): string {
  switch (reason) {
    case "noneConfigured":
      return t("tiers.noneConfigured");
    case "localOffline":
      return t("settings.llmConfigIncompleteDescLocalOffline");
    case "keyMissing":
      return t("settings.llmConfigIncompleteDescKey");
    case "incomplete":
      return t("settings.llmConfigIncompleteDescCustomEmpty");
    default:
      return t(fallbackKey);
  }
}

/** Counts for the UI summary ("N tier · M endpoint"). */
export function countTiersAndEndpoints(tiers: Tier[]): { tiers: number; endpoints: number } {
  const usable = tiers.filter((tier) => tier.entries.some((e) => e.model && e.model.trim()));
  return {
    tiers: usable.length,
    endpoints: usable.reduce(
      (sum, tier) => sum + tier.entries.filter((e) => e.model && e.model.trim()).length,
      0,
    ),
  };
}
