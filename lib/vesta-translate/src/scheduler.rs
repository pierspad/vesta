use crate::{RateLimiter, Translator};
use std::sync::Arc;

// =====================================================================================
//  TIERED SCHEDULER
//
//  A "pool" is an ordered list of tiers. Each tier contains one or more `PoolEntry`
//  items (provider + model + API key, each with its own rate limiter and budget).
//
//  Execution policy:
//   • Within a tier, entries are used in round-robin order (load-balanced).

#[derive(Clone)]
pub struct PoolEntry {
    pub translator: Translator,

    pub rate_limiter: Option<Arc<RateLimiter>>,

    pub max_requests: Option<u32>,

    pub label: String,
}

pub type TranslatorPool = Vec<Vec<PoolEntry>>;

struct EntryRuntime {
    exhausted: bool,
    remaining: Option<u32>,
}

struct TierRuntime {
    entries: Vec<EntryRuntime>,
    cursor: usize,
}

pub struct TierScheduler {
    tiers: Vec<TierRuntime>,
    active: usize,
}

impl TierScheduler {
    pub fn new(pool: &TranslatorPool) -> Self {
        let tiers = pool
            .iter()
            .map(|entries| TierRuntime {
                entries: entries
                    .iter()
                    .map(|e| EntryRuntime {
                        exhausted: false,
                        remaining: e.max_requests,
                    })
                    .collect(),
                cursor: 0,
            })
            .collect();
        Self { tiers, active: 0 }
    }

    pub fn acquire(&mut self) -> Option<(usize, usize)> {
        while self.active < self.tiers.len() {
            let active = self.active;
            let tier = &mut self.tiers[active];
            let n = tier.entries.len();
            if n > 0 {
                for off in 0..n {
                    let i = (tier.cursor + off) % n;
                    let entry = &mut tier.entries[i];
                    if entry.exhausted {
                        continue;
                    }
                    if let Some(0) = entry.remaining {
                        entry.exhausted = true;
                        continue;
                    }
                    if let Some(r) = entry.remaining.as_mut() {
                        *r -= 1;
                    }
                    tier.cursor = (i + 1) % n;
                    return Some((active, i));
                }
            }

            self.active += 1;
        }
        None
    }

    pub fn report_exhausted(&mut self, tier: usize, idx: usize) {
        if let Some(t) = self.tiers.get_mut(tier)
            && let Some(e) = t.entries.get_mut(idx)
        {
            e.exhausted = true;
        }
    }

    pub fn active_tier_human(&self) -> usize {
        self.active + 1
    }
}

pub fn is_rate_limit_error(error: &anyhow::Error) -> bool {
    if let Some(provider) = error.downcast_ref::<crate::ProviderError>() {
        return provider.kind == crate::ProviderFailureKind::RateLimit;
    }
    // Preserve compatibility with errors from legacy/custom integrations.
    let s = error.to_string().to_lowercase();
    s.contains("429")
        || s.contains("rate limit")
        || s.contains("rate-limit")
        || s.contains("quota")
        || s.contains("resource_exhausted")
        || s.contains("resource exhausted")
        || s.contains("too many requests")
        || s.contains("limit exceeded")
        || s.contains("insufficient_quota")
}

pub fn pool_concurrency(pool: &TranslatorPool) -> usize {
    pool.iter().map(|t| t.len()).max().unwrap_or(1).clamp(1, 16)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn provider_categories_survive_context_without_parsing_messages() {
        for (kind, expected) in [
            (crate::ProviderFailureKind::RateLimit, true),
            (crate::ProviderFailureKind::Authentication, false),
        ] {
            let error = anyhow::Error::new(crate::ProviderError {
                provider: "test",
                status: 403,
                kind,
            })
            .context("request failed");
            assert_eq!(is_rate_limit_error(&error), expected);
        }
        assert!(is_rate_limit_error(&anyhow::anyhow!(
            "legacy quota exhausted"
        )));
    }

    #[test]
    fn scheduler_treats_max_requests_zero_as_disabled() {
        let pool = vec![vec![PoolEntry {
            translator: Translator::new(crate::TranslatorConfig::default()),
            rate_limiter: None,
            max_requests: Some(0),
            label: "disabled".into(),
        }]];
        let mut scheduler = TierScheduler::new(&pool);
        assert_eq!(scheduler.acquire(), None);
    }
}
