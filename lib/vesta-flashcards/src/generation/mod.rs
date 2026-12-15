//! Coordinate subtitle processing, media execution, and export publication.
//! Staging remains owned until jobs finish or cancellation drains them.
mod execution;
mod publication;
use super::*;
use crate::export_apkg::generate_apkg;
use crate::export_tsv::{generate_tsv, sanitize_filename};
use crate::media::{
    AudioClip, MediaKind, extract_audio_clips, extract_video_clip, media_filename,
    optimize_video_source_with_encoder, video_clip_extension,
};
use execution::execute_media;
use publication::{ExportWorkspace, publish_export};
use std::{
    path::{Path, PathBuf},
    sync::Arc,
};
use tokio_util::sync::CancellationToken;

fn cancelled_result(
    message: &str,
    audio: usize,
    snapshots: usize,
    video: usize,
) -> FlashcardResult {
    FlashcardResult {
        success: false,
        message: message.to_string(),
        cards_generated: 0,
        audio_clips: audio,
        snapshots,
        video_clips: video,
        tsv_path: None,
        apkg_path: None,
        output_size_bytes: 0,
    }
}

/// Clamp the requested worker count into a safe range.
///
/// `None` defaults to ~3/4 of the logical cores and keeps one core free when
/// possible. An explicit request is honored up to the machine's logical core
/// count; `1` is allowed for apples-to-apples single-worker benchmarks.
fn resolve_worker_count(requested: Option<usize>) -> usize {
    let num_cores = std::thread::available_parallelism()
        .map(|n| n.get())
        .unwrap_or(4);
    resolve_worker_count_for(requested, num_cores)
}

fn resolve_worker_count_for(requested: Option<usize>, num_cores: usize) -> usize {
    let num_cores = num_cores.max(1);
    match requested {
        Some(user_cores) => user_cores.clamp(1, num_cores),
        None => (num_cores * 3)
            .div_ceil(4)
            .clamp(1, num_cores.saturating_sub(1).max(1)),
    }
}

// ─── Generation ──────────────────────────────────────────────────────────────

/// Generate flashcards: run the subtitle pipeline, extract media in parallel via
/// ffmpeg, and write the chosen export (`tsv` or `apkg`).
///
/// * `tools` — the ffmpeg/ffprobe executables to invoke.
/// * `cancel` — cooperative cancellation; checked between stages and media batches.
/// * `progress` — called with [`FlashcardProgressEvent`]s as the run advances.
pub async fn generate(
    config: FlashcardConfig,
    tools: MediaTools,
    cancel: CancellationToken,
    progress: ProgressCallback<'_>,
) -> Result<FlashcardResult, String> {
    generate_with_filter(config, tools, cancel, progress, |rows| {
        std::future::ready(Ok(rows))
    })
    .await
}

