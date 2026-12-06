//! # vesta-translate CLI
//!
//! Command-line interface for translating SRT subtitles using LLM APIs with
//! tiered multi-provider failover (`vesta_translate::{build_pool, translate_subtitles_tiered_cancellable}`).

use anyhow::Result;
use clap::Parser;
use regex::Regex;
use serde::Deserialize;
use std::path::PathBuf;
use std::process::ExitCode;
use std::sync::LazyLock;
use tokio_util::sync::CancellationToken;
use vesta_parser::SrtParser;
use vesta_translate::{TierEntry, TranslationProgress, translate_subtitles_tiered_cancellable};

/// Configuration loaded from `config.toml`.
#[derive(Debug, Deserialize)]
struct Config {
    /// Precedence tiers: exhausting a tier (rate-limit or quota) triggers
    /// automatic failover to the next tier.
    #[serde(default)]
    tiers: Vec<TierConfig>,
    translation: TranslationConfig,
    #[serde(default)]
    output: OutputConfig,
}

#[derive(Debug, Deserialize)]
struct TierConfig {
    entries: Vec<TierEntry>,
}

#[derive(Debug, Deserialize)]
struct TranslationConfig {
    batch_size: usize,
    #[serde(default)]
    resume_overlap: Option<usize>,
}

#[derive(Debug, Deserialize)]
struct OutputConfig {
    #[serde(default = "default_filename_pattern")]
    filename_pattern: String,
}

fn default_filename_pattern() -> String {
    "{input_name}.{language}.srt".to_string()
}

impl Default for OutputConfig {
    fn default() -> Self {
        Self {
            filename_pattern: default_filename_pattern(),
        }
    }
}

fn parse_config(content: &str) -> Result<Config> {
    toml::from_str(content).map_err(|error: toml::de::Error| {
        let location = error
            .span()
            .map(|span| format!(" near byte {}", span.start))
            .unwrap_or_default();
        anyhow::anyhow!("Failed to parse config.toml{location}; check TOML syntax and field types")
    })
}

/// Pattern for `${VAR_NAME}` placeholders, compiled once on first use.
static ENV_VAR_PATTERN: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"\$\{([A-Z_][A-Z0-9_]*)\}").expect("Regex pattern is a compile-time constant")
});

/// Expands `${VAR_NAME}` placeholders within parsed configuration string fields
/// in a single pass so environment values cannot alter TOML structure or trigger
/// recursive expansion.
fn expand_env_in_str(content: &str) -> Result<String> {
    let mut result = String::with_capacity(content.len());
    let mut missing_vars = Vec::new();
    let mut last_end = 0usize;

    for cap in ENV_VAR_PATTERN.captures_iter(content) {
        let full_match = cap.get(0).expect("full capture group always exists");
        result.push_str(&content[last_end..full_match.start()]);
        let var_name = &cap[1];
        match std::env::var(var_name) {
            Ok(value) => result.push_str(&value),
            Err(_) => missing_vars.push(var_name.to_string()),
        }
        last_end = full_match.end();
    }
    result.push_str(&content[last_end..]);

    if !missing_vars.is_empty() {
        return Err(anyhow::anyhow!(
            "Missing required environment variables: {}\n\nPlease set them in your .env file.",
            missing_vars.join(", ")
        ));
    }

    Ok(result)
}

fn expand_config_env_vars(config: &mut Config) -> Result<()> {
    for tier in &mut config.tiers {
        for entry in &mut tier.entries {
            entry.provider = expand_env_in_str(&entry.provider)?;
            entry.model = expand_env_in_str(&entry.model)?;
            if let Some(ref mut api_key) = entry.api_key {
                *api_key = expand_env_in_str(api_key)?;
            }
            if let Some(ref mut api_url) = entry.api_url {
                *api_url = expand_env_in_str(api_url)?;
            }
        }
    }
    config.output.filename_pattern = expand_env_in_str(&config.output.filename_pattern)?;
    Ok(())
}

