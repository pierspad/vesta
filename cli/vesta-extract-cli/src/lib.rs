//! # vesta-extract CLI
//!
//! Command-line interface for extracting data and embedded tracks from SRT and media files.
//! Parses CLI arguments and delegates processing to the `vesta-extract` library.

use anyhow::{Context, Result};
use clap::Parser;
use std::io::Write;
use std::path::PathBuf;
use std::process::ExitCode;
use vesta_extract::{OutputFormat, calculate_stats, extract};
use vesta_parser::SrtParser;

#[derive(Parser)]
#[command(name = "vesta-extract")]
#[command(
    about = "Inspect SRT files and list or extract embedded subtitle tracks from media containers",
    long_about = None
)]
#[command(
    after_help = "Examples:\n  vesta-extract -i subtitles.srt --format summary\n  vesta-extract -i movie.mkv --list-tracks\n  vesta-extract -i movie.mkv --track 2 -o subtitles.srt\n\nEmbedded-track listing and extraction require ffprobe; extraction also requires ffmpeg. --track requires --output and cannot be combined with --list-tracks. --format applies only to SRT input. Output must be a different file from input."
)]
struct Cli {
    /// SRT file to read, or media container when using --list-tracks/--track.
    #[arg(short, long)]
    input: PathBuf,

    /// List embedded subtitle tracks in a media container as JSON.
    #[arg(long, conflicts_with = "track")]
    list_tracks: bool,

    /// Extract the embedded subtitle stream with this absolute index (requires --output).
    #[arg(long, requires = "output")]
    track: Option<u32>,

    /// FFmpeg executable for embedded subtitle extraction.
    #[arg(long, default_value = "ffmpeg")]
    ffmpeg: String,

    /// ffprobe executable for embedded subtitle discovery.
    #[arg(long, default_value = "ffprobe")]
    ffprobe: String,

    /// Output format: json, debug, summary, stats.
    #[arg(short, long, default_value = "debug", value_parser = ["json", "debug", "summary", "stats"], ignore_case = true, conflicts_with_all = ["list_tracks", "track"])]
    format: String,

    /// Output file (optional, otherwise prints to stdout).
    #[arg(short, long)]
    output: Option<PathBuf>,

    /// Emit JSON-Lines progress and completion events on stdout. Suppresses stderr status messages.
    #[arg(long)]
    pub json: bool,
}

enum ExtractOutcome {
    Ok,
    Err(anyhow::Error),
    Cancelled,
}

pub fn run_from(args: Vec<std::ffi::OsString>) -> ExitCode {
    let runtime = match tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .build()
    {
        Ok(runtime) => runtime,
        Err(error) => {
            eprintln!("Failed to start Tokio runtime: {error}");
            return ExitCode::FAILURE;
        }
    };
    let (json, outcome) = runtime.block_on(run_async(args));
    drop(runtime);
    match outcome {
        ExtractOutcome::Ok => ExitCode::SUCCESS,
        ExtractOutcome::Cancelled => {
            if json {
                println!(
                    "{}",
                    serde_json::json!({
                        "event": "result",
                        "ok": false,
                        "cancelled": true,
                        "error": "Cancelled by user",
                    })
                );
                let _ = std::io::stdout().flush();
            } else {
                eprintln!("vesta-extract: Cancelled by user");
            }
            ExitCode::from(130)
        }
        ExtractOutcome::Err(error) => {
            if json {
                println!(
                    "{}",
                    serde_json::json!({
                        "event": "result",
                        "ok": false,
                        "cancelled": false,
                        "error": format!("{error:#}"),
                    })
                );
                let _ = std::io::stdout().flush();
            } else {
                eprintln!("vesta-extract: {error:#}");
            }
            ExitCode::FAILURE
        }
    }
}

