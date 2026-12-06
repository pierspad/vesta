use std::io::Read;
use std::path::Path;
use std::sync::Arc;

use serde::Serialize;
use tauri::{AppHandle, Emitter, State};

use vesta_transcribe::model::{WhisperModelInfo, list_models, uninstall_model};
use vesta_transcribe::pipeline::{self, PipelineCallbacks, TranscriptionConfig};

use crate::state::{AppTranscribeState, OperationGuard};

pub type TranscribeConfig = TranscriptionConfig;

#[derive(Debug, Clone, Serialize)]
pub struct TranscribeResult {
    pub success: bool,
    pub message: String,
    pub output_path: Option<String>,
    pub subtitle_count: usize,
    pub detected_language: Option<String>,
}

#[derive(Debug, Clone, Serialize)]
pub struct TranscribeProgressEvent {
    pub stage: String,
    pub message: String,
    pub percentage: f64,
}

#[derive(Debug, Clone, Serialize)]
pub struct TranscribeSegmentEvent {
    pub start_ms: i64,
    pub end_ms: i64,
    pub text: String,
}

fn tauri_callbacks(app: &AppHandle) -> PipelineCallbacks {
    let app_progress = app.clone();
    let app_segment = app.clone();

    PipelineCallbacks {
        on_progress: Some(Arc::new(move |update: pipeline::ProgressUpdate| {
            let _ = app_progress.emit(
                "transcribe-progress",
                TranscribeProgressEvent {
                    stage: update.stage,
                    message: update.message,
                    percentage: update.percentage,
                },
            );
        })),
        on_segment: Some(Arc::new(move |start_ms, end_ms, text: &str| {
            let _ = app_segment.emit(
                "transcribe-segment",
                TranscribeSegmentEvent {
                    start_ms,
                    end_ms,
                    text: text.to_string(),
                },
            );
        })),
    }
}

#[tauri::command]
pub async fn transcribe_check_backends(app: AppHandle) -> Result<serde_json::Value, String> {
    let ffmpeg_cmd = crate::commands::media::resolve_ffmpeg_path(Some(&app)).await;
    let ffmpeg_available = vesta_flashcards::check_ffmpeg(&ffmpeg_cmd).await;

    Ok(serde_json::json!({
        "ffmpeg": ffmpeg_available,
        "whisper_cpp": true,
        "python_whisper": false,
        "whisper_binary": "whisper-rs (native)",
        "any_whisper": true,
    }))
}

#[tauri::command]
pub async fn transcribe_list_models() -> Result<Vec<WhisperModelInfo>, String> {
    list_models().map_err(|e| e.to_string())
}

#[tauri::command]
pub async fn transcribe_download_model(
    app: AppHandle,
    state: State<'_, AppTranscribeState>,
    model_id: String,
) -> Result<bool, String> {
    let guard = OperationGuard::begin(
        &state,
        "Transcription or model download already in progress",
    )?;
    let cancel_token = guard.token();

    let app_progress = app.clone();
    let model_id_progress = model_id.clone();

    vesta_transcribe::model::download_model(
        &model_id,
        move |percentage| {
            let _ = app_progress.emit(
                "transcribe-progress",
                TranscribeProgressEvent {
                    stage: "download".to_string(),
                    message: format!("Downloading model {model_id_progress} ({percentage}%)..."),
                    percentage: percentage as f64,
                },
            );
        },
        Some(&cancel_token),
    )
    .await
    .map(|_| true)
    .map_err(|e| e.to_string())
}

/// Uninstall (delete) a specific Whisper model
#[tauri::command]
pub async fn transcribe_uninstall_model(
    state: State<'_, AppTranscribeState>,
    model_id: String,
) -> Result<bool, String> {
    let _guard = OperationGuard::begin(
        &state,
        "Transcription or model download already in progress",
    )?;
    tokio::task::spawn_blocking(move || uninstall_model(&model_id))
        .await
        .map_err(|e| e.to_string())?
        .map_err(|e| e.to_string())
}