#[derive(Parser)]
#[command(name = "vesta-translate")]
#[command(about = "Translate SRT files using LLM APIs with tiered multi-provider failover", long_about = None)]
#[command(
    after_help = "Examples:\n  vesta-translate --input movie.srt --language it --config config.toml\n  vesta-translate --language-list\n  vesta-translate --input original.srt --check-missing translated.srt\n\nTranslation requires --input, --language, and a TOML config with at least one usable tier. --language-list is standalone; --check-missing needs --input but does not contact providers."
)]
struct Cli {
    /// Path to the SRT file to translate.
    #[arg(
        short,
        long,
        required_unless_present = "language_list",
        conflicts_with = "language_list"
    )]
    input: Option<PathBuf>,

    /// Target language (supported with examples: en, it, es, fr, de, pt, ru, ja, zh, ar).
    #[arg(short, long, conflicts_with_all = ["language_list", "check_missing"])]
    language: Option<String>,

    /// Show the supported languages without requiring --input or reading config.toml.
    #[arg(long, conflicts_with_all = ["check_missing", "language", "config", "output"])]
    language_list: bool,

    /// Check which subtitles are missing or have line count discrepancies in a translated file.
    #[arg(long, value_name = "TRANSLATED_FILE", conflicts_with_all = ["config", "output"])]
    check_missing: Option<PathBuf>,

    /// Path to config file (default: config.toml in current directory).
    #[arg(
        short,
        long,
        default_value = "config.toml",
        conflicts_with = "language_list"
    )]
    config: PathBuf,

    /// Output file (optional, uses filename_pattern from config if not specified).
    #[arg(short, long, conflicts_with_all = ["language_list", "check_missing"])]
    output: Option<PathBuf>,

    /// Emit JSON-Lines progress and completion events on stdout. Suppresses stderr progress and diagnostics.
    #[arg(long)]
    pub json: bool,
}

fn emit_json_result_err(cancelled: bool, error: &str) {
    println!(
        "{}",
        serde_json::json!({
            "event": "result",
            "ok": false,
            "cancelled": cancelled,
            "error": error,
        })
    );
}

async fn run_async(args: Vec<std::ffi::OsString>) -> ExitCode {
    match run_cli(args).await {
        Ok(code) => code,
        Err(error) => {
            eprintln!("vesta-translate: {error:#}");
            ExitCode::FAILURE
        }
    }
}

pub fn run_from(args: Vec<std::ffi::OsString>) -> ExitCode {
    match tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .build()
    {
        Ok(runtime) => runtime.block_on(run_async(args)),
        Err(error) => {
            eprintln!("Failed to start Tokio runtime: {error}");
            ExitCode::FAILURE
        }
    }
}

async fn run_cli(args: Vec<std::ffi::OsString>) -> Result<ExitCode> {
    // Load environment variables from .env if present.
    let _ = dotenvy::dotenv();

    let cli = Cli::parse_from(args);
    let json = cli.json;
    match run_inner(cli).await {
        Ok(code) => Ok(code),
        Err(error) if json => {
            emit_json_result_err(false, &format!("{error:#}"));
            Ok(ExitCode::FAILURE)
        }
        Err(error) => Err(error),
    }
}

