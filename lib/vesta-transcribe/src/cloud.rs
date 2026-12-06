use anyhow::{Context, Result};
use serde::Deserialize;
use std::sync::LazyLock;

use crate::transcribe::TranscribedSegment;

const MAX_RESPONSE_BYTES: usize = 16 * 1024 * 1024;

#[derive(Clone, Deserialize)]
pub struct CloudConfig {
    pub provider: String,
    pub api_key: String,

    pub api_url: Option<String>,
    pub model: String,

    pub language: Option<String>,

    pub translate_to_english: bool,
}

impl std::fmt::Debug for CloudConfig {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("CloudConfig")
            .field("provider", &self.provider)
            .field(
                "api_key",
                &if self.api_key.trim().is_empty() {
                    ""
                } else {
                    "[REDACTED]"
                },
            )
            .field("api_url", &self.api_url)
            .field("model", &self.model)
            .field("language", &self.language)
            .field("translate_to_english", &self.translate_to_english)
            .finish()
    }
}

impl CloudConfig {
    fn base_url(&self) -> String {
        if let Some(u) = self
            .api_url
            .as_ref()
            .map(|s| s.trim())
            .filter(|s| !s.is_empty())
        {
            return u.trim_end_matches('/').to_string();
        }
        default_base_url(&self.provider).to_string()
    }
}

fn api_redirect_policy() -> reqwest::redirect::Policy {
    reqwest::redirect::Policy::custom(|attempt| {
        if attempt.previous().len() >= 10 {
            attempt.error("Too many API redirects")
        } else if attempt
            .previous()
            .first()
            .is_some_and(|original| original.origin() == attempt.url().origin())
        {
            attempt.follow()
        } else {
            attempt.stop()
        }
    })
}

static CLOUD_HTTP_CLIENT: LazyLock<Result<reqwest::Client, String>> =
    LazyLock::new(|| build_cloud_client().map_err(|e| e.to_string()));

fn build_cloud_client() -> Result<reqwest::Client, reqwest::Error> {
    reqwest::Client::builder()
        .redirect(api_redirect_policy())
        .timeout(std::time::Duration::from_secs(900))
        .build()
}

/// Builds the cloud HTTP client and returns configuration errors to the caller.
pub fn try_default_client() -> Result<reqwest::Client, reqwest::Error> {
    match CLOUD_HTTP_CLIENT.as_ref() {
        Ok(client) => Ok(client.clone()),
        Err(_) => build_cloud_client(),
    }
}

/// Compatibility wrapper that uses reqwest defaults if timeout setup fails.
pub fn default_client() -> reqwest::Client {
    try_default_client().unwrap_or_else(|error| {
        eprintln!(
            "Warning: could not configure cloud HTTP client timeout ({error}); using reqwest defaults"
        );
        reqwest::Client::builder()
            .redirect(api_redirect_policy())
            .build()
            .unwrap_or_else(|_| reqwest::Client::new())
    })
}

fn default_base_url(provider: &str) -> &'static str {
    match provider.to_lowercase().as_str() {
        "groq" => "https://api.groq.com/openai/v1",
        "openai" => "https://api.openai.com/v1",
        "deepgram" => "https://api.deepgram.com/v1",
        "assemblyai" => "https://api.assemblyai.com/v2",
        _ => "",
    }
}

/// Transcribes a single WAV audio chunk, returning segments with timestamps
/// relative to the chunk (the caller adds the chunk offset).
pub async fn transcribe_chunk(
    client: &reqwest::Client,
    cfg: &CloudConfig,
    audio: Vec<u8>,
    file_name: &str,
) -> Result<Vec<TranscribedSegment>> {
    match cfg.provider.to_lowercase().as_str() {
        "deepgram" => deepgram(client, cfg, audio, false).await,
        "assemblyai" => assemblyai(client, cfg, audio, false).await,

        _ => openai_compatible(client, cfg, audio, file_name, false).await,
    }
}

/// Alignment must never use synthetic whole-chunk timestamps for text-only responses.
pub async fn transcribe_timed_chunk(
    client: &reqwest::Client,
    cfg: &CloudConfig,
    audio: Vec<u8>,
) -> Result<Vec<TranscribedSegment>> {
    match cfg.provider.to_lowercase().as_str() {
        "deepgram" => deepgram(client, cfg, audio, true).await,
        "assemblyai" => assemblyai(client, cfg, audio, true).await,
        _ => openai_compatible(client, cfg, audio, "audio.wav", true).await,
    }
}

