use std::path::{Path, PathBuf};
use std::sync::Arc;

use anyhow::{Context as _, Result};
use serde::{Deserialize, Serialize};
use tokio_util::sync::CancellationToken;

use crate::audio::{convert_to_wav, read_wav_to_f32, segment_to_wav_chunks};
use crate::cloud::{CloudConfig, transcribe_chunk, try_default_client};
use crate::transcribe::{TranscribeOptions, TranscribedSegment, transcribe_full};

#[derive(Clone, Serialize, Deserialize)]
pub struct TranscriptionConfig {
    pub input_path: String,
    pub output_path: String,

    pub model: String,

    pub language: String,
    pub translate_to_english: bool,
    pub word_timestamps: bool,

    pub max_segment_length: u32,

    #[serde(default)]
    pub provider: Option<String>,

    #[serde(default)]
    pub api_key: Option<String>,

    #[serde(default)]
    pub api_url: Option<String>,

    #[serde(default)]
    pub quality: bool,

    #[serde(default)]
    pub vad: bool,

    #[serde(default)]
    pub vad_model_id: Option<String>,

    #[serde(default)]
    pub vad_custom_path: Option<String>,

    #[serde(default = "default_true")]
    pub use_gpu: bool,
}

fn default_true() -> bool {
    true
}

