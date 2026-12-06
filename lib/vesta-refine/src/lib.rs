#![cfg_attr(
    not(test),
    deny(clippy::unwrap_used, clippy::expect_used, clippy::panic)
)]

//! Headless engine to load Anki decks (TSV / APKG), enrich card notes via LLM
//! prompts, and save updated annotations back to disk.

use serde::{Deserialize, Serialize};
use vesta_translate::{Translator, TranslatorConfig, provider_defaults};

mod cards;
pub use cards::{analyze_tsv_columns, load_cards, save_cards};
pub mod engine;
pub use engine::{RefineEvent, RefineRunConfig, RefineRunSummary, refine_cards_tiered};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RefineCard {
    pub id: String,

    pub expression: String,

    pub meaning: String,

    pub notes: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RefineUpdate {
    pub id: String,
    pub notes: String,
}

#[derive(Debug, Clone, Deserialize)]
pub struct RefineLlmConfig {
    pub api_type: String,
    pub api_key: Option<String>,
    pub api_url: Option<String>,
    pub model: Option<String>,
}

pub async fn refine_card_llm(
    card: &RefineCard,
    prompt: &str,
    config: RefineLlmConfig,
) -> Result<String, String> {
    let translator = Translator::try_new(resolve_llm_config(config)?)
        .map_err(|e| format!("Failed to configure HTTP client: {e}"))?;

    translator
        .generate_response(&interpolate_prompt(prompt, card))
        .await
        .map_err(|e| format!("LLM request failed: {e}"))
}

fn resolve_llm_config(config: RefineLlmConfig) -> Result<TranslatorConfig, String> {
    let provider = config.api_type.to_lowercase();
    if !matches!(
        provider.as_str(),
        "local"
            | "custom"
            | "openai"
            | "google"
            | "gemini"
            | "groq"
            | "openrouter"
            | "mistral"
            | "nvidia"
            | "anthropic"
    ) {
        return Err(format!("Unsupported API provider: {}", config.api_type));
    }
    let (api_type, default_url, _, default_model) = provider_defaults(&provider);
    let api_key = config.api_key.filter(|key| !key.trim().is_empty());
    if !vesta_translate::provider_allows_missing_key(&provider) && api_key.is_none() {
        return Err("Missing API key".to_string());
    }
    Ok(TranslatorConfig {
        api_type,
        api_key,
        base_url: config
            .api_url
            .map(|url| url.trim().to_string())
            .filter(|url| !url.is_empty())
            .unwrap_or_else(|| default_url.to_string()),
        model: config
            .model
            .map(|m| m.trim().to_string())
            .filter(|m| !m.is_empty())
            .unwrap_or_else(|| default_model.to_string()),
    })
}

pub fn interpolate_prompt(template: &str, card: &RefineCard) -> String {
    let expression = strip_html(&card.expression);
    let meaning = strip_html(&card.meaning);
    let mut out = String::with_capacity(template.len());
    let mut rest = template;

    // Single-pass scan so card fields containing `{{...}}` are never re-expanded.
    while let Some(start) = rest.find("{{") {
        out.push_str(&rest[..start]);
        let after_open = &rest[start + 2..];
        let Some(end) = after_open.find("}}") else {
            out.push_str("{{");
            rest = after_open;
            continue;
        };
        let key = &after_open[..end];
        if key.contains("{{") {
            out.push_str("{{");
            rest = after_open;
            continue;
        }
        match key {
            "expression" | "front" => out.push_str(&expression),
            "meaning" | "back" => out.push_str(&meaning),
            "notes" => out.push_str(&card.notes),
            _ => {
                out.push_str("{{");
                out.push_str(key);
                out.push_str("}}");
            }
        }
        rest = &after_open[end + 2..];
    }

    out.push_str(rest);
    out
}

pub fn strip_html(text: &str) -> std::borrow::Cow<'_, str> {
    if !text.contains('<') {
        return std::borrow::Cow::Borrowed(text);
    }
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(open) = rest.find('<') {
        out.push_str(&rest[..open]);
        let after_open = &rest[open + 1..];
        let starts_like_tag = after_open
            .as_bytes()
            .first()
            .is_some_and(|b| b.is_ascii_alphabetic() || *b == b'/');
        if starts_like_tag && let Some(close) = after_open.find('>') {
            rest = &after_open[close + 1..];
        } else {
            out.push('<');
            rest = after_open;
        }
    }
    out.push_str(rest);
    std::borrow::Cow::Owned(out)
}