fn wav_duration_secs(audio: &[u8]) -> Option<f64> {
    hound::WavReader::new(std::io::Cursor::new(audio))
        .ok()
        .map(|reader| reader.duration() as f64 / reader.spec().sample_rate.max(1) as f64)
}

fn wordless_fallback_segments(
    text: String,
    audio_duration: Option<f64>,
    require_timestamps: bool,
) -> Result<Vec<TranscribedSegment>> {
    if text.is_empty() {
        return Ok(vec![]);
    }
    anyhow::ensure!(
        !require_timestamps,
        "STT response contains text without word timestamps; select a timestamp-capable model"
    );
    let end_ms = (audio_duration.unwrap_or(0.0) * 1000.0) as i64;
    if end_ms <= 0 {
        anyhow::bail!("Transcription returned text without usable timestamps or audio duration");
    }
    Ok(vec![TranscribedSegment {
        start_ms: 0,
        end_ms,
        text,
    }])
}

async fn read_bounded_text(mut resp: reqwest::Response, label: &str) -> Result<String> {
    if let Some(content_length) = resp.content_length()
        && content_length > MAX_RESPONSE_BYTES as u64
    {
        anyhow::bail!(
            "{label} response exceeds maximum allowed size ({content_length} > {MAX_RESPONSE_BYTES} bytes)"
        );
    }

    let mut bytes = Vec::new();
    while let Some(chunk) = resp
        .chunk()
        .await
        .map_err(reqwest::Error::without_url)
        .with_context(|| format!("Failed to read {label} response"))?
    {
        if bytes.len().saturating_add(chunk.len()) > MAX_RESPONSE_BYTES {
            anyhow::bail!(
                "{label} response exceeds maximum allowed size ({MAX_RESPONSE_BYTES} bytes)"
            );
        }
        bytes.extend_from_slice(&chunk);
    }

    Ok(String::from_utf8_lossy(&bytes).into_owned())
}

async fn read_json_checked<T: serde::de::DeserializeOwned>(
    resp: reqwest::Response,
    label: &str,
) -> Result<T> {
    let status = resp.status();
    let body = read_bounded_text(resp, label).await?;
    if !status.is_success() {
        anyhow::bail!("{label} ({}): {}", status, truncate(&body, 400));
    }
    serde_json::from_str(&body)
        .with_context(|| format!("Failed to parse {label} response: {}", truncate(&body, 300)))
}

#[derive(Deserialize)]
struct OpenAiSegment {
    start: f64,
    end: f64,
    text: String,
}

#[derive(Deserialize)]
struct OpenAiVerbose {
    #[serde(default)]
    segments: Vec<OpenAiSegment>,
    #[serde(default)]
    text: String,
    #[serde(default)]
    duration: Option<f64>,
}