impl std::fmt::Debug for TranscriptionConfig {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("TranscriptionConfig")
            .field("input_path", &self.input_path)
            .field("output_path", &self.output_path)
            .field("model", &self.model)
            .field("language", &self.language)
            .field("translate_to_english", &self.translate_to_english)
            .field("word_timestamps", &self.word_timestamps)
            .field("max_segment_length", &self.max_segment_length)
            .field("provider", &self.provider)
            .field("api_key", &self.api_key.as_ref().map(|_| "[REDACTED]"))
            .field("api_url", &self.api_url)
            .field("quality", &self.quality)
            .field("vad", &self.vad)
            .field("vad_model_id", &self.vad_model_id)
            .field("vad_custom_path", &self.vad_custom_path)
            .field("use_gpu", &self.use_gpu)
            .finish()
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TranscriptionOutcome {
    pub output_path: String,
    pub subtitle_count: usize,
    pub detected_language: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ProgressUpdate {
    pub stage: String,
    pub message: String,
    pub percentage: f64,
}

pub type ProgressCallback = Arc<dyn Fn(ProgressUpdate) + Send + Sync>;

pub type SegmentCallback = Arc<dyn Fn(i64, i64, &str) + Send + Sync>;

#[derive(Default, Clone)]
pub struct PipelineCallbacks {
    pub on_progress: Option<ProgressCallback>,
    pub on_segment: Option<SegmentCallback>,
}

impl PipelineCallbacks {
    fn progress(&self, stage: &str, message: impl Into<String>, percentage: f64) {
        if let Some(cb) = &self.on_progress {
            cb(ProgressUpdate {
                stage: stage.to_string(),
                message: message.into(),
                percentage,
            });
        }
    }

    fn segment(&self, start_ms: i64, end_ms: i64, text: &str) {
        if let Some(cb) = &self.on_segment {
            cb(start_ms, end_ms, text);
        }
    }
}

pub fn is_cloud_provider(provider: Option<&str>) -> bool {
    !matches!(
        provider.unwrap_or("local").to_lowercase().as_str(),
        "local" | "whisper" | "local_whisper" | ""
    )
}

/// Compatibility name for segments before postprocessing.
pub type RawSegment = TranscribedSegment;

pub fn postprocess_segments(raw: Vec<RawSegment>, max_segment_len: u32) -> Vec<RawSegment> {
    if raw.is_empty() {
        return raw;
    }

    let max_chars = if max_segment_len > 0 {
        max_segment_len as usize
    } else {
        80
    };

    let mut merged: Vec<RawSegment> = Vec::new();
    for seg in raw {
        let text = seg.text.trim().to_string();
        if text.is_empty() {
            continue;
        }

        let duration_ms = seg.end_ms - seg.start_ms;
        let char_count = text.chars().count();
        let should_merge =
            !merged.is_empty() && (duration_ms < 1000 && char_count < 10 || char_count < 3);

        if should_merge && let Some(last) = merged.last_mut() {
            last.end_ms = seg.end_ms;
            last.text = format!("{} {}", last.text, text);
        } else {
            merged.push(RawSegment {
                start_ms: seg.start_ms,
                end_ms: seg.end_ms,
                text,
            });
        }
    }

    let mut result: Vec<RawSegment> = Vec::new();
    for seg in merged {
        if seg.text.chars().count() <= max_chars {
            result.push(seg);
            continue;
        }

        let total_duration = seg.end_ms - seg.start_ms;
        let text = &seg.text;
        let total_bytes = text.len();

        let mut splits: Vec<usize> = Vec::new();
        let mut last_split = 0;

        for (i, c) in text.char_indices() {
            if (c == '.' || c == '!' || c == '?' || c == ';') && i > last_split + 10 {
                let next_char = text[i + c.len_utf8()..].chars().next();
                if next_char.is_none_or(|nc| nc == ' ' || nc.is_uppercase()) {
                    splits.push(i + c.len_utf8());
                    last_split = i + c.len_utf8();
                }
            }
        }

        if splits.is_empty() {
            result.push(seg);
            continue;
        }

        let mut prev_pos = 0;
        let mut last_end = seg.start_ms;
        for split_pos in splits {
            let sub_text = text[prev_pos..split_pos].trim().to_string();
            if sub_text.is_empty() {
                prev_pos = split_pos;
                continue;
            }

            let ratio_start = prev_pos as f64 / total_bytes as f64;
            let ratio_end = split_pos as f64 / total_bytes as f64;
            let sub_start = seg.start_ms + (ratio_start * total_duration as f64) as i64;
            let sub_end = seg.start_ms + (ratio_end * total_duration as f64) as i64;

            result.push(RawSegment {
                start_ms: sub_start,
                end_ms: sub_end,
                text: sub_text,
            });
            prev_pos = split_pos;
            last_end = sub_end;
        }

        if prev_pos < total_bytes {
            let remainder = text[prev_pos..].trim().to_string();
            if !remainder.is_empty() {
                result.push(RawSegment {
                    start_ms: last_end,
                    end_ms: seg.end_ms,
                    text: remainder,
                });
            }
        }
    }

    result
}

pub fn ms_to_srt_timestamp(ms: i64) -> String {
    let ms = ms.max(0);
    let total_secs = ms / 1000;
    let millis = ms % 1000;
    let secs = total_secs % 60;
    let mins = (total_secs / 60) % 60;
    let hours = total_secs / 3600;
    format!("{hours:02}:{mins:02}:{secs:02},{millis:03}")
}

pub fn write_srt(segments: &[RawSegment], output_path: &str) -> Result<usize> {
    use std::io::Write as _;

    vesta_parser::persistence::atomic_write_with(output_path, |file| {
        let mut file = std::io::BufWriter::new(file);
        for (i, seg) in segments.iter().enumerate() {
            writeln!(file, "{}", i + 1)?;
            writeln!(
                file,
                "{} --> {}",
                ms_to_srt_timestamp(seg.start_ms),
                ms_to_srt_timestamp(seg.end_ms)
            )?;
            writeln!(file, "{}", seg.text.trim())?;
            writeln!(file)?;
        }
        file.flush()?;
        Ok(())
    })
    .with_context(|| format!("Cannot write output file: {output_path}"))?;
    Ok(segments.len())
}

fn publish_srt(
    segments: &[RawSegment],
    output_path: &str,
    cancel: &CancellationToken,
) -> Result<usize> {
    anyhow::ensure!(!cancel.is_cancelled(), "Transcription cancelled");
    write_srt(segments, output_path)
}

pub fn apply_language_suffix_to_srt_path(output_path: &str, language: &str) -> String {
    let lang = language.trim().to_lowercase();
    if lang.is_empty() {
        return output_path.to_string();
    }

    let path = Path::new(output_path);
    let Some(file_name_os) = path.file_name() else {
        return output_path.to_string();
    };

    let file_name = file_name_os.to_string_lossy();
    if !file_name.to_lowercase().ends_with(".srt") {
        return output_path.to_string();
    }

    let stem = &file_name[..file_name.len() - 4];
    let mut replaced = false;
    let mut new_stem = stem.to_string();

    if let Some(idx) = stem.rfind(['-', '_', '.']) {
        let token = &stem[idx + 1..];
        let is_lang_like = (token.len() == 2 || token.len() == 3)
            && token.chars().all(|c| c.is_ascii_alphabetic());
        if is_lang_like {
            new_stem = format!("{}{}{}", &stem[..idx], &stem[idx..=idx], lang);
            replaced = true;
        }
    }

    if !replaced {
        new_stem = format!("{stem}.{lang}");
    }

    let new_file_name = format!("{new_stem}.srt");
    let mut new_path = path.parent().map_or_else(PathBuf::new, PathBuf::from);
    new_path.push(new_file_name);
    new_path.to_string_lossy().to_string()
}

pub fn run_local(
    config: &TranscriptionConfig,
    model_path: &Path,
    audio_data: &[f32],
    callbacks: &PipelineCallbacks,
    cancel_token: &CancellationToken,
) -> Result<TranscriptionOutcome> {
    callbacks.progress("transcribe", "Loading Whisper model...", 12.0);

    let webrtc_vad = config.vad
        && config.vad_custom_path.is_none()
        && config.vad_model_id.as_deref() == Some("webrtc");
    let vad_model_path = (config.vad && !webrtc_vad)
        .then(|| -> Result<PathBuf> {
            let path = match &config.vad_custom_path {
                Some(custom) => PathBuf::from(custom),
                None => {
                    let id = config
                        .vad_model_id
                        .as_deref()
                        .unwrap_or(crate::model::DEFAULT_VAD_MODEL_ID);
                    crate::model::vad_model_path(id)?
                }
            };
            anyhow::ensure!(
                path.exists(),
                "VAD is enabled but the Silero model is not installed \
                 (expected at {})",
                path.display()
            );
            Ok(path)
        })
        .transpose()?;

    let mut ctx_params = whisper_rs::WhisperContextParameters::default();

    ctx_params.use_gpu(config.use_gpu && crate::gpu_supported());

    let model_path_str = model_path.to_string_lossy().to_string();
    let ctx = if config.use_gpu && crate::gpu_supported() {
        whisper_rs::WhisperContext::new_with_params(&model_path_str, ctx_params).map(Arc::new)
    } else {
        crate::model::cpu_context(&model_path_str)
    }
    .map_err(|e| anyhow::anyhow!("Failed to load Whisper model: {e:?}"))?;

    if cancel_token.is_cancelled() {
        anyhow::bail!("Transcription cancelled");
    }

    callbacks.progress("transcribe", "Transcribing audio...", 15.0);

    let total_audio_ms = (audio_data.len() as f64 / 16.0).max(1.0);

    let callbacks_for_segments = callbacks.clone();
    let segment_callback = move |start_ms: i64, end_ms: i64, text: &str| {
        callbacks_for_segments.segment(start_ms, end_ms, text);

        let ratio = (end_ms as f64 / total_audio_ms).clamp(0.0, 1.0);
        callbacks_for_segments.progress(
            "transcribe",
            format!("Transcribing audio... {:.0}%", ratio * 100.0),
            15.0 + ratio * 75.0,
        );
    };

    let options = TranscribeOptions {
        language: (config.language != "auto").then(|| config.language.clone()),
        translate_to_english: config.translate_to_english,
        n_threads: None,
        word_timestamps: config.word_timestamps,
        max_segment_length: (config.max_segment_length > 0).then_some(config.max_segment_length),
        beam_size: config.quality.then_some(5),
        vad_model_path,
        webrtc_vad,
        segment_callback: Some(Arc::new(segment_callback)),
        token_callback: None,
        ..TranscribeOptions::default()
    };

    let (raw_segments, detected_language) =
        transcribe_full(&ctx, audio_data, &options, Some(cancel_token))?;

    let raw = raw_segments;
    let segments = postprocess_segments(raw, config.max_segment_length);

    callbacks.progress(
        "writing",
        match &detected_language {
            Some(lang) => format!("Writing SRT file (language: {lang})..."),
            None => "Writing SRT file...".to_string(),
        },
        90.0,
    );

    let effective_output_path = match (&*config.language, &detected_language) {
        ("auto", Some(lang)) => apply_language_suffix_to_srt_path(&config.output_path, lang),
        _ => config.output_path.clone(),
    };

    let count = publish_srt(&segments, &effective_output_path, cancel_token)?;

    Ok(TranscriptionOutcome {
        output_path: effective_output_path,
        subtitle_count: count,
        detected_language,
    })
}

const CLOUD_CHUNK_SECONDS: i64 = 480;

fn wav_duration_ms(wav_bytes: &[u8]) -> Result<i64> {
    let reader =
        hound::WavReader::new(std::io::Cursor::new(wav_bytes)).context("Invalid WAV chunk")?;
    let spec = reader.spec();
    anyhow::ensure!(spec.sample_rate > 0, "WAV chunk has zero sample rate");
    Ok(((f64::from(reader.duration()) * 1000.0) / f64::from(spec.sample_rate)).round() as i64)
}

fn advance_chunk_offset_ms(running_offset_ms: &mut i64, wav_bytes: &[u8]) -> Result<i64> {
    let chunk_duration_ms = wav_duration_ms(wav_bytes)?;
    let offset_ms = *running_offset_ms;
    *running_offset_ms += chunk_duration_ms;
    Ok(offset_ms)
}

async fn read_chunk_cancellable<F>(
    chunk_number: usize,
    cancel_token: &CancellationToken,
    read: F,
) -> Result<Vec<u8>>
where
    F: std::future::Future<Output = std::io::Result<Vec<u8>>>,
{
    tokio::select! {
        biased;
        _ = cancel_token.cancelled() => anyhow::bail!("Transcription cancelled"),
        result = read => result.with_context(|| format!("Failed to read audio chunk {chunk_number}")),
    }
}

pub async fn run_cloud(
    config: &TranscriptionConfig,
    ffmpeg_cmd: &str,
    callbacks: &PipelineCallbacks,
    cancel_token: &CancellationToken,
) -> Result<TranscriptionOutcome> {
    let provider = config
        .provider
        .clone()
        .unwrap_or_else(|| "local".to_string());

    callbacks.progress("preparing", "Preparing audio...", 5.0);

    let tmp_dir = tempfile::Builder::new()
        .prefix("vesta_cloud_")
        .tempdir()
        .context("Failed to create temp dir for cloud transcription")?;

    let chunks = segment_to_wav_chunks(
        ffmpeg_cmd,
        Path::new(&config.input_path),
        tmp_dir.path(),
        CLOUD_CHUNK_SECONDS as u32,
        Some(cancel_token),
    )
    .await
    .context("Audio segmentation failed")?;

    let cloud_cfg = CloudConfig {
        provider: provider.clone(),
        api_key: config.api_key.clone().unwrap_or_default(),
        api_url: config.api_url.clone(),
        model: config.model.clone(),
        language: (config.language != "auto").then(|| config.language.clone()),
        translate_to_english: config.translate_to_english,
    };

    if cloud_cfg.api_key.trim().is_empty()
        && !((provider.eq_ignore_ascii_case("custom")
            || provider.eq_ignore_ascii_case("custom_whisper"))
            && cloud_cfg
                .api_url
                .as_deref()
                .is_some_and(|url| !url.trim().is_empty()))
    {
        anyhow::bail!("Missing API key for cloud provider '{provider}'");
    }

    let client = try_default_client().context("Failed to configure cloud HTTP client")?;

    let total = chunks.len();
    let mut all: Vec<TranscribedSegment> = Vec::new();
    let mut running_offset_ms = 0i64;

    for (idx, chunk_path) in chunks.iter().enumerate() {
        if cancel_token.is_cancelled() {
            anyhow::bail!("Transcription cancelled");
        }

        let pct = 10.0 + (idx as f64 / total.max(1) as f64) * 80.0;
        callbacks.progress(
            "transcribe",
            format!(
                "Transcribing chunk {}/{} via {}...",
                idx + 1,
                total,
                provider
            ),
            pct,
        );

        let bytes =
            read_chunk_cancellable(idx + 1, cancel_token, tokio::fs::read(chunk_path)).await?;
        let offset_ms = advance_chunk_offset_ms(&mut running_offset_ms, &bytes)
            .with_context(|| format!("Failed to inspect WAV duration for chunk {}", idx + 1))?;

        let segs = tokio::select! {
            biased;
            _ = cancel_token.cancelled() => anyhow::bail!("Transcription cancelled"),
            result = transcribe_chunk(&client, &cloud_cfg, bytes, "audio.wav") =>
                result.with_context(|| format!("Cloud transcription failed on chunk {}", idx + 1))?,
        };

        for mut s in segs {
            s.start_ms += offset_ms;
            s.end_ms += offset_ms;
            callbacks.segment(s.start_ms, s.end_ms, &s.text);
            all.push(s);
        }
    }

    all.sort_by_key(|s| s.start_ms);

    let raw = all;
    let segments = postprocess_segments(raw, config.max_segment_length);

    callbacks.progress("writing", "Writing SRT file...", 92.0);

    let count = publish_srt(&segments, &config.output_path, cancel_token)?;

    let detected_language = (config.language != "auto").then(|| config.language.clone());

    Ok(TranscriptionOutcome {
        output_path: config.output_path.clone(),
        subtitle_count: count,
        detected_language,
    })
}

pub async fn transcribe_to_srt(
    config: &TranscriptionConfig,
    ffmpeg_cmd: &str,
    callbacks: PipelineCallbacks,
    cancel_token: &CancellationToken,
) -> Result<TranscriptionOutcome> {
    transcribe_to_srt_with_download_policy(config, ffmpeg_cmd, callbacks, cancel_token, true).await
}

/// Transcribe media with an explicit policy for downloading local Whisper
/// models. Cloud providers are unaffected by this setting.
pub async fn transcribe_to_srt_with_download_policy(
    config: &TranscriptionConfig,
    ffmpeg_cmd: &str,
    callbacks: PipelineCallbacks,
    cancel_token: &CancellationToken,
    allow_model_download: bool,
) -> Result<TranscriptionOutcome> {
    transcribe_with_model_path_resolver(
        config,
        ffmpeg_cmd,
        callbacks,
        cancel_token,
        allow_model_download,
        crate::model::model_file_path,
    )
    .await
}

async fn transcribe_with_model_path_resolver(
    config: &TranscriptionConfig,
    ffmpeg_cmd: &str,
    callbacks: PipelineCallbacks,
    cancel_token: &CancellationToken,
    allow_model_download: bool,
    resolve_model_path: impl Fn(&str) -> Result<std::path::PathBuf>,
) -> Result<TranscriptionOutcome> {
    if !Path::new(&config.input_path).exists() {
        anyhow::bail!("Input file not found: {}", config.input_path);
    }

    if is_cloud_provider(config.provider.as_deref()) {
        let outcome = run_cloud(config, ffmpeg_cmd, &callbacks, cancel_token).await?;
        callbacks.progress(
            "done",
            format!(
                "Transcription completed: {} segments",
                outcome.subtitle_count
            ),
            100.0,
        );
        return Ok(outcome);
    }

    let model_path = if allow_model_download {
        callbacks.progress(
            "download",
            format!("Checking model {}...", config.model),
            0.0,
        );

        let callbacks_dl = callbacks.clone();
        let model_label = config.model.clone();
        crate::model::download_model(
            &config.model,
            move |percentage| {
                callbacks_dl.progress(
                    "download",
                    format!("Downloading model {model_label} ({percentage}%)..."),
                    percentage as f64,
                );
            },
            Some(cancel_token),
        )
        .await
        .context("Model download failed")?
    } else {
        installed_model_path(&config.model, &resolve_model_path)?
    };

    let temp_wav = tempfile::Builder::new()
        .suffix(".wav")
        .tempfile()
        .context("Failed to create temp WAV file")?;
    let wav_path = temp_wav.into_temp_path();

    callbacks.progress("convert", "Converting audio format...", 5.0);

    let media = vesta_resources::Pool::Media
        .acquire(1, Some(cancel_token))
        .await?;
    convert_to_wav(
        ffmpeg_cmd,
        Path::new(&config.input_path),
        &wav_path,
        Some(cancel_token),
    )
    .await
    .context("Audio conversion failed")?;

    drop(media);
    callbacks.progress("convert", "Audio converted successfully", 10.0);

    let config_clone = config.clone();
    let callbacks_clone = callbacks.clone();
    let cancel_clone = cancel_token.clone();
    let wav_path_buf = wav_path.to_path_buf();

    let memory = vesta_resources::memory::reserve_whisper(
        model_path.metadata()?.len(),
        wav_path_buf.metadata()?.len().saturating_mul(2),
        config.use_gpu && crate::gpu_supported(),
        cancel_token,
    )
    .await?;
    let permit = vesta_resources::Pool::Inference
        .acquire(crate::transcribe::default_n_threads(), Some(cancel_token))
        .await?;
    let result = tokio::task::spawn_blocking(move || -> Result<TranscriptionOutcome> {
        let _permit = permit;
        let _memory = memory;
        let audio_data = read_wav_to_f32(&wav_path_buf)?;
        run_local(
            &config_clone,
            &model_path,
            &audio_data,
            &callbacks_clone,
            &cancel_clone,
        )
    })
    .await
    .context("Transcription task failed")?;

    let outcome = result?;
    callbacks.progress(
        "done",
        format!(
            "Transcription completed: {} segments",
            outcome.subtitle_count
        ),
        100.0,
    );

    Ok(outcome)
}

fn installed_model_path(
    model_id: &str,
    resolve_model_path: &impl Fn(&str) -> Result<std::path::PathBuf>,
) -> Result<std::path::PathBuf> {
    crate::model::validate_model_id(model_id).context("Unknown local Whisper model ID")?;
    let path = resolve_model_path(model_id).context("Cannot resolve local Whisper model path")?;
    let metadata = std::fs::metadata(&path).context(
        "Local Whisper model is not installed; enable downloads or install the model first",
    )?;
    anyhow::ensure!(
        metadata.is_file() && metadata.len() > 0,
        "Local Whisper model is not a non-empty file; install the model first"
    );
    Ok(path)
}

#[cfg(test)]
mod publication_tests {
    use super::*;

    #[tokio::test]
    async fn no_download_policy_rejects_missing_model_before_ffmpeg() {
        let input_dir = tempfile::tempdir().unwrap();
        let input = input_dir.path().join("input.wav");
        std::fs::write(&input, b"placeholder").unwrap();
        let missing = input_dir.path().join("missing-model.bin");
        let config = TranscriptionConfig {
            input_path: input.to_string_lossy().into_owned(),
            output_path: input_dir
                .path()
                .join("output.srt")
                .to_string_lossy()
                .into_owned(),
            model: "tiny".into(),
            language: "auto".into(),
            translate_to_english: false,
            word_timestamps: false,
            max_segment_length: 0,
            provider: Some("local".into()),
            api_key: None,
            api_url: None,
            quality: false,
            vad: false,
            vad_model_id: None,
            vad_custom_path: None,
            use_gpu: false,
        };

        let error = transcribe_with_model_path_resolver(
            &config,
            "ffmpeg-command-that-must-not-run",
            PipelineCallbacks::default(),
            &CancellationToken::new(),
            false,
            |_| Ok(missing.clone()),
        )
        .await
        .unwrap_err();
        assert!(error.to_string().contains("not installed"));
        assert!(!Path::new(&config.output_path).exists());
    }

    #[tokio::test]
    async fn cloud_chunk_read_can_be_cancelled_while_pending() {
        let cancel = CancellationToken::new();
        let cancel_read = cancel.clone();
        let cancellation = tokio::spawn(async move {
            tokio::time::sleep(std::time::Duration::from_millis(10)).await;
            cancel_read.cancel();
        });
        let pending_read = async {
            tokio::time::sleep(std::time::Duration::from_secs(30)).await;
            Ok(Vec::new())
        };

        let error = read_chunk_cancellable(1, &cancel, pending_read)
            .await
            .unwrap_err();
        cancellation.await.unwrap();
        assert!(error.to_string().contains("Transcription cancelled"));
    }

    #[tokio::test]
    async fn cloud_chunk_read_errors_keep_chunk_context() {
        let directory = tempfile::tempdir().unwrap();
        let missing_path = directory.path().join("missing.wav");
        let error =
            read_chunk_cancellable(3, &CancellationToken::new(), tokio::fs::read(missing_path))
                .await
                .unwrap_err();
        assert!(error.to_string().contains("Failed to read audio chunk 3"));
    }

    #[tokio::test]
    async fn cloud_chunk_read_returns_file_contents() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("chunk.wav");
        tokio::fs::write(&path, b"wav chunk").await.unwrap();

        let bytes = read_chunk_cancellable(1, &CancellationToken::new(), tokio::fs::read(path))
            .await
            .unwrap();
        assert_eq!(bytes, b"wav chunk");
    }

    #[tokio::test]
    async fn pre_cancelled_cloud_chunk_read_does_not_read_file() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("missing.wav");
        let cancel = CancellationToken::new();
        cancel.cancel();

        let error = read_chunk_cancellable(1, &cancel, tokio::fs::read(path))
            .await
            .unwrap_err();
        assert!(error.to_string().contains("Transcription cancelled"));
    }