const WHISPER_BENCH_TELEMETRY_FILE: &str = "whisper-bench-telemetry.json";
const MAX_BENCH_TELEMETRY_BYTES: u64 = 512 * 1024;

/// Read and validate `whisper-bench-telemetry.json` from `models_dir`.
///
/// Returns `None` if the file is missing, is a symlink, exceeds 512 KiB,
/// fails to parse as JSON, or fails the `schema_version == 1` + `rows` array check.
fn read_whisper_bench_telemetry_from_dir(models_dir: &Path) -> Option<serde_json::Value> {
    let path = models_dir.join(WHISPER_BENCH_TELEMETRY_FILE);
    let meta = std::fs::symlink_metadata(&path).ok()?;
    if meta.file_type().is_symlink() || !meta.is_file() || meta.len() > MAX_BENCH_TELEMETRY_BYTES {
        return None;
    }

    let file = std::fs::File::open(&path).ok()?;
    let mut buf = Vec::with_capacity(meta.len().min(MAX_BENCH_TELEMETRY_BYTES) as usize);
    let read_bytes = file
        .take(MAX_BENCH_TELEMETRY_BYTES + 1)
        .read_to_end(&mut buf)
        .ok()?;
    if (read_bytes as u64) > MAX_BENCH_TELEMETRY_BYTES {
        return None;
    }

    let val: serde_json::Value = serde_json::from_slice(&buf).ok()?;
    let valid_schema = val.get("schema_version").and_then(|v| v.as_u64()) == Some(1)
        && val.get("rows").and_then(|v| v.as_array()).is_some();
    if valid_schema { Some(val) } else { None }
}

fn read_whisper_bench_telemetry() -> Option<serde_json::Value> {
    let models_dir = vesta_transcribe::model::get_models_dir().ok()?;
    read_whisper_bench_telemetry_from_dir(&models_dir)
}

/// Status of the optional add-ons for local transcription: the known Silero
/// VAD variants (with per-variant install status) and whether this build has
/// a GPU backend.
#[tauri::command]
pub async fn transcribe_addons_status() -> serde_json::Value {
    serde_json::json!({
        "vad_models": vesta_transcribe::model::list_vad_models(),
        "gpu_supported": vesta_transcribe::gpu_supported(),
        "gpu_backend": vesta_transcribe::gpu_backend_name(),
        "bench_telemetry": read_whisper_bench_telemetry(),
    })
}

/// Download a Silero VAD variant (progress on the `transcribe-progress` event).
#[tauri::command]
pub async fn transcribe_download_vad(
    app: AppHandle,
    state: State<'_, AppTranscribeState>,
    model_id: String,
) -> Result<bool, String> {
    let guard = OperationGuard::begin(
        &state,
        "Transcription or model download already in progress",
    )?;
    let cancel_token = guard.token();

    let app_progress = app.clone();
    let model_id_for_progress = model_id.clone();
    vesta_transcribe::model::download_vad_model(
        &model_id,
        move |percentage| {
            let _ = app_progress.emit(
                "transcribe-progress",
                TranscribeProgressEvent {
                    stage: "download".to_string(),
                    message: format!(
                        "Downloading VAD model {model_id_for_progress} ({percentage}%)..."
                    ),
                    percentage: percentage as f64,
                },
            );
        },
        Some(&cancel_token),
    )
    .await
    .map(|_| true)
    .map_err(|e| e.to_string())
}

#[tauri::command]
pub async fn transcribe_uninstall_vad(
    state: State<'_, AppTranscribeState>,
    model_id: String,
) -> Result<bool, String> {
    let _guard = OperationGuard::begin(
        &state,
        "Transcription or model download already in progress",
    )?;
    tokio::task::spawn_blocking(move || vesta_transcribe::model::uninstall_vad_model(&model_id))
        .await
        .map_err(|e| e.to_string())?
        .map_err(|e| e.to_string())
}

#[tauri::command]
pub async fn transcribe_path_exists(path: String) -> bool {
    std::path::Path::new(&path).is_file()
}