async fn openai_compatible(
    client: &reqwest::Client,
    cfg: &CloudConfig,
    audio: Vec<u8>,
    file_name: &str,
    require_timestamps: bool,
) -> Result<Vec<TranscribedSegment>> {
    let current_openai = cfg.provider.eq_ignore_ascii_case("openai")
        && (cfg.model == "gpt-transcribe" || cfg.model.starts_with("gpt-transcribe-"));
    let json_only = current_openai
        || (cfg.provider.eq_ignore_ascii_case("openai") && cfg.model.starts_with("gpt-4o-"));
    anyhow::ensure!(
        !require_timestamps || !json_only,
        "This STT model does not provide timestamps required for synchronization"
    );
    if cfg.translate_to_english && json_only {
        anyhow::bail!("OpenAI audio translation requires whisper-1");
    }
    // JSON-only models do not return a duration. Preserve the chunk's WAV
    // duration so the resulting subtitle never has a zero-length timestamp.
    let audio_duration = wav_duration_secs(&audio);
    let endpoint = if cfg.translate_to_english {
        format!("{}/audio/translations", cfg.base_url())
    } else {
        format!("{}/audio/transcriptions", cfg.base_url())
    };

    let part = reqwest::multipart::Part::bytes(audio)
        .file_name(file_name.to_string())
        .mime_str("audio/wav")?;

    let mut form = reqwest::multipart::Form::new()
        .text("model", compatible_audio_model(cfg))
        .part("file", part);
    if !current_openai {
        form = form.text(
            "response_format",
            if json_only { "json" } else { "verbose_json" },
        );
    }

    if !json_only && !cfg.translate_to_english {
        form = form.text("timestamp_granularities[]", "segment");
    }

    if !cfg.translate_to_english
        && let Some(lang) = cfg.language.as_ref().filter(|l| l.as_str() != "auto")
    {
        form = form.text(
            if current_openai {
                "languages[]"
            } else {
                "language"
            },
            lang.clone(),
        );
    }

    let request = client.post(&endpoint);
    let request = if cfg.api_key.trim().is_empty() {
        request
    } else {
        request.bearer_auth(&cfg.api_key)
    };
    let resp = request
        .multipart(form)
        .send()
        .await
        .map_err(reqwest::Error::without_url)
        .context("Cloud transcription request failed")?;

    let status = resp.status();
    let body = read_bounded_text(resp, "Transcription API").await?;
    if !status.is_success() {
        anyhow::bail!(
            "Transcription API error ({}): {}",
            status,
            truncate(&body, 400)
        );
    }

    let parsed: OpenAiVerbose = serde_json::from_str(&body).with_context(|| {
        format!(
            "Failed to parse transcription response: {}",
            truncate(&body, 300)
        )
    })?;

    if !parsed.segments.is_empty() {
        return Ok(parsed
            .segments
            .into_iter()
            .filter(|s| !s.text.trim().is_empty())
            .map(|s| TranscribedSegment {
                start_ms: (s.start * 1000.0) as i64,
                end_ms: (s.end * 1000.0) as i64,
                text: s.text.trim().to_string(),
            })
            .collect());
    }

    let text = parsed.text.trim().to_string();
    if text.is_empty() {
        return Ok(vec![]);
    }
    anyhow::ensure!(
        !require_timestamps,
        "STT response contains text without segment timestamps; select a timestamp-capable model"
    );
    let end_ms = (parsed.duration.or(audio_duration).unwrap_or(0.0) * 1000.0) as i64;
    if end_ms <= 0 {
        anyhow::bail!("Transcription returned text without usable timestamps or audio duration");
    }
    Ok(vec![TranscribedSegment {
        start_ms: 0,
        end_ms,
        text,
    }])
}

fn compatible_audio_model(cfg: &CloudConfig) -> String {
    if cfg.translate_to_english
        && cfg.provider.eq_ignore_ascii_case("groq")
        && cfg.model == "whisper-large-v3-turbo"
    {
        "whisper-large-v3".to_string()
    } else {
        cfg.model.clone()
    }
}

#[derive(Deserialize)]
struct DgResponse {
    results: Option<DgResults>,
}
#[derive(Deserialize)]
struct DgResults {
    #[serde(default)]
    utterances: Vec<DgUtterance>,
    #[serde(default)]
    channels: Vec<DgChannel>,
}
#[derive(Deserialize)]
struct DgUtterance {
    start: f64,
    end: f64,
    transcript: String,
}
#[derive(Deserialize)]
struct DgChannel {
    #[serde(default)]
    alternatives: Vec<DgAlternative>,
}
#[derive(Deserialize)]
struct DgAlternative {
    #[serde(default)]
    transcript: String,
    #[serde(default)]
    words: Vec<DgWord>,
}
#[derive(Deserialize)]
struct DgWord {
    start: f64,
    end: f64,
    #[serde(default)]
    word: String,
    #[serde(default)]
    punctuated_word: Option<String>,
}