    #[test]
    fn cancelled_publication_preserves_existing_output() {
        let dir = tempfile::tempdir().unwrap();
        let output = dir.path().join("output.srt");
        std::fs::write(&output, "previous output").unwrap();
        let cancel = CancellationToken::new();
        cancel.cancel();
        assert!(publish_srt(&[], output.to_str().unwrap(), &cancel).is_err());
        assert_eq!(std::fs::read_to_string(&output).unwrap(), "previous output");
        assert_eq!(std::fs::read_dir(dir.path()).unwrap().count(), 1);
    }

    #[test]
    fn publication_keeps_srt_format_and_replaces_complete_output() {
        let dir = tempfile::tempdir().unwrap();
        let output = dir.path().join("output.srt");
        std::fs::write(&output, "previous output").unwrap();
        let segments = [RawSegment {
            start_ms: 1250,
            end_ms: 2500,
            text: " 日本語 ".into(),
        }];
        assert_eq!(
            publish_srt(
                &segments,
                output.to_str().unwrap(),
                &CancellationToken::new()
            )
            .unwrap(),
            1
        );
        assert_eq!(
            std::fs::read_to_string(output).unwrap(),
            "1\n00:00:01,250 --> 00:00:02,500\n日本語\n\n"
        );
    }

    #[test]
    fn postprocess_segments_uses_char_counts_and_retains_trailing_remainder() {
        // 15 CJK chars = 45 UTF-8 bytes: must NOT split when max_segment_len = 20 chars.
        let cjk = "今天天气真不错我们一起去散步吧";
        assert_eq!(cjk.chars().count(), 15);
        assert_eq!(cjk.len(), 45);
        let cjk_out = postprocess_segments(
            vec![RawSegment {
                start_ms: 0,
                end_ms: 3000,
                text: cjk.into(),
            }],
            20,
        );
        assert_eq!(cjk_out.len(), 1);
        assert_eq!(cjk_out[0].text, cjk);

        // Short 2-char CJK segment (6 bytes) must merge under char_count < 3.
        let merged = postprocess_segments(
            vec![
                RawSegment {
                    start_ms: 0,
                    end_ms: 1000,
                    text: "第一个句子".into(),
                },
                RawSegment {
                    start_ms: 1000,
                    end_ms: 2500,
                    text: "好的".into(),
                },
            ],
            80,
        );
        assert_eq!(merged.len(), 1);
        assert_eq!(merged[0].text, "第一个句子 好的");

        // Trailing remainder after sentence punctuation must be emitted.
        let split = postprocess_segments(
            vec![RawSegment {
                start_ms: 0,
                end_ms: 6000,
                text: "First sentence is definitely long enough. Trailing tail without period"
                    .into(),
            }],
            30,
        );
        assert_eq!(split.len(), 2);
        assert_eq!(split[0].text, "First sentence is definitely long enough.");
        assert_eq!(split[1].text, "Trailing tail without period");
        assert_eq!(split[1].end_ms, 6000);
    }

