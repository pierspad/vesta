//! # vesta-sync CLI
//!
//! Headless command-line front-end for [`vesta_sync::SyncEngine`]: retimes SRT
//! subtitle files using manual `SUBTITLE_ID:CORRECTED_MS` anchor points and
//! piecewise-linear interpolation.

use anyhow::{Context, Result, bail};
use clap::Parser;
use std::{collections::HashSet, path::PathBuf};
use vesta_sync::SyncEngine;

use std::process::ExitCode;

#[derive(Clone, Debug)]
struct Anchor {
    id: u32,
    corrected_ms: i64,
}

fn parse_anchor(value: &str) -> Result<Anchor, String> {
    let (id, time) = value
        .split_once(':')
        .ok_or_else(|| "Expected SUBTITLE_ID:CORRECTED_MS".to_string())?;
    let id = id
        .parse::<u32>()
        .map_err(|_| "Subtitle ID must be a positive integer")?;
    let corrected_ms = time
        .parse::<i64>()
        .map_err(|_| "Corrected time must be a non-negative integer in milliseconds")?;
    if id == 0 || corrected_ms < 0 {
        return Err("Subtitle ID must be positive and corrected time non-negative".into());
    }
    Ok(Anchor { id, corrected_ms })
}

#[derive(Parser)]
#[command(
    name = "vesta-sync",
    about = "Retime SRT subtitles with manual anchors",
    version,
    after_help = "Example:\n  vesta-sync -i input.srt -o synced.srt --anchor 12:14500 --anchor 80:93500\n\nRepeat --anchor SUBTITLE_ID:CORRECTED_MS at each measured timing point. IDs refer to source subtitle numbers; corrected times are non-negative milliseconds and must increase with source time."
)]
struct Cli {
    /// Source SRT file to retime.
    #[arg(short, long)]
    input: PathBuf,
    /// Destination path for the retimed SRT file.
    #[arg(short, long)]
    output: PathBuf,
    /// Subtitle ID and corrected start time in milliseconds; repeat for drift correction.
    #[arg(long = "anchor", required = true, value_parser = parse_anchor)]
    anchors: Vec<Anchor>,
    /// Emit JSON-Lines progress and completion events on stdout. Suppresses stderr messages.
    #[arg(long)]
    pub json: bool,
}

pub fn run_from(args: Vec<std::ffi::OsString>) -> ExitCode {
    let cli = match Cli::try_parse_from(args) {
        Ok(cli) => cli,
        Err(err) => {
            let _ = err.print();
            return ExitCode::from(err.exit_code() as u8);
        }
    };
    let is_json = cli.json;
    if let Err(error) = run(&cli) {
        if is_json {
            println!(
                "{}",
                serde_json::json!({
                    "event": "result",
                    "ok": false,
                    "cancelled": false,
                    "error": format!("{error:#}")
                })
            );
        } else {
            eprintln!("vesta-sync: {error:#}");
        }
        return ExitCode::FAILURE;
    }
    ExitCode::SUCCESS
}

fn run(cli: &Cli) -> Result<()> {
    let mut engine = SyncEngine::new(&cli.input)
        .with_context(|| format!("Failed to load subtitles {}", cli.input.display()))?;
    let mut seen = HashSet::new();
    // Validate every anchor before mutating the mapper or writing any output.
    let mut timed = Vec::with_capacity(cli.anchors.len());
    for anchor in &cli.anchors {
        if !seen.insert(anchor.id) {
            bail!("Duplicate anchor for subtitle {}", anchor.id);
        }
        let subtitle = engine.get_subtitle(anchor.id).with_context(|| {
            format!(
                "Subtitle {} not found in {}",
                anchor.id,
                cli.input.display()
            )
        })?;
        let original = i64::try_from(subtitle.start.total_milliseconds())
            .context("Subtitle timestamp exceeds supported range")?;
        timed.push((original, anchor));
    }
    timed.sort_by_key(|(original, _)| *original);
    for pair in timed.windows(2) {
        if pair[0].0 == pair[1].0 || pair[0].1.corrected_ms >= pair[1].1.corrected_ms {
            bail!("Anchors must have distinct original times and increasing corrected times");
        }
    }
    if cli.json {
        println!(
            "{}",
            serde_json::json!({
                "event": "progress",
                "stage": "sync",
                "message": format!(
                    "Applying {} anchor(s) to {} subtitles...",
                    timed.len(),
                    engine.total_subtitles()
                ),
                "percentage": 0.0
            })
        );
    }
    for (_, anchor) in timed {
        engine.add_anchor(anchor.id, anchor.corrected_ms, true)?;
    }
    engine.save_synced_file(&cli.output).with_context(|| {
        format!(
            "Failed to save synchronized subtitles {}",
            cli.output.display()
        )
    })?;
    if cli.json {
        println!(
            "{}",
            serde_json::json!({
                "event": "progress",
                "stage": "sync",
                "message": format!(
                    "Saved {} subtitles to {}",
                    engine.total_subtitles(),
                    cli.output.display()
                ),
                "percentage": 100.0
            })
        );
        println!(
            "{}",
            serde_json::json!({
                "event": "result",
                "ok": true,
                "outcome": {
                    "input": cli.input,
                    "output": cli.output,
                    "subtitle_count": engine.total_subtitles(),
                    "anchor_count": engine.anchor_count(),
                    "average_offset_ms": engine.get_average_offset(),
                    "anchors": engine.get_anchors(),
                }
            })
        );
    } else {
        eprintln!(
            "Saved {} subtitles to {}",
            engine.total_subtitles(),
            cli.output.display()
        );
    }
    Ok(())
}