async fn deepgram(
    client: &reqwest::Client,
    cfg: &CloudConfig,
    audio: Vec<u8>,
    require_timestamps: bool,
) -> Result<Vec<TranscribedSegment>> {
    let audio_duration = wav_duration_secs(&audio);
    let model = if cfg.model.trim().is_empty() {
        "nova-3"
    } else {
        cfg.model.trim()
    };
    let base = cfg.base_url();
    let mut url = reqwest::Url::parse(&format!("{base}/listen"))
        .with_context(|| format!("Invalid Deepgram base URL: {base}"))?;
    {
        let mut query = url.query_pairs_mut();
        query
            .append_pair("model", model)
            .append_pair("smart_format", "true")
            .append_pair("punctuate", "true")
            .append_pair("utterances", "true");
        match cfg.language.as_ref().filter(|l| l.as_str() != "auto") {
            Some(lang) => {
                query.append_pair("language", lang);
            }
            None => {
                query.append_pair("detect_language", "true");
            }
        }
    }

    let resp = client
        .post(url)
        .header("Authorization", format!("Token {}", cfg.api_key))
        .header("Content-Type", "audio/wav")
        .body(audio)
        .send()
        .await
        .map_err(reqwest::Error::without_url)
        .context("Deepgram request failed")?;

    let status = resp.status();
    let body = read_bounded_text(resp, "Deepgram API").await?;
    if !status.is_success() {
        anyhow::bail!("Deepgram API error ({}): {}", status, truncate(&body, 400));
    }

    let parsed: DgResponse = serde_json::from_str(&body).with_context(|| {
        format!(
            "Failed to parse Deepgram response: {}",
            truncate(&body, 300)
        )
    })?;
    let results = parsed
        .results
        .context("Deepgram response missing results")?;

    if !results.utterances.is_empty() {
        return Ok(results
            .utterances
            .into_iter()
            .filter(|u| !u.transcript.trim().is_empty())
            .map(|u| TranscribedSegment {
                start_ms: (u.start * 1000.0) as i64,
                end_ms: (u.end * 1000.0) as i64,
                text: u.transcript.trim().to_string(),
            })
            .collect());
    }

    if let Some(alt) = results
        .channels
        .into_iter()
        .next()
        .and_then(|c| c.alternatives.into_iter().next())
    {
        if !alt.words.is_empty() {
            let words: Vec<Word> = alt
                .words
                .into_iter()
                .map(|w| Word {
                    start_ms: (w.start * 1000.0) as i64,
                    end_ms: (w.end * 1000.0) as i64,
                    text: w.punctuated_word.unwrap_or(w.word),
                })
                .collect();
            return Ok(segments_from_words(words, 80));
        }
        let text = alt.transcript.trim().to_string();
        return wordless_fallback_segments(text, audio_duration, require_timestamps);
    }

    Ok(vec![])
}

#[derive(Deserialize)]
struct AaiUpload {
    upload_url: String,
}
#[derive(Deserialize)]
struct AaiTranscript {
    id: Option<String>,
    status: String,
    #[serde(default)]
    text: Option<String>,
    #[serde(default)]
    words: Vec<AaiWord>,
    #[serde(default)]
    error: Option<String>,
}
#[derive(Deserialize)]
struct AaiWord {
    start: i64,
    end: i64,
    text: String,
}

async fn assemblyai(
    client: &reqwest::Client,
    cfg: &CloudConfig,
    audio: Vec<u8>,
    require_timestamps: bool,
) -> Result<Vec<TranscribedSegment>> {
    let base = cfg.base_url();
    let audio_duration = wav_duration_secs(&audio);

    let up_resp = client
        .post(format!("{}/upload", base))
        .header("Authorization", &cfg.api_key)
        .header("Content-Type", "application/octet-stream")
        .body(audio)
        .send()
        .await
        .map_err(reqwest::Error::without_url)
        .context("AssemblyAI upload failed")?;
    let up: AaiUpload = read_json_checked(up_resp, "AssemblyAI upload error").await?;

    let mut create = serde_json::json!({
        "audio_url": up.upload_url,
        "punctuate": true,
        "format_text": true,
        "speech_models": assemblyai_speech_models(&cfg.model),
    });
    match cfg.language.as_ref().filter(|l| l.as_str() != "auto") {
        Some(lang) => create["language_code"] = serde_json::Value::String(lang.clone()),
        None => create["language_detection"] = serde_json::Value::Bool(true),
    }

    let created_resp = client
        .post(format!("{}/transcript", base))
        .header("Authorization", &cfg.api_key)
        .json(&create)
        .send()
        .await
        .map_err(reqwest::Error::without_url)
        .context("AssemblyAI create transcript failed")?;
    let created: AaiTranscript =
        read_json_checked(created_resp, "AssemblyAI create transcript error").await?;

    let id = created.id.context("AssemblyAI transcript id missing")?;

    let deadline = tokio::time::Instant::now() + std::time::Duration::from_secs(900);
    loop {
        let now = tokio::time::Instant::now();
        if now >= deadline {
            anyhow::bail!("AssemblyAI transcription timed out after 15 minutes");
        }
        let sleep_dur =
            std::time::Duration::from_secs(3).min(deadline.saturating_duration_since(now));
        tokio::time::sleep(sleep_dur).await;
        let remaining = deadline.saturating_duration_since(tokio::time::Instant::now());
        if remaining.is_zero() {
            anyhow::bail!("AssemblyAI transcription timed out after 15 minutes");
        }
        let poll_resp = client
            .get(format!("{}/transcript/{}", base, id))
            .header("Authorization", &cfg.api_key)
            .timeout(remaining)
            .send()
            .await
            .map_err(reqwest::Error::without_url)
            .context("AssemblyAI poll failed")?;
        let poll: AaiTranscript = read_json_checked(poll_resp, "AssemblyAI poll error").await?;

        match poll.status.as_str() {
            "completed" => {
                if !poll.words.is_empty() {
                    let words: Vec<Word> = poll
                        .words
                        .into_iter()
                        .map(|w| Word {
                            start_ms: w.start,
                            end_ms: w.end,
                            text: w.text,
                        })
                        .collect();
                    return Ok(segments_from_words(words, 80));
                }
                let text = poll.text.unwrap_or_default().trim().to_string();
                return wordless_fallback_segments(text, audio_duration, require_timestamps);
            }
            "error" => anyhow::bail!(
                "AssemblyAI transcription error: {}",
                poll.error.unwrap_or_else(|| "unknown".to_string())
            ),
            _ => {}
        }
    }
}

