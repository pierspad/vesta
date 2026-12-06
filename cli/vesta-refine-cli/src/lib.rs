//! # vesta-refine CLI
//!
//! Headless command-line front-end for [`vesta_refine`] and
//! [`vesta_ankiconnect`]: inspects and edits TSV/APKG flashcard decks,
//! enriches card notes via tiered LLM prompts, and interacts with AnkiConnect.

use anyhow::{Context, Result, ensure};
use clap::{Args, Parser, Subcommand};
use serde::Deserialize;
use std::{
    path::{Path, PathBuf},
    process::ExitCode,
    sync::{
        Arc, Mutex,
        atomic::{AtomicUsize, Ordering},
    },
};
use tokio_util::sync::CancellationToken;
use vesta_refine::{
    RefineEvent, RefineRunConfig, RefineUpdate, load_cards, refine_cards_tiered, save_cards,
};
use vesta_translate::{TierEntry, build_pool, provider_allows_missing_key};

#[derive(Parser)]
#[command(
    name = "vesta-refine",
    about = "Inspect and annotate TSV/APKG decks",
    version
)]
struct Cli {
    #[command(subcommand)]
    command: Command,
}

#[derive(Subcommand)]
enum Command {
    /// Print card fields as JSON without contacting any provider.
    #[command(
        after_help = "Examples:\n  vesta-refine inspect --input deck.apkg > cards.json\n  vesta-refine inspect --input deck.tsv --query verb --offset 0 --limit 25\n\nInput must be a TSV or APKG deck."
    )]
    Inspect {
        /// TSV or APKG deck to read.
        #[arg(short, long)]
        input: PathBuf,
        /// Optional case-insensitive substring filter matched against id, expression, meaning, and notes.
        #[arg(long)]
        query: Option<String>,
        /// Zero-based card offset after filtering.
        #[arg(long, default_value_t = 0)]
        offset: usize,
        /// Maximum number of cards to emit after filtering and offset.
        #[arg(long)]
        limit: Option<usize>,
    },
    /// Update a single card's notes field directly without contacting an LLM provider.
    #[command(
        after_help = "Example:\n  vesta-refine edit --input deck.apkg --output deck.edited.apkg --id 42 --notes \"Grammar explanation\"\n\nSupported conversions are TSV to TSV, APKG to TSV, and APKG to APKG. Output must be distinct from input."
    )]
    Edit {
        /// Source TSV or APKG deck.
        #[arg(short, long)]
        input: PathBuf,
        /// Destination TSV or APKG path (must be distinct from --input).
        #[arg(short, long)]
        output: PathBuf,
        /// Card ID to update (as reported by `inspect`).
        #[arg(long)]
        id: String,
        /// New notes content for the selected card.
        #[arg(long)]
        notes: String,
    },
    /// Annotate notes using the shared tiered engine.
    #[command(long_about = r#"Annotate notes using the shared tiered engine.

The JSON config must contain a non-empty `prompt` and `tiers` as arrays of
provider entries. `batch_mode` defaults to false and `batch_size` defaults to 8.
Each entry needs `provider` and `model`; hosted providers also need `api_key`.
For example:
{"prompt":"Explain this phrase","tiers":[[{"provider":"openai","model":"gpt-4o-mini","api_key":"YOUR_API_KEY"}]]}

Supported output conversions are TSV to TSV, APKG to TSV, and APKG to APKG."#)]
    Enrich {
        /// TSV or APKG deck to annotate.
        #[arg(short, long)]
        input: PathBuf,
        /// Destination deck path (allowed conversions are listed above).
        #[arg(short, long)]
        output: PathBuf,
        /// JSON file with non-empty prompt and tier arrays; batch_mode defaults false, batch_size defaults 8.
        #[arg(short, long)]
        config: PathBuf,
        /// Publish successful annotations even if some cards fail; still exits 1.
        #[arg(long)]
        allow_partial: bool,
        /// Emit JSON-Lines progress and completion events on stdout. Suppresses stderr progress and diagnostics.
        #[arg(long)]
        json: bool,
    },
    /// Interact with a running Anki instance via the AnkiConnect HTTP API.
    #[command(
        after_help = "Examples:\n  vesta-refine ankiconnect ping\n  vesta-refine ankiconnect decks\n  vesta-refine ankiconnect import --apkg deck.apkg"
    )]
    Ankiconnect(AnkiConnectArgs),
}