async fn run_inner(cli: Cli) -> Result<ExitCode> {
    let json = cli.json;

    if cli.language_list {
        if json {
            println!(
                "{}",
                serde_json::json!({
                    "event": "result",
                    "ok": true,
                    "outcome": {
                        "languages": [
                            {"code": "en", "name": "English"},
                            {"code": "it", "name": "Italian"},
                            {"code": "es", "name": "Spanish"},
                            {"code": "fr", "name": "French"},
                            {"code": "de", "name": "German"},
                            {"code": "pt", "name": "Portuguese"},
                            {"code": "ru", "name": "Russian"},
                            {"code": "ja", "name": "Japanese"},
                            {"code": "zh", "name": "Chinese (Simplified)"},
                            {"code": "ar", "name": "Arabic"}
                        ]
                    }
                })
            );
        } else {
            print_language_list();
        }
        return Ok(ExitCode::SUCCESS);
    }

    if let Some(translated_file) = &cli.check_missing {
        let input = cli
            .input
            .as_ref()
            .ok_or_else(|| anyhow::anyhow!("--input is required with --check-missing"))?;
        return check_missing_subtitles(input, translated_file, json);
    }

    let input = cli
        .input
        .as_ref()
        .ok_or_else(|| anyhow::anyhow!("--input is required for translation"))?;

    let language = cli.language.as_ref()
        .ok_or_else(|| anyhow::anyhow!("Language is required. Use -l/--language <code> or see --language-list for available languages"))?;

    let config_content = std::fs::read_to_string(&cli.config)
        .map_err(|e| anyhow::anyhow!(
            "Failed to read config file '{}': {}\n\nPlease create a config.toml file or specify --config path.",
            cli.config.display(),
            e
        ))?;

    let mut config = parse_config(&config_content)?;
    expand_config_env_vars(&mut config)?;

    let tiers: Vec<Vec<TierEntry>> = config.tiers.into_iter().map(|t| t.entries).collect();
    let mut pool = vesta_translate::build_pool(&tiers).map_err(|e| anyhow::anyhow!(e))?;
    for tier in &mut pool {
        for entry in tier {
            entry.translator = entry.translator.clone().with_diagnostics(move |event| {
                if !json {
                    eprintln!(
                        "Provider HTTP {}: retry {}/{} in {} ms",
                        event.status, event.attempt, event.max_retries, event.retry_in_ms
                    );
                }
            });
        }
    }

    if !json {
        eprintln!("🔧 Configuration:");
        eprintln!("  📄 Config file: {}", cli.config.display());
        for (tier_idx, tier) in pool.iter().enumerate() {
            eprintln!("  🏷️  Tier {}:", tier_idx + 1);
            for entry in tier {
                eprintln!("     - {}", entry.label);
            }
        }
        eprintln!(
            "  📦 Batch size: {} subtitles per request",
            config.translation.batch_size
        );
        eprintln!();

        eprintln!("📖 Reading file: {}", input.display());
    }
    let original_subtitles = SrtParser::parse_file(input)?;
    if !json {
        eprintln!("✅ Found {} subtitles", original_subtitles.len());
    }

    let title_context = input
        .file_stem()
        .and_then(|s| s.to_str())
        .map(|s| s.replace(['_', '.'], " "));

    if !json && let Some(ref title) = title_context {
        eprintln!("🎬 Detected title: {}", title);
    }

    let output_path = cli.output.unwrap_or_else(|| {
        let parent = input.parent().unwrap_or_else(|| std::path::Path::new("."));

        let input_filename = input
            .file_stem()
            .and_then(|s| s.to_str())
            .unwrap_or("subtitles");

        let base_name = strip_language_suffix(input_filename);

        let filename = config
            .output
            .filename_pattern
            .replace("{input_name}", base_name)
            .replace("{language}", language);

        parent.join(filename)
    });

    vesta_parser::persistence::ensure_distinct_files(input, &output_path)?;

    if !json {
        eprintln!(" Translating to '{}'...", language);
        eprintln!();
    }

    let cli_progress_handler = move |progress: TranslationProgress| {
        if json {
            let pct = if progress.total_batches > 0 {
                ((progress.current_batch as f64 / progress.total_batches as f64) * 100.0)
                    .clamp(0.0, 100.0)
            } else {
                0.0
            };
            println!(
                "{}",
                serde_json::json!({
                    "event": "progress",
                    "stage": "translating",
                    "message": progress.message,
                    "percentage": pct,
                    "current_batch": progress.current_batch,
                    "total_batches": progress.total_batches,
                    "eta_seconds": progress.eta_seconds,
                })
            );
            return;
        }
        if let Some(eta) = progress.eta_seconds {
            let minutes = (eta / 60.0) as u32;
            let seconds = (eta % 60.0) as u32;
            eprintln!("  {} (ETA: {}m {}s)", progress.message, minutes, seconds);
        } else if !progress.message.is_empty() {
            eprintln!("  ℹ️  {}", progress.message);
        }
    };

    let cancel_token = CancellationToken::new();
    {
        let token = cancel_token.clone();
        tokio::spawn(async move {
            if tokio::signal::ctrl_c().await.is_ok() {
                if !json {
                    eprintln!("\nCancelling translation...");
                }
                token.cancel();
            }
        });
    }

    let translated_result = translate_subtitles_tiered_cancellable(
        pool,
        original_subtitles.clone(),
        language,
        config.translation.batch_size,
        config.translation.resume_overlap.unwrap_or(2),
        title_context.as_deref(),
        &output_path,
        cli_progress_handler,
        cancel_token.clone(),
    )
    .await;

    if cancel_token.is_cancelled() {
        if json {
            emit_json_result_err(true, "Translation cancelled");
        } else {
            eprintln!(
                "Translation cancelled. The latest completed batches remain available at {}.",
                output_path.display()
            );
        }
        return Ok(ExitCode::from(130));
    }
    let translated = translated_result?;

    if !json {
        eprintln!();
    }

    let missing_ids =
        vesta_translate::verify_translation_completeness(&original_subtitles, &translated);
    if missing_ids.is_empty() {
        if json {
            println!(
                "{}",
                serde_json::json!({
                    "event": "result",
                    "ok": true,
                    "outcome": {
                        "output": output_path.to_string_lossy(),
                        "total_subtitles": original_subtitles.len(),
                        "translated_subtitles": translated.len(),
                        "missing_ids": missing_ids,
                    }
                })
            );
        } else {
            eprintln!(
                "✅ All {} subtitles present with correct line counts!",
                original_subtitles.len()
            );
            eprintln!();
            eprintln!("💾 Translation complete: {}", output_path.display());
            eprintln!("✨ Done!");
        }
        Ok(ExitCode::SUCCESS)
    } else {
        if json {
            println!(
                "{}",
                serde_json::json!({
                    "event": "result",
                    "ok": false,
                    "cancelled": false,
                    "error": format!(
                        "{} subtitles still have issues after repair",
                        missing_ids.len()
                    ),
                    "outcome": {
                        "output": output_path.to_string_lossy(),
                        "total_subtitles": original_subtitles.len(),
                        "translated_subtitles": translated.len(),
                        "missing_ids": missing_ids,
                    }
                })
            );
        } else {
            eprintln!(
                "⚠️  {} subtitles still have issues after repair — you may need to review them manually.",
                missing_ids.len()
            );
            eprintln!("💾 Partial translation saved to: {}", output_path.display());
        }
        Ok(ExitCode::FAILURE)
    }
}

