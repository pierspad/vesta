use serde::{Deserialize, Serialize};

use crate::rate_limiter::RateLimitConfig;
use crate::translator::{ApiType, DEFAULT_GOOGLE_MODEL, Translator, TranslatorConfig};
use crate::{PoolEntry, TranslatorPool};

#[derive(Clone, Serialize, Deserialize)]
pub struct TierEntry {
    pub provider: String,

    pub model: String,

    pub api_key: Option<String>,

    pub api_url: Option<String>,

    pub rpm: Option<u32>,

    pub max_requests: Option<u32>,
}

impl std::fmt::Debug for TierEntry {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("TierEntry")
            .field("provider", &self.provider)
            .field("model", &self.model)
            .field("api_key", &self.api_key.as_ref().map(|_| "[REDACTED]"))
            .field("api_url", &self.api_url)
            .field("rpm", &self.rpm)
            .field("max_requests", &self.max_requests)
            .finish()
    }
}

pub fn provider_defaults(provider: &str) -> (ApiType, &'static str, u32, &'static str) {
    match provider.to_lowercase().as_str() {
        "openai" => (
            ApiType::Local,
            "https://api.openai.com/v1",
            0,
            "gpt-4o-mini",
        ),
        "google" | "gemini" => (
            ApiType::Google,
            "https://generativelanguage.googleapis.com/v1beta",
            15,
            DEFAULT_GOOGLE_MODEL,
        ),
        "groq" => (
            ApiType::Groq,
            "https://api.groq.com/openai/v1",
            30,
            "openai/gpt-oss-20b",
        ),
        "openrouter" => (
            ApiType::OpenRouter,
            "https://openrouter.ai/api/v1",
            20,
            "google/gemini-2.5-flash",
        ),
        "mistral" => (
            ApiType::Local,
            "https://api.mistral.ai/v1",
            30,
            "mistral-small-latest",
        ),
        "nvidia" => (
            ApiType::Local,
            "https://integrate.api.nvidia.com/v1",
            40,
            "openai/gpt-oss-20b",
        ),
        "anthropic" => (
            ApiType::Anthropic,
            "https://api.anthropic.com/v1",
            20,
            "claude-haiku-4-5",
        ),

        _ => (ApiType::Local, "http://localhost:11434/v1", 0, "llama3.2"),
    }
}

pub fn provider_allows_missing_key(provider: &str) -> bool {
    matches!(provider.to_lowercase().as_str(), "local" | "custom")
}

fn prepare_entry_parts(
    entry: &TierEntry,
    tier_human: usize,
) -> (
    TranslatorConfig,
    Option<std::sync::Arc<crate::RateLimiter>>,
    Option<u32>,
    String,
) {
    let (api_type, default_url, default_rpm, default_model) = provider_defaults(&entry.provider);
    let base_url = entry
        .api_url
        .clone()
        .filter(|u| !u.trim().is_empty())
        .unwrap_or_else(|| default_url.to_string());
    let model = if entry.model.trim().is_empty() {
        default_model.to_string()
    } else {
        entry.model.clone()
    };
    let api_key = entry.api_key.clone().filter(|k| !k.trim().is_empty());
    let config = TranslatorConfig {
        api_type,
        api_key,
        base_url,
        model: model.clone(),
    };
    let rpm = entry.rpm.unwrap_or(default_rpm);
    let rate_limiter = (rpm > 0).then(|| RateLimitConfig::with_burst(rpm, 3).create_limiter());

    (
        config,
        rate_limiter,
        entry.max_requests,
        format!("T{} · {} · {}", tier_human, entry.provider, model),
    )
}

/// Fallible variant for callers that need to report HTTP client setup errors.
pub fn try_build_pool_entry(
    entry: &TierEntry,
    tier_human: usize,
) -> Result<PoolEntry, reqwest::Error> {
    let (config, rate_limiter, max_requests, label) = prepare_entry_parts(entry, tier_human);
    Ok(PoolEntry {
        translator: Translator::try_new(config)?,
        rate_limiter,
        max_requests,
        label,
    })
}

/// Compatibility wrapper that preserves the original infallible API.
pub fn build_pool_entry(entry: &TierEntry, tier_human: usize) -> PoolEntry {
    let (config, rate_limiter, max_requests, label) = prepare_entry_parts(entry, tier_human);
    PoolEntry {
        translator: Translator::new(config),
        rate_limiter,
        max_requests,
        label,
    }
}