#[derive(Args)]
struct AnkiConnectArgs {
    /// AnkiConnect endpoint URL.
    #[arg(long, default_value = vesta_ankiconnect::DEFAULT_URL)]
    url: String,
    #[command(subcommand)]
    action: AnkiAction,
}

#[derive(Subcommand)]
enum AnkiAction {
    /// Check AnkiConnect availability and print its API version.
    Ping,
    /// List deck names available in Anki.
    Decks,
    /// Import a local .apkg file into Anki via AnkiConnect.
    Import {
        /// Path to the .apkg file to import.
        #[arg(long)]
        apkg: PathBuf,
    },
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Config {
    tiers: Vec<Vec<TierEntry>>,
    prompt: String,
    #[serde(default)]
    batch_mode: bool,
    #[serde(default = "default_batch_size")]
    batch_size: usize,
}
fn default_batch_size() -> usize {
    8
}

fn path_text(path: &Path) -> Result<&str> {
    path.to_str()
        .context("The card engine requires a UTF-8 file path")
}

fn validate_output(input: &Path, output: &Path) -> Result<()> {
    let extension = |path: &Path| {
        path.extension()
            .and_then(|value| value.to_str())
            .unwrap_or("")
            .to_ascii_lowercase()
    };
    ensure!(
        matches!(
            (extension(input).as_str(), extension(output).as_str()),
            ("tsv", "tsv") | ("apkg", "tsv") | ("apkg", "apkg")
        ),
        "Supported conversions: TSV to TSV, APKG to TSV or APKG to APKG"
    );
    let parent = output
        .parent()
        .filter(|path| !path.as_os_str().is_empty())
        .unwrap_or(Path::new("."));
    ensure!(
        parent.is_dir(),
        "Output directory does not exist: {}",
        parent.display()
    );
    ensure!(
        !output.is_dir(),
        "Output is a directory: {}",
        output.display()
    );
    Ok(())
}

fn ensure_distinct_files(input: &Path, output: &Path) -> Result<()> {
    let input_canon = std::fs::canonicalize(input)
        .with_context(|| format!("Cannot inspect input file: {}", input.display()))?;
    match std::fs::symlink_metadata(output) {
        Ok(_) => {
            let output_canon = std::fs::canonicalize(output)
                .with_context(|| format!("Cannot inspect output file: {}", output.display()))?;
            ensure!(
                input_canon != output_canon,
                "Input and output refer to the same file; choose a separate output path"
            );
        }
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
        Err(error) => return Err(error).context("Cannot inspect output file"),
    }
    Ok(())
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

async fn run(args: Vec<std::ffi::OsString>) -> Result<u8> {
    match Cli::parse_from(args).command {
        Command::Inspect {
            input,
            query,
            offset,
            limit,
        } => {
            let cards = load_cards(path_text(&input)?)
                .map_err(anyhow::Error::msg)
                .with_context(|| format!("Failed to load {}", input.display()))?;
            let needle = query
                .as_deref()
                .map(str::trim)
                .filter(|value| !value.is_empty())
                .map(str::to_lowercase);
            let iter = cards
                .into_iter()
                .filter(|card| {
                    needle.as_ref().is_none_or(|q| {
                        card.id.to_lowercase().contains(q)
                            || card.expression.to_lowercase().contains(q)
                            || card.meaning.to_lowercase().contains(q)
                            || card.notes.to_lowercase().contains(q)
                    })
                })
                .skip(offset);
            let filtered: Vec<_> = match limit {
                Some(limit) => iter.take(limit).collect(),
                None => iter.collect(),
            };
            println!("{}", serde_json::to_string_pretty(&filtered)?);
            Ok(0)
        }
        Command::Edit {
            input,
            output,
            id,
            notes,
        } => {
            validate_output(&input, &output)?;
            ensure_distinct_files(&input, &output)?;
            let input_text = path_text(&input)?;
            let output_text = path_text(&output)?;
            let cards = load_cards(input_text)
                .map_err(anyhow::Error::msg)
                .with_context(|| format!("Failed to load {}", input.display()))?;
            let Some(mut card) = cards.into_iter().find(|card| card.id == id) else {
                anyhow::bail!("Card ID '{id}' not found in {}", input.display());
            };
            card.notes = notes;
            save_cards(
                input_text,
                output_text,
                vec![RefineUpdate {
                    id: card.id.clone(),
                    notes: card.notes,
                }],
            )
            .map_err(anyhow::Error::msg)
            .with_context(|| format!("Failed to save {}", output.display()))?;
            println!(
                "{}",
                serde_json::json!({ "ok": true, "id": card.id, "output": output_text })
            );
            Ok(0)
        }
        Command::Enrich {
            input,
            output,
            config,
            allow_partial,
            json,
        } => match run_enrich(&input, &output, &config, allow_partial, json).await {
            Ok(code) => Ok(code),
            Err(error) if json => {
                println!(
                    "{}",
                    serde_json::json!({
                        "event": "result",
                        "ok": false,
                        "cancelled": false,
                        "error": format!("{error:#}"),
                    })
                );
                Ok(1)
            }
            Err(error) => Err(error),
        },
        Command::Ankiconnect(args) => {
            let url = args.url.trim();
            ensure!(!url.is_empty(), "AnkiConnect URL must not be empty");
            match args.action {
                AnkiAction::Ping => {
                    let version = vesta_ankiconnect::ping(url)
                        .await
                        .map_err(anyhow::Error::msg)?;
                    println!("{}", serde_json::json!({ "ok": true, "version": version }));
                }
                AnkiAction::Decks => {
                    let decks = vesta_ankiconnect::deck_names(url)
                        .await
                        .map_err(anyhow::Error::msg)?;
                    println!("{}", serde_json::to_string_pretty(&decks)?);
                }
                AnkiAction::Import { apkg } => {
                    ensure!(apkg.is_file(), "APKG file not found: {}", apkg.display());
                    let canonical = std::fs::canonicalize(&apkg)
                        .with_context(|| format!("Failed to resolve {}", apkg.display()))?;
                    let canonical_str = path_text(&canonical)?;
                    vesta_ankiconnect::import_package(url, canonical_str)
                        .await
                        .map_err(anyhow::Error::msg)?;
                    println!(
                        "{}",
                        serde_json::json!({ "ok": true, "apkg": canonical_str })
                    );
                }
            }
            Ok(0)
        }
    }
}

async fn run_enrich(
    input: &Path,
    output: &Path,
    config_path: &Path,
    allow_partial: bool,
    json: bool,
) -> Result<u8> {
    validate_output(input, output)?;
    let input_text = path_text(input)?;
    let output_text = path_text(output)?;
    let cards = load_cards(input_text)
        .map_err(anyhow::Error::msg)
        .with_context(|| format!("Failed to load {}", input.display()))?;
    ensure!(!cards.is_empty(), "The input contains no annotatable cards");
    let total_cards = cards.len();
    let bytes = std::fs::read(config_path)
        .with_context(|| format!("Failed to read configuration {}", config_path.display()))?;
    let config: Config = serde_json::from_slice(&bytes).map_err(|error| {
        anyhow::anyhow!(
            "Invalid refinement configuration at line {}, column {}",
            error.line(),
            error.column()
        )
    })?;
    ensure!(
        !config.prompt.trim().is_empty(),
        "The annotation prompt must not be empty"
    );
    ensure!(config.batch_size > 0, "batch_size must be positive");
    for entry in config.tiers.iter().flatten() {
        ensure!(
            matches!(
                entry.provider.to_ascii_lowercase().as_str(),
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
            ),
            "Unsupported provider in refinement configuration"
        );
        ensure!(
            !entry.model.trim().is_empty(),
            "Every endpoint must specify a model"
        );
        ensure!(
            provider_allows_missing_key(&entry.provider)
                || entry
                    .api_key
                    .as_deref()
                    .is_some_and(|key| !key.trim().is_empty()),
            "A hosted endpoint is missing its API key"
        );
    }
    let mut pool = build_pool(&config.tiers).map_err(anyhow::Error::msg)?;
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
    let updates = Arc::new(Mutex::new(Vec::<RefineUpdate>::new()));
    let pending_updates = updates.clone();
    let last_done = Arc::new(AtomicUsize::new(0));
    let done_counter = last_done.clone();
    let token = CancellationToken::new();
    let refinement = refine_cards_tiered(
        cards,
        RefineRunConfig {
            prompt: config.prompt,
            batch_mode: config.batch_mode,
            batch_size: config.batch_size,
        },
        pool,
        move |event| match event {
            RefineEvent::CardDone {
                id,
                notes,
                done,
                total,
            } => {
                pending_updates
                    .lock()
                    .unwrap_or_else(|e| e.into_inner())
                    .push(RefineUpdate {
                        id: id.clone(),
                        notes,
                    });
                if json {
                    done_counter.store(done, Ordering::Relaxed);
                    let pct = if total > 0 {
                        ((done as f64 / total as f64) * 100.0).clamp(0.0, 100.0)
                    } else {
                        0.0
                    };
                    println!(
                        "{}",
                        serde_json::json!({
                            "event": "progress",
                            "stage": "card_done",
                            "message": format!("Annotated {done}/{total}"),
                            "percentage": pct,
                            "id": id,
                            "done": done,
                            "total": total,
                        })
                    );
                } else {
                    eprintln!("Annotated {done}/{total}");
                }
            }
            RefineEvent::CardFailed { id, error } => {
                if json {
                    let done = done_counter.load(Ordering::Relaxed);
                    let pct = if total_cards > 0 {
                        ((done as f64 / total_cards as f64) * 100.0).clamp(0.0, 100.0)
                    } else {
                        0.0
                    };
                    println!(
                        "{}",
                        serde_json::json!({
                            "event": "progress",
                            "stage": "card_failed",
                            "message": format!("Annotation failed for card {id}: {error}"),
                            "percentage": pct,
                            "id": id,
                            "error": error,
                        })
                    );
                } else {
                    eprintln!("Annotation failed for card {id}: {error}");
                }
            }
            RefineEvent::Info { message } => {
                if json {
                    let done = done_counter.load(Ordering::Relaxed);
                    let pct = if total_cards > 0 {
                        ((done as f64 / total_cards as f64) * 100.0).clamp(0.0, 100.0)
                    } else {
                        0.0
                    };
                    println!(
                        "{}",
                        serde_json::json!({
                            "event": "progress",
                            "stage": "info",
                            "message": message,
                            "percentage": pct,
                        })
                    );
                }
            }
        },
        token.clone(),
    );
    tokio::pin!(refinement);
    let result = tokio::select! {
        biased;
        signal = tokio::signal::ctrl_c() => {
            token.cancel();
            let result = refinement.await;
            signal.context("Cannot listen for Ctrl+C")?;
            if !json {
                eprintln!("Refinement cancelled");
            }
            result
        }
        result = &mut refinement => result,
    };
    let summary = result.map_err(anyhow::Error::msg)?;
    let complete = summary.failed == 0 && summary.remaining == 0 && !summary.pool_exhausted;
    let cancelled = summary.cancelled || token.is_cancelled();
    let publish = !cancelled && summary.done > 0 && (complete || allow_partial);
    if publish {
        let updates = std::mem::take(
            &mut *updates
                .lock()
                .map_err(|_| anyhow::anyhow!("Annotation update lock poisoned"))?,
        );
        save_cards(input_text, output_text, updates)
            .map_err(anyhow::Error::msg)
            .with_context(|| format!("Failed to save {}", output.display()))?;
        if !json {
            eprintln!("Saved annotations to {}", output.display());
        }
    }
    if !complete && !cancelled && !json {
        eprintln!(
            "Refinement incomplete: {} failed, {} remaining, pool exhausted: {}; output saved: {publish}",
            summary.failed, summary.remaining, summary.pool_exhausted
        );
    }
    if json {
        let outcome = serde_json::json!({
            "summary": summary,
            "output": publish.then_some(output_text),
        });
        if cancelled {
            println!(
                "{}",
                serde_json::json!({
                    "event": "result",
                    "ok": false,
                    "cancelled": true,
                    "error": "Refinement cancelled",
                    "outcome": outcome,
                })
            );
        } else if complete {
            println!(
                "{}",
                serde_json::json!({
                    "event": "result",
                    "ok": true,
                    "outcome": outcome,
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
                        "Refinement incomplete: {} failed, {} remaining, pool exhausted: {}",
                        summary.failed, summary.remaining, summary.pool_exhausted
                    ),
                    "outcome": outcome,
                })
            );
        }
    } else {
        println!(
            "{}",
            serde_json::json!({"summary": summary, "output": publish.then_some(output_text)})
        );
    }
    Ok(if cancelled {
        130
    } else if complete {
        0
    } else {
        1
    })
}

async fn run_async(args: Vec<std::ffi::OsString>) -> ExitCode {
    match run(args).await {
        Ok(code) => ExitCode::from(code),
        Err(error) => {
            eprintln!("vesta-refine: {error:#}");
            ExitCode::FAILURE
        }
    }
}