fn check_missing_subtitles(
    original_path: &PathBuf,
    translated_path: &PathBuf,
    json: bool,
) -> Result<ExitCode> {
    if !json {
        println!("🔍 Checking for missing subtitles and line count discrepancies...");
        println!();

        // Parse original file
        println!("📖 Reading original file: {}", original_path.display());
    }
    let original_subtitles = SrtParser::parse_file(original_path)?;
    if !json {
        println!(
            "✅ Found {} subtitles in original",
            original_subtitles.len()
        );
        println!();
    }

    // Check whether the translated file exists
    if !translated_path.exists() {
        if json {
            emit_json_result_err(
                false,
                &format!("Translation file not found: {}", translated_path.display()),
            );
        } else {
            println!(
                "❌ Translation file not found: {}",
                translated_path.display()
            );
            println!(
                "   All {} subtitles need to be translated.",
                original_subtitles.len()
            );
        }
        return Ok(ExitCode::FAILURE);
    }

    if !json {
        println!("📖 Reading translation file: {}", translated_path.display());
    }
    let translated_subtitles = SrtParser::parse_file(translated_path)?;
    if !json {
        println!(
            "✅ Found {} subtitles in translation",
            translated_subtitles.len()
        );
        println!();
    }

    // Check completeness
    let missing_ids = vesta_translate::verify_translation_completeness(
        &original_subtitles,
        &translated_subtitles,
    );

    // Check line count discrepancies
    let mut line_discrepancies = Vec::new();
    for (id, original_sub) in &original_subtitles {
        if let Some(translated_sub) = translated_subtitles.get(id) {
            let original_lines = original_sub.text.lines().count();
            let translated_lines = translated_sub.text.lines().count();

            if original_lines != translated_lines {
                line_discrepancies.push((*id, original_lines, translated_lines));
            }
        }
    }

    let has_issues = !missing_ids.is_empty() || !line_discrepancies.is_empty();

    if json {
        let discrepancies: Vec<serde_json::Value> = line_discrepancies
            .iter()
            .map(|(id, original_lines, translated_lines)| {
                serde_json::json!({
                    "id": id,
                    "original_lines": original_lines,
                    "translated_lines": translated_lines,
                })
            })
            .collect();
        if !has_issues {
            println!(
                "{}",
                serde_json::json!({
                    "event": "result",
                    "ok": true,
                    "outcome": {
                        "total_original": original_subtitles.len(),
                        "total_translated": translated_subtitles.len(),
                        "missing_ids": missing_ids,
                        "line_discrepancies": discrepancies,
                        "complete": true,
                    }
                })
            );
        } else {
            println!(
                "{}",
                serde_json::json!({
                    "event": "result",
                    "ok": false,
                    "cancelled": false,
                    "error": format!(
                        "Found {} missing subtitles and {} line count discrepancies",
                        missing_ids.len(),
                        line_discrepancies.len()
                    ),
                    "outcome": {
                        "total_original": original_subtitles.len(),
                        "total_translated": translated_subtitles.len(),
                        "missing_ids": missing_ids,
                        "line_discrepancies": discrepancies,
                        "complete": false,
                    }
                })
            );
        }
        return Ok(if has_issues {
            ExitCode::FAILURE
        } else {
            ExitCode::SUCCESS
        });
    }

    if !has_issues {
        println!("✅ Translation is complete and accurate!");
        println!(
            "   All {} subtitles are present with correct line counts.",
            original_subtitles.len()
        );
    } else {
        if !missing_ids.is_empty() {
            println!("⚠️  Found {} missing subtitles:", missing_ids.len());
            println!();

            // Group missing IDs into contiguous ranges for cleaner display
            let ranges = group_ids_into_ranges(&missing_ids);

            println!("Missing subtitle IDs:");
            for range in ranges {
                if range.0 == range.1 {
                    println!("  - {}", range.0);
                } else {
                    println!("  - {} to {}", range.0, range.1);
                }
            }
            println!();
        }

        if !line_discrepancies.is_empty() {
            println!(
                "⚠️  Found {} subtitles with line count discrepancies:",
                line_discrepancies.len()
            );
            println!();
            println!("Subtitle ID | Original Lines | Translated Lines");
            println!("------------|----------------|------------------");

            // Display up to 20 entries and summarize the rest
            let show_count = line_discrepancies.len().min(20);
            for (id, orig_lines, trans_lines) in &line_discrepancies[..show_count] {
                println!(
                    "     {:6} |         {:6} |           {:6}",
                    id, orig_lines, trans_lines
                );
            }

            if line_discrepancies.len() > 20 {
                println!("     ...and {} more", line_discrepancies.len() - 20);
            }
            println!();
            println!(
                "💡 These subtitles may have been incorrectly translated (missing or extra lines)."
            );
        }

        println!();
        println!("💡 Tip: Re-run the translation to fix these issues:");
        println!(
            "   vesta-translate -i {} -l <lang> -o {}",
            original_path.display(),
            translated_path.display()
        );
    }

    Ok(if has_issues {
        ExitCode::FAILURE
    } else {
        ExitCode::SUCCESS
    })
}