    #[test]
    fn cloud_chunk_offset_accumulates_actual_wav_durations() {
        let make_wav = |samples: usize| -> Vec<u8> {
            let mut cursor = std::io::Cursor::new(Vec::new());
            let mut writer = hound::WavWriter::new(
                &mut cursor,
                hound::WavSpec {
                    channels: 1,
                    sample_rate: 16_000,
                    bits_per_sample: 16,
                    sample_format: hound::SampleFormat::Int,
                },
            )
            .unwrap();
            for _ in 0..samples {
                writer.write_sample(0i16).unwrap();
            }
            writer.finalize().unwrap();
            cursor.into_inner()
        };

        let chunk_a = make_wav(24_000); // 1500 ms
        let chunk_b = make_wav(36_000); // 2250 ms
        let mut running_offset_ms = 0;
        assert_eq!(
            advance_chunk_offset_ms(&mut running_offset_ms, &chunk_a).unwrap(),
            0
        );
        assert_eq!(
            advance_chunk_offset_ms(&mut running_offset_ms, &chunk_b).unwrap(),
            1500
        );
        assert_eq!(running_offset_ms, 3750);
    }

    #[test]
    fn transcription_config_debug_redacts_api_key() {
        let cfg = TranscriptionConfig {
            input_path: "in.mp4".into(),
            output_path: "out.srt".into(),
            model: "whisper-1".into(),
            language: "en".into(),
            translate_to_english: false,
            word_timestamps: false,
            max_segment_length: 80,
            provider: Some("openai".into()),
            api_key: Some("super-secret-token".into()),
            api_url: None,
            quality: false,
            vad: false,
            vad_model_id: None,
            vad_custom_path: None,
            use_gpu: false,
        };
        let debug = format!("{cfg:?}");
        assert!(!debug.contains("super-secret-token"));
        assert!(debug.contains("[REDACTED]"));
    }
}