#[tauri::command]
pub async fn transcribe_start(
    app: AppHandle,
    state: State<'_, AppTranscribeState>,
    config: TranscribeConfig,
) -> Result<TranscribeResult, String> {
    let guard = OperationGuard::begin(&state, "Transcription already in progress")?;
    let cancel_token = guard.token();

    let _ = app.emit(
        "transcribe-progress",
        TranscribeProgressEvent {
            stage: "start".to_string(),
            message: "Starting transcription...".to_string(),
            percentage: 0.0,
        },
    );

    let ffmpeg_cmd = crate::commands::media::resolve_ffmpeg_path(Some(&app)).await;
    let callbacks = tauri_callbacks(&app);

    let result = pipeline::transcribe_to_srt(&config, &ffmpeg_cmd, callbacks, &cancel_token).await;

    match result {
        Ok(outcome) => Ok(TranscribeResult {
            success: true,
            message: format!(
                "Transcription completed: {} segments",
                outcome.subtitle_count
            ),
            output_path: Some(outcome.output_path),
            subtitle_count: outcome.subtitle_count,
            detected_language: outcome.detected_language,
        }),
        Err(e) => Err(e.to_string()),
    }
}

/// Cancel ongoing transcription
#[tauri::command]
pub async fn transcribe_cancel(state: State<'_, AppTranscribeState>) -> Result<(), String> {
    state.lock().map_err(|e| e.to_string())?.operation.cancel();
    Ok(())
}

#[tauri::command]
pub async fn transcribe_check_file_exists(path: String) -> bool {
    Path::new(&path).exists()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bench_telemetry_valid_file() {
        let dir = tempfile::tempdir().expect("tempdir");
        let path = dir.path().join(WHISPER_BENCH_TELEMETRY_FILE);
        std::fs::write(
            &path,
            r#"{"schema_version":1,"model":"small","rows":[{"variant":"cpu","status":"ok"}]}"#,
        )
        .expect("write telemetry");

        let parsed =
            read_whisper_bench_telemetry_from_dir(dir.path()).expect("valid telemetry should load");
        assert_eq!(parsed["schema_version"].as_u64(), Some(1));
        assert_eq!(parsed["model"].as_str(), Some("small"));
        assert_eq!(parsed["rows"].as_array().map(Vec::len), Some(1));
    }

    #[test]
    fn bench_telemetry_missing_file_returns_none() {
        let dir = tempfile::tempdir().expect("tempdir");
        assert!(read_whisper_bench_telemetry_from_dir(dir.path()).is_none());
    }

    #[test]
    fn bench_telemetry_corrupt_json_returns_none() {
        let dir = tempfile::tempdir().expect("tempdir");
        let path = dir.path().join(WHISPER_BENCH_TELEMETRY_FILE);
        std::fs::write(&path, "{not valid json").expect("write corrupt json");
        assert!(read_whisper_bench_telemetry_from_dir(dir.path()).is_none());
    }

    #[test]
    fn bench_telemetry_invalid_schema_returns_none() {
        let dir = tempfile::tempdir().expect("tempdir");
        let path = dir.path().join(WHISPER_BENCH_TELEMETRY_FILE);

        std::fs::write(&path, r#"{"schema_version":2,"rows":[]}"#).expect("write v2");
        assert!(read_whisper_bench_telemetry_from_dir(dir.path()).is_none());

        std::fs::write(&path, r#"{"schema_version":1,"rows":"not-an-array"}"#)
            .expect("write bad rows");
        assert!(read_whisper_bench_telemetry_from_dir(dir.path()).is_none());
    }

    #[test]
    fn bench_telemetry_oversized_file_returns_none() {
        let dir = tempfile::tempdir().expect("tempdir");
        let path = dir.path().join(WHISPER_BENCH_TELEMETRY_FILE);
        let pad = " ".repeat(MAX_BENCH_TELEMETRY_BYTES as usize);
        let payload = format!(r#"{{"schema_version":1,"rows":[]}}{pad}"#);
        assert!(payload.len() as u64 > MAX_BENCH_TELEMETRY_BYTES);
        std::fs::write(&path, payload).expect("write oversized file");
        assert!(read_whisper_bench_telemetry_from_dir(dir.path()).is_none());
    }
}