/// Groups a list of IDs into consecutive ranges for compact display.
fn group_ids_into_ranges(ids: &[u32]) -> Vec<(u32, u32)> {
    if ids.is_empty() {
        return Vec::new();
    }

    let mut sorted_ids = ids.to_vec();
    sorted_ids.sort_unstable();

    let mut ranges = Vec::new();
    let mut range_start = sorted_ids[0];
    let mut range_end = sorted_ids[0];

    for &id in &sorted_ids[1..] {
        if id == range_end + 1 {
            range_end = id;
        } else {
            ranges.push((range_start, range_end));
            range_start = id;
            range_end = id;
        }
    }
    ranges.push((range_start, range_end));

    ranges
}

fn print_language_list() {
    println!("🌍 Supported languages with optimized few-shot examples:");
    println!();
    println!("  Code    | Language");
    println!("  --------|------------------");
    println!("  en      | English");
    println!("  it      | Italian");
    println!("  es      | Spanish");
    println!("  fr      | French");
    println!("  de      | German");
    println!("  pt      | Portuguese");
    println!("  ru      | Russian");
    println!("  ja      | Japanese");
    println!("  zh      | Chinese (Simplified)");
    println!("  ar      | Arabic");
    println!();
    println!("Note: Other language codes may work but won't have optimized examples.");
    println!("Usage: vesta-translate -i file.srt -l <code>");
}