/// Run an optional host filter once after matching and before any media work.
pub async fn generate_with_filter<F, Fut>(
    config: FlashcardConfig,
    tools: MediaTools,
    cancel: CancellationToken,
    progress: ProgressCallback<'_>,
    filter: F,
) -> Result<FlashcardResult, String>
where
    F: FnOnce(Vec<MatchedLine>) -> Fut,
    Fut: std::future::Future<Output = Result<Vec<MatchedLine>, String>>,
{
    emit(
        progress,
        "parsing",
        "flashcards.progress.parsing",
        0,
        100,
        0.0,
        HashMap::new(),
    );

    if cancel.is_cancelled() {
        return Ok(cancelled_result("Cancelled", 0, 0, 0));
    }

    emit(
        progress,
        "matching",
        "flashcards.progress.matching",
        5,
        100,
        5.0,
        HashMap::new(),
    );
    emit(
        progress,
        "filtering",
        "flashcards.progress.filtering",
        10,
        100,
        10.0,
        HashMap::new(),
    );

    let config_for_match = config.clone();
    let matched = tokio::task::spawn_blocking(move || build_matched_lines(&config_for_match))
        .await
        .map_err(|error| format!("Subtitle matching task failed: {error}"))??;

    let matched = tokio::select! {
        biased;
        _ = cancel.cancelled() => return Ok(cancelled_result("Cancelled",0,0,0)),
        result = filter(matched) => result?,
    };
    let total_active = matched.iter().filter(|m| m.active).count();
    if total_active == 0 {
        return Ok(FlashcardResult {
            success: false,
            message: "No active subtitle lines after filtering".to_string(),
            cards_generated: 0,
            audio_clips: 0,
            snapshots: 0,
            video_clips: 0,
            tsv_path: None,
            apkg_path: None,
            output_size_bytes: 0,
        });
    }

    let workspace = ExportWorkspace::new(&config).await?;

    let counts = match execute_media(
        &config,
        &tools,
        &cancel,
        progress,
        &matched,
        &workspace.media,
    )
    .await?
    {
        MediaOutcome::Completed(counts) => counts,
        MediaOutcome::Cancelled(counts) => {
            return Ok(cancelled_result(
                "Cancelled by user",
                counts.audio,
                counts.snapshots,
                counts.video,
            ));
        }
    };
    let MediaCounts {
        audio: audio_count,
        snapshots: snapshot_count,
        video: video_count,
    } = counts;

    let message = if config.export_format.as_deref() == Some("apkg") {
        "flashcards.progress.generatingApkg"
    } else {
        "flashcards.progress.generatingTsv"
    };
    emit(progress, "tsv", message, 90, 100, 90.0, HashMap::new());
    let published =
        tokio::task::spawn_blocking(move || publish_export(&config, &matched, workspace, &cancel))
            .await
            .map_err(|error| format!("Export worker failed: {error}"))??;
    let Some(published) = published else {
        return Ok(cancelled_result(
            "Cancelled by user",
            audio_count,
            snapshot_count,
            video_count,
        ));
    };
    emit(
        progress,
        "done",
        "flashcards.progress.complete",
        100,
        100,
        100.0,
        HashMap::new(),
    );

    Ok(FlashcardResult {
        success: true,
        message: format!(
            "Generated {} cards ({} audio, {} snapshots, {} video clips)",
            total_active, audio_count, snapshot_count, video_count
        ),
        cards_generated: total_active,
        audio_clips: audio_count,
        snapshots: snapshot_count,
        video_clips: video_count,
        tsv_path: published.tsv_path,
        apkg_path: published.apkg_path,
        output_size_bytes: published.size_bytes,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[cfg(unix)]
    #[tokio::test]
    async fn audio_batch_retries_failed_groups_and_preserves_automatic_track_selection() {
        use std::os::unix::fs::PermissionsExt;
        let dir = tempfile::tempdir().unwrap();
        let subs = dir.path().join("input.srt");
        std::fs::write(
            &subs,
            (0..5)
                .map(|i| {
                    format!(
                        "{}\n00:00:0{},000 --> 00:00:0{},000\nLine {i}\n\n",
                        i + 1,
                        i,
                        i + 1
                    )
                })
                .collect::<String>(),
        )
        .unwrap();
        let source = dir.path().join("input.mkv");
        std::fs::write(&source, b"stub").unwrap();
        let log = dir.path().join("calls");
        let ffmpeg = dir.path().join("ffmpeg");
        let ffprobe = dir.path().join("ffprobe");
        std::fs::write(
            &ffmpeg,
            format!(
                r#"#!/bin/sh
[ "$1" = "-version" ] && exit 0
count=0
for arg do
  [ "$arg" = "-i" ] && count=$((count+1))
  out="$arg"
done
echo "$count" >> '{}'
[ "$count" -gt 1 ] && exit 1
printf audio > "$out"
"#,
                log.display()
            ),
        )
        .unwrap();
        std::fs::set_permissions(&ffmpeg, std::fs::Permissions::from_mode(0o700)).unwrap();
        for (tracks, expected) in [
            ("audio", "4\n1\n1\n1\n1\n1\n"),
            ("audio\naudio", "1\n1\n1\n1\n1\n"),
        ] {
            std::fs::write(&ffprobe, format!("#!/bin/sh\necho '{tracks}'\n")).unwrap();
            std::fs::set_permissions(&ffprobe, std::fs::Permissions::from_mode(0o700)).unwrap();
            std::fs::write(&log, "").unwrap();
            let config = FlashcardConfig {
                target_subs_path: subs.to_string_lossy().into_owned(),
                output_dir: dir.path().to_string_lossy().into_owned(),
                audio_path: Some(source.to_string_lossy().into_owned()),
                audio_track_index: None,
                cpu_cores: Some(1),
                export_format: Some("tsv".into()),
                generate_audio: true,
                generate_snapshots: false,
                generate_video_clips: false,
                ..FlashcardConfig::default()
            };
            let result = generate(
                config,
                MediaTools::new(ffmpeg.to_string_lossy(), ffprobe.to_string_lossy()),
                CancellationToken::new(),
                &|_| {},
            )
            .await
            .unwrap();
            assert_eq!(result.audio_clips, 5);
            let mut calls: Vec<_> = std::fs::read_to_string(&log)
                .unwrap()
                .lines()
                .map(str::to_owned)
                .collect();
            calls.sort();
            let mut expected: Vec<_> = expected.lines().collect();
            expected.sort();
            assert_eq!(calls, expected);
        }
    }

    #[tokio::test]
    async fn cancellation_before_publication_leaves_existing_exports_intact() {
        let fixture = tempfile::tempdir().unwrap();
        let subtitle = fixture.path().join("input.srt");
        std::fs::write(
            &subtitle,
            "1\n00:00:00,000 --> 00:00:02,000\nSynthetic dialogue.\n",
        )
        .unwrap();

        for format in ["apkg", "tsv"] {
            let output = fixture.path().join(format);
            std::fs::create_dir(&output).unwrap();
            let existing = output.join(format!("Fixture.{format}"));
            std::fs::write(&existing, b"previous export").unwrap();
            let config = FlashcardConfig {
                target_subs_path: subtitle.to_string_lossy().into_owned(),
                output_dir: output.to_string_lossy().into_owned(),
                deck_name: "Fixture".into(),
                export_format: Some(format.into()),
                generate_audio: false,
                generate_snapshots: false,
                generate_video_clips: false,
                ..FlashcardConfig::default()
            };
            let cancel = CancellationToken::new();
            let result = generate(config, MediaTools::default(), cancel.clone(), &|event| {
                if event.stage == "tsv" {
                    cancel.cancel();
                }
            })
            .await
            .unwrap();

            assert_eq!(result.message, "Cancelled by user", "{format}");
            assert!(!result.success);
            assert!(result.apkg_path.is_none() && result.tsv_path.is_none());
            assert_eq!(std::fs::read(existing).unwrap(), b"previous export");
            assert_eq!(std::fs::read_dir(output).unwrap().count(), 1);
        }
    }

    #[test]
    fn defaults_reserve_one_core_but_explicit_counts_use_the_machine() {
        assert_eq!(resolve_worker_count_for(Some(99), 16), 16);
        assert_eq!(resolve_worker_count_for(None, 16), 12);
        assert_eq!(resolve_worker_count_for(None, 4), 3);
    }

    #[test]
    fn never_invents_workers_on_small_machines() {
        assert_eq!(resolve_worker_count_for(None, 1), 1);
        assert_eq!(resolve_worker_count_for(Some(8), 1), 1);
        assert_eq!(resolve_worker_count_for(None, 2), 1);
        assert_eq!(resolve_worker_count_for(Some(0), 2), 1);
    }
}

#[derive(Default)]
struct MediaCounts {
    audio: usize,
    snapshots: usize,
    video: usize,
}
enum MediaOutcome {
    Completed(MediaCounts),
    Cancelled(MediaCounts),
}