async fn run_async(args: Vec<std::ffi::OsString>) -> (bool, ExtractOutcome) {
    let cli = Cli::parse_from(args);
    let json = cli.json;
    let outcome = tokio::select! {
        biased;
        res = run_inner(cli) => match res {
            Ok(()) => ExtractOutcome::Ok,
            Err(error) => ExtractOutcome::Err(error),
        },
        sig = tokio::signal::ctrl_c() => {
            if !json && sig.is_ok() {
                eprintln!("\nvesta-extract cancelled.");
            }
            ExtractOutcome::Cancelled
        }
    };
    (json, outcome)
}

async fn run_inner(cli: Cli) -> Result<()> {
    if let Some(output) = &cli.output {
        vesta_parser::persistence::ensure_distinct_files(&cli.input, output)?;
    }

    if cli.list_tracks {
        if cli.json {
            println!(
                "{}",
                serde_json::json!({
                    "event": "progress",
                    "stage": "probing",
                    "message": format!("Listing subtitle tracks in {}", cli.input.display()),
                    "percentage": 0.0,
                })
            );
        }
        let tracks =
            vesta_extract::embedded::list_embedded_subtitles(&cli.ffprobe, &cli.input).await?;
        let output = serde_json::to_string_pretty(&tracks)?;
        let output_path_str = cli
            .output
            .as_ref()
            .map(|p| p.to_string_lossy().into_owned());
        if let Some(path) = cli.output {
            vesta_parser::persistence::atomic_write(&path, output.as_bytes())
                .with_context(|| format!("Failed to write output {}", path.display()))?;
        } else if !cli.json {
            println!("{output}");
        }
        if cli.json {
            println!(
                "{}",
                serde_json::json!({
                    "event": "result",
                    "ok": true,
                    "outcome": {
                        "tracks": tracks,
                        "output": output_path_str,
                    }
                })
            );
        }
        return Ok(());
    }
    if let Some(index) = cli.track {
        let Some(output) = cli.output.as_deref() else {
            anyhow::bail!("--track requires --output");
        };
        if cli.json {
            println!(
                "{}",
                serde_json::json!({
                    "event": "progress",
                    "stage": "extracting",
                    "message": format!(
                        "Extracting subtitle track {index} from {}",
                        cli.input.display()
                    ),
                    "percentage": 0.0,
                    "track": index,
                })
            );
        }
        vesta_extract::embedded::extract_embedded_subtitle(
            &cli.ffmpeg,
            &cli.ffprobe,
            &cli.input,
            index,
            output,
        )
        .await?;
        if cli.json {
            println!(
                "{}",
                serde_json::json!({
                    "event": "result",
                    "ok": true,
                    "outcome": {
                        "track": index,
                        "output": output.to_string_lossy(),
                    }
                })
            );
        }
        return Ok(());
    }

    // Parse the SRT file
    if cli.json {
        println!(
            "{}",
            serde_json::json!({
                "event": "progress",
                "stage": "parsing",
                "message": format!("Reading {}", cli.input.display()),
                "percentage": 0.0,
            })
        );
    } else {
        eprintln!("Reading file: {}", cli.input.display());
    }
    let subtitles = SrtParser::parse_file(&cli.input)
        .with_context(|| format!("Failed to read subtitles {}", cli.input.display()))?;
    if cli.json {
        println!(
            "{}",
            serde_json::json!({
                "event": "progress",
                "stage": "formatting",
                "message": format!("Found {} subtitles", subtitles.len()),
                "percentage": 50.0,
                "subtitle_count": subtitles.len(),
            })
        );
    } else {
        eprintln!("Found {} subtitles", subtitles.len());
    }

    // Generate output based on format
    let output_path_str = cli
        .output
        .as_ref()
        .map(|p| p.to_string_lossy().into_owned());
    if cli.format.eq_ignore_ascii_case("stats") {
        // Special case: statistics
        let stats = calculate_stats(&subtitles);
        let output = format!(
            "📊 Subtitle Statistics:\n\
            \n\
            Total subtitles: {}\n\
            Total duration: {:.2} seconds ({:.2} minutes)\n\
            Average duration: {:.2} seconds\n\
            \n\
            Text Statistics:\n\
            Shortest text: {} characters\n\
            Longest text: {} characters\n\
            Average text length: {:.2} characters\n",
            stats.total_count,
            stats.total_duration_seconds,
            stats.total_duration_seconds / 60.0,
            stats.average_duration_seconds,
            stats.shortest_text_length,
            stats.longest_text_length,
            stats.average_text_length
        );
        if let Some(output_path) = cli.output {
            vesta_parser::persistence::atomic_write(&output_path, output.as_bytes())
                .with_context(|| format!("Failed to write output {}", output_path.display()))?;
            if !cli.json {
                eprintln!("Output saved to: {}", output_path.display());
            }
        } else if !cli.json {
            println!("{output}");
        }
        if cli.json {
            println!(
                "{}",
                serde_json::json!({
                    "event": "result",
                    "ok": true,
                    "outcome": {
                        "format": "stats",
                        "subtitle_count": subtitles.len(),
                        "output": output_path_str,
                        "stats": {
                            "total_count": stats.total_count,
                            "total_duration_seconds": stats.total_duration_seconds,
                            "average_duration_seconds": stats.average_duration_seconds,
                            "shortest_text_length": stats.shortest_text_length,
                            "longest_text_length": stats.longest_text_length,
                            "average_text_length": stats.average_text_length,
                        }
                    }
                })
            );
        }
    } else {
        // Use library for standard formats
        let format = OutputFormat::parse(&cli.format).context("Unsupported output format")?;
        let output = extract(&subtitles, format)?;
        if let Some(output_path) = cli.output {
            vesta_parser::persistence::atomic_write(&output_path, output.as_bytes())
                .with_context(|| format!("Failed to write output {}", output_path.display()))?;
            if !cli.json {
                eprintln!("Output saved to: {}", output_path.display());
            }
        } else if !cli.json {
            println!("{output}");
        }
        if cli.json {
            let data = if output_path_str.is_none() {
                if format == OutputFormat::Json {
                    Some(serde_json::from_str::<serde_json::Value>(&output)?)
                } else {
                    Some(serde_json::Value::String(output))
                }
            } else {
                None
            };
            println!(
                "{}",
                serde_json::json!({
                    "event": "result",
                    "ok": true,
                    "outcome": {
                        "format": cli.format.to_ascii_lowercase(),
                        "subtitle_count": subtitles.len(),
                        "output": output_path_str,
                        "data": data,
                    }
                })
            );
        }
    }

    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn embedded_modes_require_unambiguous_arguments() {
        assert!(
            Cli::try_parse_from(["vesta-extract", "--input", "film.mkv", "--track", "2"]).is_err()
        );
        assert!(
            Cli::try_parse_from([
                "vesta-extract",
                "--input",
                "film.mkv",
                "--list-tracks",
                "--track",
                "2",
                "--output",
                "out.srt"
            ])
            .is_err()
        );
        let cli = Cli::try_parse_from([
            "vesta-extract",
            "--input",
            "film.mkv",
            "--track",
            "2",
            "--output",
            "out.srt",
        ])
        .unwrap();
        assert_eq!(cli.track, Some(2));
        assert_eq!(cli.ffmpeg, "ffmpeg");
        assert!(
            Cli::try_parse_from(["vesta-extract", "--input", "film.mkv", "--list-tracks"])
                .unwrap()
                .list_tracks
        );
    }

    #[tokio::test]
    async fn track_without_output_returns_error_instead_of_panicking() {
        let cli = Cli {
            input: PathBuf::from("film.mkv"),
            list_tracks: false,
            track: Some(0),
            ffmpeg: "ffmpeg".to_string(),
            ffprobe: "ffprobe".to_string(),
            format: "debug".to_string(),
            output: None,
            json: false,
        };
        let err = run_inner(cli).await.unwrap_err();
        assert!(err.to_string().contains("--track requires --output"));
    }
}