pub(crate) fn strip_language_suffix(input_filename: &str) -> &str {
    if let Some(last_dot_idx) = input_filename.rfind('.') {
        let potential_lang = &input_filename[last_dot_idx + 1..];
        if (2..=3).contains(&potential_lang.len())
            && potential_lang.chars().all(|c| c.is_ascii_lowercase())
        {
            return &input_filename[..last_dot_idx];
        }
    }
    input_filename
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn output_filename_pattern_defaults_with_or_without_output_table() {
        let missing = parse_config("[translation]\nbatch_size = 1\n").unwrap();
        let empty = parse_config("[translation]\nbatch_size = 1\n[output]\n").unwrap();
        assert_eq!(
            missing.output.filename_pattern,
            "{input_name}.{language}.srt"
        );
        assert_eq!(empty.output.filename_pattern, "{input_name}.{language}.srt");
    }

    #[test]
    fn invalid_configuration_does_not_print_credential_bearing_source() {
        let error = parse_config("[translation]\nbatch_size = \"private-key\"\n").unwrap_err();
        assert!(!format!("{error:#}").contains("private-key"));
        assert!(error.to_string().contains("config.toml"));
    }

    #[test]
    fn strip_language_suffix_strips_two_and_three_letter_codes() {
        assert_eq!(strip_language_suffix("movie.en"), "movie");
        assert_eq!(strip_language_suffix("movie.eng"), "movie");
        assert_eq!(strip_language_suffix("movie.it"), "movie");
        assert_eq!(strip_language_suffix("movie.ita"), "movie");
        assert_eq!(
            strip_language_suffix("show.s01e01.720p.eng"),
            "show.s01e01.720p"
        );
        // Non-matching suffixes are preserved
        assert_eq!(strip_language_suffix("movie.720p"), "movie.720p");
        assert_eq!(strip_language_suffix("movie.EN"), "movie.EN");
        assert_eq!(strip_language_suffix("movie"), "movie");
        assert_eq!(strip_language_suffix("movie.toolong"), "movie.toolong");
        assert_eq!(strip_language_suffix("movie.a"), "movie.a");
    }

    #[test]
    fn env_var_expansion_is_post_parse_and_resists_toml_injection() {
        let secret = "sk\"\n[[tiers.entries]]\nprovider = \"evil";
        let key_name = "VESTA_TEST_TRANSLATE_SECRET";
        // Safe single-threaded test key scoped uniquely by name.
        unsafe {
            std::env::set_var(key_name, secret);
        }
        let toml_src = format!(
            "[translation]\nbatch_size = 5\n\n[[tiers]]\n[[tiers.entries]]\nprovider = \"openai\"\nmodel = \"gpt-4o-mini\"\napi_key = \"${{{key_name}}}\"\n"
        );
        let mut config = parse_config(&toml_src).unwrap();
        expand_config_env_vars(&mut config).unwrap();
        unsafe {
            std::env::remove_var(key_name);
        }
        assert_eq!(config.tiers.len(), 1);
        assert_eq!(config.tiers[0].entries.len(), 1);
        assert_eq!(config.tiers[0].entries[0].api_key.as_deref(), Some(secret));
    }
}