#[cfg(test)]
mod config_tests {
    use super::*;

    #[test]
    fn legacy_configuration_uses_shared_defaults_and_preserves_overrides() {
        for provider in [
            "google",
            "gemini",
            "groq",
            "openrouter",
            "local",
            "custom",
            "openai",
            "mistral",
            "nvidia",
            "anthropic",
        ] {
            let config = resolve_llm_config(RefineLlmConfig {
                api_type: provider.into(),
                api_key: Some("key".into()),
                api_url: None,
                model: None,
            })
            .unwrap();
            let (api_type, url, _, model) = provider_defaults(provider);
            assert_eq!(config.api_type, api_type);
            assert_eq!(config.base_url, url);
            assert_eq!(config.model, model);
        }
        for unsupported in ["github", "unsupported"] {
            let err = resolve_llm_config(RefineLlmConfig {
                api_type: unsupported.into(),
                api_key: Some("key".into()),
                api_url: None,
                model: None,
            })
            .err()
            .unwrap();
            assert_eq!(err, format!("Unsupported API provider: {unsupported}"));
        }
        let custom = resolve_llm_config(RefineLlmConfig {
            api_type: "custom".into(),
            api_key: Some("  ".into()),
            api_url: Some("http://localhost:8080/v1".into()),
            model: Some("custom-model".into()),
        })
        .unwrap();
        assert!(custom.api_key.is_none());
        assert_eq!(custom.base_url, "http://localhost:8080/v1");
        assert_eq!(custom.model, "custom-model");
        for provider in [
            "google",
            "groq",
            "openrouter",
            "openai",
            "mistral",
            "nvidia",
            "anthropic",
            "unsupported",
        ] {
            assert!(
                resolve_llm_config(RefineLlmConfig {
                    api_type: provider.into(),
                    api_key: Some("  ".into()),
                    api_url: None,
                    model: None,
                })
                .is_err(),
                "Provider {provider} should fail without API key or when unsupported"
            );
        }
    }

    #[test]
    fn interpolate_prompt_does_not_reexpand_nested_placeholders() {
        let card = RefineCard {
            id: "1".into(),
            expression: "literal {{meaning}} and {{notes}}".into(),
            meaning: "secret {{notes}}".into(),
            notes: "note {{expression}}".into(),
        };
        let rendered = interpolate_prompt(
            "E={{expression}}|F={{front}}|M={{meaning}}|B={{back}}|N={{notes}}|U={{unknown}}",
            &card,
        );
        assert_eq!(
            rendered,
            "E=literal {{meaning}} and {{notes}}|F=literal {{meaning}} and {{notes}}|M=secret {{notes}}|B=secret {{notes}}|N=note {{expression}}|U={{unknown}}"
        );

        let partial = interpolate_prompt("{{prefix {{expression}}", &card);
        assert_eq!(partial, "{{prefix literal {{meaning}} and {{notes}}");
    }

    #[test]
    fn strip_html_preserves_math_and_unclosed_angle_brackets() {
        assert_eq!(strip_html("2 < 3"), "2 < 3");
        assert_eq!(strip_html("2 < 3 and 5 > 4"), "2 < 3 and 5 > 4");
        assert_eq!(strip_html("x <10 and <b>bold</b>"), "x <10 and bold");
        assert_eq!(strip_html("a <unclosed tag"), "a <unclosed tag");
        assert_eq!(strip_html("<div>hello</div>"), "hello");
    }
}