fn assemblyai_speech_models(model: &str) -> Vec<&'static str> {
    match model.trim() {
        "universal-2" => vec!["universal-2"],
        _ => vec!["universal-3-pro", "universal-2"],
    }
}

struct Word {
    start_ms: i64,
    end_ms: i64,
    text: String,
}

fn segments_from_words(words: Vec<Word>, max_chars: usize) -> Vec<TranscribedSegment> {
    let mut segments = Vec::new();
    let mut cur_text = String::new();
    let mut cur_start: Option<i64> = None;
    let mut cur_end = 0i64;

    for w in words {
        let token = w.text.trim();
        if token.is_empty() {
            continue;
        }
        if cur_start.is_none() {
            cur_start = Some(w.start_ms);
        }
        if !cur_text.is_empty() {
            cur_text.push(' ');
        }
        cur_text.push_str(token);
        cur_end = w.end_ms;

        let ends_sentence = token.ends_with('.')
            || token.ends_with('!')
            || token.ends_with('?')
            || token.ends_with('…');

        if ends_sentence || cur_text.chars().count() >= max_chars {
            segments.push(TranscribedSegment {
                start_ms: cur_start.unwrap_or(0),
                end_ms: cur_end,
                text: cur_text.trim().to_string(),
            });
            cur_text.clear();
            cur_start = None;
        }
    }

    if !cur_text.trim().is_empty() {
        segments.push(TranscribedSegment {
            start_ms: cur_start.unwrap_or(0),
            end_ms: cur_end,
            text: cur_text.trim().to_string(),
        });
    }

    segments
}

