import type { ApiProviderId } from "$lib/config/apiKeys";
import * as vestaConfig from "$lib/config/vestaConfig";
import { normalizeTierList } from "$lib/config/tierNormalization";

// ─── Translation Tiers (priority list with automatic failover) ────────────────
//
// A "tier list" is an ordered list of tiers. tiers[0] is the highest-priority
// tier. Each tier holds one or more entries; within a tier, entries are used
// in round-robin, and when an entire tier exhausts its limits, execution
// automatically fails over to the next tier (handled by the Rust backend).
//
// Each entry points to a saved API key (apiKeyId) and a specific model, so
// the same key can appear multiple times with different models in the same
// tier, taking advantage of per-model quotas with a single key.

export interface TierEntry {
  id: string;
  provider: ApiProviderId;
  /** Reference to ApiKeyConfig.id. Empty for keyless local providers. */
  apiKeyId: string;
  /** Model ID to call. */
  model: string;
  /** Optional RPM override (requests/minute). */
  rpm?: number;
  /** Optional per-run request budget. */
  maxRequests?: number;
}

export interface Tier {
  id: string;
  entries: TierEntry[];
}

const TIERS_KEY = "vesta-translate-tiers";
export const TIERS_UPDATED_EVENT = "vesta:tiers-updated";

export function newTierId(): string {
  return `tier-${Date.now().toString(36)}-${Math.random().toString(36).slice(2, 6)}`;
}

export function newTierEntryId(): string {
  return `te-${Date.now().toString(36)}-${Math.random().toString(36).slice(2, 6)}`;
}

export function loadTiers(): Tier[] {
  try {
    const raw = vestaConfig.getItem(TIERS_KEY);
    if (raw) {
      const parsed = JSON.parse(raw);
      const normalized = normalizeTierList(parsed, newTierId, newTierEntryId, (provider) => provider as ApiProviderId);
      if (normalized) return normalized;
    }
  } catch {
    /* ignore */
  }
  return [];
}

export function saveTiers(tiers: Tier[]): void {
  vestaConfig.setItem(TIERS_KEY, JSON.stringify(tiers));
  if (typeof window !== "undefined") {
    window.dispatchEvent(new CustomEvent(TIERS_UPDATED_EVENT));
  }
}

/** True if at least one entry has a valid model (tiers are configured and usable). */
export function tiersHaveUsableEntries(tiers: Tier[]): boolean {
  return tiers.some((t) => t.entries.some((e) => e.model && e.model.trim().length > 0));
}
