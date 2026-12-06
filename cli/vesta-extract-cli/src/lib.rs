//! # vesta-extract CLI
//!
//! Command-line interface for extracting data and embedded tracks from SRT and media files.
//! Parses CLI arguments and delegates processing to the `vesta-extract` library.

use anyhow::{Context, Result};
use clap::Parser;
use std::path::PathBuf;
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
}

pub fn run_from(args: Vec<std::ffi::OsString>) -> Result<()> {
    let runtime = tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .build()
        .context("Failed to start Tokio runtime")?;
    runtime.block_on(run_async(args))
}

async fn run_async(args: Vec<std::ffi::OsString>) -> Result<()> {
    let cli = Cli::parse_from(args);
    tokio::select! {
        biased;
        res = run_inner(cli) => res,
        sig = tokio::signal::ctrl_c() => {
            if sig.is_ok() {
                eprintln!("\nvesta-extract cancelled.");
            }
            anyhow::bail!("Cancelled by user")
        }
    }
}

async fn run_inner(cli: Cli) -> Result<()> {
    if let Some(output) = &cli.output {
        vesta_parser::persistence::ensure_distinct_files(&cli.input, output)?;
    }

    if cli.list_tracks {
        let tracks =
            vesta_extract::embedded::list_embedded_subtitles(&cli.ffprobe, &cli.input).await?;
        let output = serde_json::to_string_pretty(&tracks)?;
        if let Some(path) = cli.output {
            vesta_parser::persistence::atomic_write(&path, output.as_bytes())
                .with_context(|| format!("Failed to write output {}", path.display()))?;
        } else {
            println!("{output}");
        }
        return Ok(());
    }
    if let Some(index) = cli.track {
        let Some(output) = cli.output.as_deref() else {
            anyhow::bail!("--track requires --output");
        };
        vesta_extract::embedded::extract_embedded_subtitle(
            &cli.ffmpeg,
            &cli.ffprobe,
            &cli.input,
            index,
            output,
        )
        .await?;
        return Ok(());
    }

    // Parse the SRT file
    eprintln!("Reading file: {}", cli.input.display());
    let subtitles = SrtParser::parse_file(&cli.input)
        .with_context(|| format!("Failed to read subtitles {}", cli.input.display()))?;
    eprintln!("Found {} subtitles", subtitles.len());

    // Generate output based on format
    let output = if cli.format.eq_ignore_ascii_case("stats") {
        // Special case: statistics
        let stats = calculate_stats(&subtitles);
        format!(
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
        )
    } else {
        // Use library for standard formats
        let format = OutputFormat::parse(&cli.format).context("Unsupported output format")?;
        extract(&subtitles, format)?
    };

    // Save or print
    if let Some(output_path) = cli.output {
        vesta_parser::persistence::atomic_write(&output_path, output.as_bytes())
            .with_context(|| format!("Failed to write output {}", output_path.display()))?;
        eprintln!("Output saved to: {}", output_path.display());
    } else {
        println!("{output}");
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
        };
        let err = run_inner(cli).await.unwrap_err();
        assert!(err.to_string().contains("--track requires --output"));
    }
}