fn truncate(s: &str, n: usize) -> &str {
    if s.len() <= n {
        s
    } else {
        &s[..s.char_indices().nth(n).map(|(i, _)| i).unwrap_or(s.len())]
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fallible_cloud_client_constructor_and_compatibility_wrapper_work() {
        assert!(try_default_client().is_ok());
        let _legacy_client = default_client();
    }

    // Real loopback HTTP requests: validate multipart/auth/paths without keys,
    // network availability or billable inference.
    fn mock_server(
        responses: Vec<(u16, String)>,
    ) -> (String, std::thread::JoinHandle<Vec<String>>) {
        use std::io::{Read, Write};
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let url = format!("http://{}", listener.local_addr().unwrap());
        let handle = std::thread::spawn(move || {
            let mut requests = Vec::new();
            for (status, body) in responses {
                let (mut stream, _) = listener.accept().unwrap();
                stream
                    .set_read_timeout(Some(std::time::Duration::from_secs(10)))
                    .unwrap();
                let mut request = Vec::new();
                let mut buffer = [0; 4096];
                loop {
                    let n = stream.read(&mut buffer).unwrap();
                    if n == 0 {
                        break;
                    }
                    request.extend_from_slice(&buffer[..n]);
                    if let Some(end) = request.windows(4).position(|w| w == b"\r\n\r\n") {
                        let headers = String::from_utf8_lossy(&request[..end]).to_lowercase();
                        let len = headers
                            .lines()
                            .find_map(|line| line.strip_prefix("content-length: "))
                            .and_then(|v| v.parse::<usize>().ok())
                            .unwrap_or(0);
                        if request.len() >= end + 4 + len {
                            break;
                        }
                    }
                }
                requests.push(String::from_utf8_lossy(&request).to_string());
                write!(stream, "HTTP/1.1 {status} OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}", body.len()).unwrap();
            }
            requests
        });
        (url, handle)
    }

    fn config(provider: &str, url: String, model: &str) -> CloudConfig {
        CloudConfig {
            provider: provider.into(),
            api_key: "test-key".into(),
            api_url: Some(url),
            model: model.into(),
            language: Some("it".into()),
            translate_to_english: false,
        }
    }

    fn wav() -> Vec<u8> {
        let mut cursor = std::io::Cursor::new(Vec::new());
        {
            let mut writer = hound::WavWriter::new(
                &mut cursor,
                hound::WavSpec {
                    channels: 1,
                    sample_rate: 16000,
                    bits_per_sample: 16,
                    sample_format: hound::SampleFormat::Int,
                },
            )
            .unwrap();
            for _ in 0..16000 {
                writer.write_sample(0i16).unwrap();
            }
            writer.finalize().unwrap();
        }
        cursor.into_inner()
    }

    #[tokio::test]
    async fn cloud_clients_do_not_forward_uploads_or_keys_across_origins() {
        use tokio::io::{AsyncReadExt, AsyncWriteExt};
        let destination = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let target = destination.local_addr().unwrap();
        let origin = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let address = origin.local_addr().unwrap();
        let task = tokio::spawn(async move {
            let (mut stream, _) = origin.accept().await.unwrap();
            let mut bytes = [0u8; 4096];
            assert!(stream.read(&mut bytes).await.unwrap() > 0);
            stream.write_all(format!("HTTP/1.1 307 Redirect\r\nLocation: http://{target}/upload\r\nContent-Length: 0\r\n\r\n").as_bytes()).await.unwrap();
        });
        let response = tokio::time::timeout(
            std::time::Duration::from_secs(2),
            default_client()
                .post(format!("http://{address}/upload"))
                .header("x-api-key", "private-key")
                .body("private audio")
                .send(),
        )
        .await
        .expect("cross-origin redirect must not be followed")
        .unwrap();
        assert_eq!(response.status(), reqwest::StatusCode::TEMPORARY_REDIRECT);
        task.await.unwrap();
        assert!(
            tokio::time::timeout(std::time::Duration::from_millis(100), destination.accept())
                .await
                .is_err()
        );
    }

    #[tokio::test]
    async fn custom_server_without_key_omits_authorization_header() {
        let (url, server) = mock_server(vec![(
            200,
            r#"{"segments":[{"start":0,"end":1,"text":"Hello"}]}"#.into(),
        )]);
        let mut cfg = config("custom", url, "speech-model");
        cfg.api_key.clear();
        let segments = transcribe_chunk(&default_client(), &cfg, wav(), "audio.wav")
            .await
            .unwrap();
        assert_eq!(segments[0].text, "Hello");
        let request = &server.join().unwrap()[0];
        assert!(request.starts_with("POST /audio/transcriptions "));
        assert!(!request.to_lowercase().contains("authorization:"));
    }

    #[tokio::test]
    async fn alignment_rejects_synthetic_timing_but_accepts_real_segments() {
        let (url, server) = mock_server(vec![
            (200, r#"{"text":"Hello", "duration":1}"#.into()),
            (
                200,
                r#"{"segments":[{"start":0.2,"end":0.8,"text":"Hello"}]}"#.into(),
            ),
        ]);
        let cfg = config("custom", url, "timestamp-model");
        let error = transcribe_timed_chunk(&default_client(), &cfg, wav())
            .await
            .unwrap_err();
        assert!(error.to_string().contains("without segment timestamps"));
        let segments = transcribe_timed_chunk(&default_client(), &cfg, wav())
            .await
            .unwrap();
        assert_eq!((segments[0].start_ms, segments[0].end_ms), (200, 800));
        assert_eq!(server.join().unwrap().len(), 2);
    }

    #[tokio::test]
    async fn alignment_rejects_text_only_models_before_upload() {
        for model in [
            "gpt-4o-transcribe",
            "gpt-transcribe",
            "gpt-transcribe-2026-08-26",
        ] {
            let cfg = config("openai", "http://127.0.0.1:1".into(), model);
            let error = transcribe_timed_chunk(&default_client(), &cfg, wav())
                .await
                .unwrap_err();
            assert!(error.to_string().contains("does not provide timestamps"));
        }
    }

    #[tokio::test]
    async fn openai_json_model_uses_chunk_duration_and_no_whisper_parameters() {
        let (url, server) = mock_server(vec![(200, r#"{"text":"Ciao"}"#.into())]);
        let segments = transcribe_chunk(
            &default_client(),
            &config("openai", url, "gpt-4o-mini-transcribe"),
            wav(),
            "audio.wav",
        )
        .await
        .unwrap();
        assert_eq!(segments[0].end_ms, 1000);
        let request = &server.join().unwrap()[0];
        assert!(request.starts_with("POST /audio/transcriptions "));
        assert!(
            request
                .to_lowercase()
                .contains("authorization: bearer test-key")
        );
        assert!(request.contains("name=\"response_format\"\r\n\r\njson"));
        assert!(!request.contains("timestamp_granularities"));
    }

    #[tokio::test]
    async fn current_openai_transcription_uses_languages_and_its_default_json_format() {
        let (url, server) = mock_server(vec![(
            200,
            r#"{"text":"Ciao","languages":[{"code":"it"}]}"#.into(),
        )]);
        let mut cfg = config("openai", url, "gpt-transcribe");
        cfg.language = Some("it".into());
        let segments = transcribe_chunk(&default_client(), &cfg, wav(), "audio.wav")
            .await
            .unwrap();
        assert_eq!(segments[0].end_ms, 1000);
        assert_eq!(segments[0].text, "Ciao");
        let request = &server.join().unwrap()[0];
        assert!(request.starts_with("POST /audio/transcriptions "));
        assert!(request.contains("name=\"languages[]\"\r\n\r\nit"));
        assert!(!request.contains("name=\"language\""));
        assert!(!request.contains("response_format"));
        assert!(!request.contains("timestamp_granularities"));
        cfg.api_url = Some("http://127.0.0.1:1".into());
        cfg.translate_to_english = true;
        let error = transcribe_chunk(&default_client(), &cfg, wav(), "audio.wav")
            .await
            .unwrap_err();
        assert!(error.to_string().contains("requires whisper-1"));
    }

    #[tokio::test]
    async fn groq_segments_and_translation_model_are_preserved() {
        let (url, server) = mock_server(vec![(
            200,
            r#"{"segments":[{"start":0.1,"end":0.8,"text":" Hello "}]}"#.into(),
        )]);
        let mut cfg = config("groq", url, "whisper-large-v3-turbo");
        cfg.translate_to_english = true;
        let segments = transcribe_chunk(&default_client(), &cfg, wav(), "audio.wav")
            .await
            .unwrap();
        assert_eq!((segments[0].start_ms, segments[0].end_ms), (100, 800));
        let request = &server.join().unwrap()[0];
        assert!(request.starts_with("POST /audio/translations "));
        assert!(request.contains("whisper-large-v3"));
        assert!(!request.contains("whisper-large-v3-turbo"));
    }

    #[tokio::test]
    async fn deepgram_contract() {
        let (url, server) = mock_server(vec![(
            200,
            r#"{"results":{"utterances":[{"start":0.1,"end":0.8,"transcript":"Ciao"}]}}"#.into(),
        )]);
        let segments = transcribe_chunk(
            &default_client(),
            &config("deepgram", url, "nova-3"),
            wav(),
            "audio.wav",
        )
        .await
        .unwrap();
        assert_eq!(segments[0].text, "Ciao");
        let request = &server.join().unwrap()[0];
        assert!(request.starts_with("POST /listen?"));
        assert!(request.contains("language=it"));
        assert!(
            request
                .to_lowercase()
                .contains("authorization: token test-key")
        );
    }

    #[tokio::test]
    async fn assemblyai_upload_create_poll_contract() {
        let (url, server) = mock_server(vec![
            (200, r#"{"upload_url":"https://example.test/audio"}"#.into()),
            (200, r#"{"id":"test-id","status":"queued"}"#.into()),
            (
                200,
                r#"{"status":"completed","words":[{"start":100,"end":800,"text":"Ciao."}]}"#.into(),
            ),
        ]);
        let segments = transcribe_chunk(
            &default_client(),
            &config("assemblyai", url, "universal-2"),
            wav(),
            "audio.wav",
        )
        .await
        .unwrap();
        assert_eq!(segments[0].end_ms, 800);
        let requests = server.join().unwrap();
        assert!(requests[0].starts_with("POST /upload "));
        assert!(requests[1].starts_with("POST /transcript "));
        assert!(requests[1].contains("\"speech_models\":[\"universal-2\"]"));
        assert!(requests[2].starts_with("GET /transcript/test-id "));
    }

    #[tokio::test]
    async fn authentication_errors_are_not_empty_successes() {
        let (url, server) = mock_server(vec![(401, r#"{"error":"bad key"}"#.into())]);
        let error = transcribe_chunk(
            &default_client(),
            &config("openai", url, "whisper-1"),
            wav(),
            "audio.wav",
        )
        .await
        .unwrap_err();
        assert!(error.to_string().contains("401"));
        server.join().unwrap();
    }

    #[test]
    fn assemblyai_defaults_to_current_model_with_fallback() {
        assert_eq!(
            assemblyai_speech_models(""),
            vec!["universal-3-pro", "universal-2"]
        );
        assert_eq!(
            assemblyai_speech_models("universal-3-pro"),
            vec!["universal-3-pro", "universal-2"]
        );
    }

    #[test]
    fn assemblyai_can_pin_universal_2() {
        assert_eq!(assemblyai_speech_models("universal-2"), vec!["universal-2"]);
    }

    #[test]
    fn groq_translation_uses_the_model_that_supports_translation() {
        let cfg = CloudConfig {
            provider: "groq".into(),
            api_key: String::new(),
            api_url: None,
            model: "whisper-large-v3-turbo".into(),
            language: None,
            translate_to_english: true,
        };
        assert_eq!(compatible_audio_model(&cfg), "whisper-large-v3");
    }

    #[tokio::test]
    async fn wordless_deepgram_and_assemblyai_reject_timed_alignment_and_preserve_chunk_duration() {
        let (url, server) = mock_server(vec![
            (
                200,
                r#"{"results":{"channels":[{"alternatives":[{"transcript":"No words","words":[]}]}]}}"#.into(),
            ),
            (
                200,
                r#"{"results":{"channels":[{"alternatives":[{"transcript":"No words","words":[]}]}]}}"#.into(),
            ),
        ]);
        let timed_err = transcribe_timed_chunk(
            &default_client(),
            &config("deepgram", url.clone(), "nova-3"),
            wav(),
        )
        .await
        .unwrap_err();
        assert!(
            timed_err.to_string().contains("word timestamps"),
            "{timed_err}"
        );

        let chunk_segs = transcribe_chunk(
            &default_client(),
            &config("deepgram", url, "nova-3"),
            wav(),
            "audio.wav",
        )
        .await
        .unwrap();
        assert_eq!(chunk_segs.len(), 1);
        assert_eq!((chunk_segs[0].start_ms, chunk_segs[0].end_ms), (0, 1000));
        server.join().unwrap();

        let (aai_url, aai_server) = mock_server(vec![(400, r#"{"error":"bad audio"}"#.into())]);
        let aai_err = transcribe_chunk(
            &default_client(),
            &config("assemblyai", aai_url, "universal-2"),
            wav(),
            "audio.wav",
        )
        .await
        .unwrap_err();
        assert!(aai_err.to_string().contains("bad audio"), "{aai_err}");
        aai_server.join().unwrap();
    }

    #[test]
    fn cloud_config_debug_redacts_api_key() {
        let cfg = config("openai", "https://api.openai.com/v1".into(), "whisper-1");
        let debug = format!("{cfg:?}");
        assert!(!debug.contains("test-key"));
        assert!(debug.contains("[REDACTED]"));
    }

    #[test]
    fn segments_from_words_counts_unicode_characters() {
        let words: Vec<Word> = (0..10)
            .map(|idx| Word {
                start_ms: idx * 100,
                end_ms: (idx + 1) * 100,
                text: "你".into(),
            })
            .collect();
        // 10 CJK chars + 9 spaces = 19 chars (< 25 chars), even though bytes > 25.
        let segs = segments_from_words(words, 25);
        assert_eq!(segs.len(), 1);
    }

    #[tokio::test]
    async fn deepgram_url_encodes_query_parameters() {
        let (url, server) = mock_server(vec![(
            200,
            r#"{"results":{"utterances":[{"start":0.1,"end":0.8,"transcript":"Ok"}]}}"#.into(),
        )]);
        let mut cfg = config("deepgram", url, "nova-3&evil=1");
        cfg.language = Some("zh-TW&detect=false".into());
        let segments = transcribe_chunk(&default_client(), &cfg, wav(), "audio.wav")
            .await
            .unwrap();
        assert_eq!(segments[0].text, "Ok");
        let request = &server.join().unwrap()[0];
        let request_line = request.lines().next().unwrap();
        assert!(
            request_line.contains("model=nova-3%26evil%3D1"),
            "{request_line}"
        );
        assert!(
            request_line.contains("language=zh-TW%26detect%3Dfalse"),
            "{request_line}"
        );
    }
}