pub fn build_pool(tiers: &[Vec<TierEntry>]) -> Result<TranslatorPool, String> {
    let mut pool = Vec::new();
    for (tier_index, tier) in tiers.iter().enumerate() {
        let mut built_tier = Vec::new();
        for entry in tier.iter().filter(|entry| {
            !entry.model.trim().is_empty()
                && (provider_allows_missing_key(&entry.provider)
                    || entry
                        .api_key
                        .as_deref()
                        .is_some_and(|key| !key.trim().is_empty()))
        }) {
            built_tier.push(
                try_build_pool_entry(entry, tier_index + 1).map_err(|error| {
                    format!(
                        "Could not configure HTTP client for tier {} provider {}: {error}",
                        tier_index + 1,
                        entry.provider
                    )
                })?,
            );
        }
        if !built_tier.is_empty() {
            pool.push(built_tier);
        }
    }

    if pool.is_empty() {
        return Err(
            "No translation tiers configured. Add at least one provider endpoint to the priority tiers."
                .to_string(),
        );
    }

    Ok(pool)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_provider_defaults() {
        let (api_type, url, _, _) = provider_defaults("OPENAI");
        assert_eq!(api_type, ApiType::Local);
        assert_eq!(url, "https://api.openai.com/v1");
        let (api_type, url, rpm, model) = provider_defaults("google");
        assert_eq!(api_type, ApiType::Google);
        assert_eq!(url, "https://generativelanguage.googleapis.com/v1beta");
        assert_eq!(rpm, 15);
        assert_eq!(model, DEFAULT_GOOGLE_MODEL);
        assert_eq!(TranslatorConfig::default().model, DEFAULT_GOOGLE_MODEL);

        let (api_type, url, rpm, model) = provider_defaults("groq");
        assert_eq!(api_type, ApiType::Groq);
        assert_eq!(url, "https://api.groq.com/openai/v1");
        assert_eq!(rpm, 30);
        assert_eq!(model, "openai/gpt-oss-20b");

        let (api_type, url, _, model) = provider_defaults("nvidia");
        assert_eq!(api_type, ApiType::Local);
        assert_eq!(url, "https://integrate.api.nvidia.com/v1");
        assert_eq!(model, "openai/gpt-oss-20b");

        let (api_type, url, rpm, model) = provider_defaults("anthropic");
        assert_eq!(api_type, ApiType::Anthropic);
        assert_eq!(url, "https://api.anthropic.com/v1");
        assert_eq!(rpm, 20);
        assert_eq!(model, "claude-haiku-4-5");

        for unknown in ["unknown_local", "github"] {
            let (api_type, url, rpm, model) = provider_defaults(unknown);
            assert_eq!(api_type, ApiType::Local);
            assert_eq!(url, "http://localhost:11434/v1");
            assert_eq!(rpm, 0);
            assert_eq!(model, "llama3.2");
        }
    }

    #[test]
    fn test_provider_allows_missing_key() {
        assert!(provider_allows_missing_key("local"));
        assert!(provider_allows_missing_key("LOCAL"));
        assert!(provider_allows_missing_key("custom"));
        assert!(!provider_allows_missing_key("google"));
        assert!(!provider_allows_missing_key("openai"));
        assert!(!provider_allows_missing_key("anthropic"));
    }

    #[test]
    fn test_build_pool_success() {
        let tiers = vec![
            vec![TierEntry {
                provider: "google".to_string(),
                model: "gemini-2.5-flash".to_string(),
                api_key: Some("test-key".to_string()),
                api_url: None,
                rpm: Some(10),
                max_requests: Some(50),
            }],
            vec![TierEntry {
                provider: "local".to_string(),
                model: "qwen2.5".to_string(),
                api_key: None, // allowed for local
                api_url: Some("http://localhost:11434/v1".to_string()),
                rpm: None,
                max_requests: None,
            }],
        ];

        let pool = build_pool(&tiers).unwrap();
        assert_eq!(pool.len(), 2);
        assert_eq!(pool[0].len(), 1);
        assert!(pool[0][0].label.contains("T1 · google · gemini-2.5-flash"));
        assert!(pool[0][0].rate_limiter.is_some());
        assert_eq!(pool[0][0].max_requests, Some(50));

        assert_eq!(pool[1].len(), 1);
        assert!(pool[1][0].label.contains("T2 · local · qwen2.5"));
    }

    #[test]
    fn test_build_pool_empty_or_invalid_returns_err() {
        let empty_tiers: Vec<Vec<TierEntry>> = vec![];
        assert!(build_pool(&empty_tiers).is_err());

        // Remote provider with missing key gets dropped, leaving pool empty -> error
        let invalid_tiers = vec![vec![TierEntry {
            provider: "google".to_string(),
            model: "gemini-2.5-flash".to_string(),
            api_key: None, // Missing key for google -> dropped
            api_url: None,
            rpm: None,
            max_requests: None,
        }]];
        assert!(build_pool(&invalid_tiers).is_err());
    }

    #[test]
    fn max_requests_zero_is_preserved_and_tier_entry_debug_redacts_api_key() {
        let entry = TierEntry {
            provider: "openai".into(),
            model: "gpt-4o-mini".into(),
            api_key: Some("secret-tier-key".into()),
            api_url: None,
            rpm: Some(10),
            max_requests: Some(0),
        };
        let debug = format!("{entry:?}");
        assert!(!debug.contains("secret-tier-key"));
        assert!(debug.contains("[REDACTED]"));

        let built = build_pool_entry(&entry, 1);
        assert_eq!(built.max_requests, Some(0));

        let try_built = try_build_pool_entry(&entry, 1).unwrap();
        assert_eq!(try_built.max_requests, Some(0));

        let pool = build_pool(&[vec![entry]]).unwrap();
        assert_eq!(pool[0][0].max_requests, Some(0));
    }
}
