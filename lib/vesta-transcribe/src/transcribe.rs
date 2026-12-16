use anyhow::Result;
use serde::{Deserialize, Serialize};
use std::collections::{HashMap, HashSet};
use tokio_util::sync::CancellationToken;
use whisper_rs::WhisperContext;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TranscribedSegment {
    pub start_ms: i64,
    pub end_ms: i64,
    pub text: String,
}

/// Raw UTF-8 token bytes and Whisper's measured onset (milliseconds).
#[derive(Debug, Clone)]
pub struct TimedToken {
    pub bytes: Vec<u8>,
    pub start_ms: i64,
}
pub type TokenCallback = std::sync::Arc<dyn Fn(i64, Vec<TimedToken>) + Send + Sync + 'static>;

pub type SegmentCallback = std::sync::Arc<dyn Fn(i64, i64, &str) + Send + Sync + 'static>;

#[derive(Default)]
pub struct TranscribeOptions {
    pub language: Option<String>,
    pub translate_to_english: bool,
    pub n_threads: Option<usize>,
    pub word_timestamps: bool,
    pub max_segment_length: Option<u32>,
    /// Beam width for beam-search decoding. `None` (or `Some(1)`) keeps the
    /// default greedy decoder; `Some(5)` is whisper.cpp's "quality" setting
    pub beam_size: Option<u32>,

    /// Model-free alternative. Takes precedence over vad_model_path for direct callers.
    pub webrtc_vad: bool,
    pub vad_model_path: Option<std::path::PathBuf>,
    pub segment_callback: Option<SegmentCallback>,
    pub token_callback: Option<TokenCallback>,
    /// Disables feeding previous decoder tokens as context across independent audio clips.
    pub no_context: bool,
    /// Disables Whisper's multi-temperature fallback loop (`temperature_inc = 0.0`).
    pub single_temperature: bool,
    /// Suppresses non-speech tokens (music notes, sound-effect tags).
    pub suppress_nst: bool,
    /// Splits segments on word boundaries when `max_segment_length` or token timestamps are active.
    pub split_on_word: bool,
}

impl std::fmt::Debug for TranscribeOptions {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("TranscribeOptions")
            .field("language", &self.language)
            .field("translate_to_english", &self.translate_to_english)
            .field("n_threads", &self.n_threads)
            .field("word_timestamps", &self.word_timestamps)
            .field("max_segment_length", &self.max_segment_length)
            .field("beam_size", &self.beam_size)
            .field("webrtc_vad", &self.webrtc_vad)
            .field("vad_model_path", &self.vad_model_path)
            .field(
                "segment_callback",
                &self.segment_callback.as_ref().map(|_| "Some(Fn)"),
            )
            .field("no_context", &self.no_context)
            .field("single_temperature", &self.single_temperature)
            .field("suppress_nst", &self.suppress_nst)
            .field("split_on_word", &self.split_on_word)
            .finish()
    }
}

impl Clone for TranscribeOptions {
    fn clone(&self) -> Self {
        Self {
            language: self.language.clone(),
            translate_to_english: self.translate_to_english,
            n_threads: self.n_threads,
            word_timestamps: self.word_timestamps,
            max_segment_length: self.max_segment_length,
            beam_size: self.beam_size,
            webrtc_vad: self.webrtc_vad,
            vad_model_path: self.vad_model_path.clone(),
            segment_callback: self.segment_callback.clone(),
            token_callback: self.token_callback.clone(),
            no_context: self.no_context,
            single_temperature: self.single_temperature,
            suppress_nst: self.suppress_nst,
            split_on_word: self.split_on_word,
        }
    }
}

/// Default worker count for whisper.cpp: the *physical* cores, capped at 8.
///
/// GGML's matrix kernels are memory-bandwidth-bound: SMT/hyper-threads add
/// contention without extra memory bandwidth, so using logical core count
/// hurts throughput rather than helping it.
pub fn default_n_threads() -> usize {
    num_cpus::get_physical()
        .clamp(1, 8)
        .min(vesta_resources::capacity())
}

pub fn transcribe_full(
    ctx: &WhisperContext,
    audio_data: &[f32],
    options: &TranscribeOptions,
    cancel_token: Option<&CancellationToken>,
) -> Result<(Vec<TranscribedSegment>, Option<String>)> {
    let mut state = ctx
        .create_state()
        .map_err(|e| anyhow::anyhow!("Failed to create Whisper state: {:?}", e))?;
    transcribe_full_with_state(&mut state, audio_data, options, cancel_token)
}

/// Runs full transcription using a caller-owned [`whisper_rs::WhisperState`],
/// avoiding repeated KV-cache and compute-buffer allocations across multiple clips.
pub fn transcribe_full_with_state(
    state: &mut whisper_rs::WhisperState,
    audio_data: &[f32],
    options: &TranscribeOptions,
    cancel_token: Option<&CancellationToken>,
) -> Result<(Vec<TranscribedSegment>, Option<String>)> {
    let spans = if options.webrtc_vad {
        crate::webrtc::speech_spans(audio_data, VAD_PAD_MS, VAD_MERGE_GAP_MS, cancel_token)?
    } else if let Some(ref path) = options.vad_model_path {
        vad_speech_spans(path, audio_data, options, cancel_token)?
    } else {
        return transcribe_span(state, audio_data, options, 0, cancel_token);
    };
    let mut segments = Vec::new();
    let mut detected_language = None;

    for span in spans {
        if let Some(token) = cancel_token
            && token.is_cancelled()
        {
            anyhow::bail!("Transcription cancelled");
        }

        let offset_ms = (span.start / (SAMPLE_RATE / 1000)) as i64;
        let (mut span_segments, span_language) =
            transcribe_span(state, &audio_data[span], options, offset_ms, cancel_token)?;
        detected_language = detected_language.or(span_language);
        segments.append(&mut span_segments);
    }

    Ok((segments, detected_language))
}

// Whisper may return a backend error when its abort callback stops inference.
// Check our cancellation request before reporting that native error to the user.
fn check_inference_result(
    result: std::result::Result<(), whisper_rs::WhisperError>,
    cancel_token: Option<&CancellationToken>,
) -> Result<()> {
    if cancel_token.is_some_and(CancellationToken::is_cancelled) {
        anyhow::bail!("Transcription cancelled");
    }
    result.map_err(|error| anyhow::anyhow!("Whisper transcription failed: {error:?}"))
}

fn transcribe_span(
    state: &mut whisper_rs::WhisperState,
    audio_data: &[f32],
    options: &TranscribeOptions,
    offset_ms: i64,
    cancel_token: Option<&CancellationToken>,
) -> Result<(Vec<TranscribedSegment>, Option<String>)> {
    let strategy = match options.beam_size {
        Some(beam_size @ 2..) => whisper_rs::SamplingStrategy::BeamSearch {
            beam_size: beam_size as i32,
            patience: -1.0,
        },
        _ => whisper_rs::SamplingStrategy::Greedy { best_of: 1 },
    };
    let mut params = whisper_rs::FullParams::new(strategy);

    if let Some(ref lang) = options.language {
        if lang != "auto" {
            params.set_language(Some(lang));
        } else {
            params.set_language(None);
        }
    } else {
        params.set_language(None);
    }

    params.set_translate(options.translate_to_english);

    let threads = options.n_threads.unwrap_or_else(default_n_threads);
    params.set_n_threads(threads as i32);

    params.set_print_progress(false);
    params.set_print_realtime(false);
    params.set_print_special(false);
    params.set_print_timestamps(false);
    params.set_token_timestamps(options.word_timestamps);
    if options.no_context {
        params.set_no_context(true);
    }
    if options.single_temperature {
        params.set_temperature_inc(0.0);
    }
    if options.suppress_nst {
        params.set_suppress_nst(true);
    }
    if options.split_on_word {
        params.set_split_on_word(true);
    }

    if let Some(max_len) = options.max_segment_length
        && max_len > 0
    {
        params.set_max_len(max_len as i32);
    }

    if let Some(ref cb) = options.segment_callback {
        let cb = cb.clone();
        params.set_segment_callback_safe(move |data: whisper_rs::SegmentCallbackData| {
            cb(
                offset_ms + data.start_timestamp * 10,
                offset_ms + data.end_timestamp * 10,
                &data.text,
            );
        });
    }

    if let Some(token) = cancel_token {
        if token.is_cancelled() {
            anyhow::bail!("Transcription cancelled");
        }

        unsafe extern "C" fn whisper_abort_callback(user_data: *mut std::ffi::c_void) -> bool {
            if user_data.is_null() {
                return false;
            }
            let token = unsafe { &*(user_data as *const tokio_util::sync::CancellationToken) };
            token.is_cancelled()
        }
        // `full` invokes the callback synchronously and the borrowed token
        // outlives that call; CancellationToken supports concurrent reads.
        unsafe {
            params.set_abort_callback(Some(whisper_abort_callback));
            params.set_abort_callback_user_data(
                token as *const tokio_util::sync::CancellationToken as *mut std::ffi::c_void,
            );
        }
    }

    let inference = state.full(params, audio_data);
    check_inference_result(inference, cancel_token)?;

    let detected_language = {
        let lang_id = state.full_lang_id_from_state();
        if lang_id >= 0 {
            whisper_rs::get_lang_str(lang_id).map(|s| s.to_string())
        } else {
            None
        }
    };

    let n_segments = state.full_n_segments();
    let mut segments = Vec::with_capacity(n_segments as usize);

    for i in 0..n_segments {
        let seg = match state.get_segment(i) {
            Some(s) => s,
            None => continue,
        };

        let text = match seg.to_str() {
            Ok(s) => s.trim().to_string(),
            Err(_) => continue,
        };

        if text.is_empty() {
            continue;
        }

        if options.word_timestamps
            && let Some(callback) = &options.token_callback
        {
            let mut tokens = Vec::new();
            for index in 0..seg.n_tokens() {
                let Some(token) = seg.get_token(index) else {
                    tokens.clear();
                    break;
                };
                let Ok(bytes) = token.to_bytes() else {
                    tokens.clear();
                    break;
                };
                if bytes.starts_with(b"<|") {
                    continue;
                }
                let data = token.token_data();
                // A missing lexical token must invalidate timing for this segment;
                // dropping it could fabricate a contiguous phrase match.
                if data.t0 < seg.start_timestamp()
                    || data.t0 > seg.end_timestamp()
                    || data.t1 < data.t0
                {
                    tokens.clear();
                    break;
                }
                tokens.push(TimedToken {
                    bytes: bytes.to_vec(),
                    start_ms: offset_ms + data.t0 * 10,
                });
            }
            callback(offset_ms + seg.start_timestamp() * 10, tokens);
        }

        segments.push(TranscribedSegment {
            start_ms: offset_ms + seg.start_timestamp() * 10,
            end_ms: offset_ms + seg.end_timestamp() * 10,
            text,
        });
    }

    Ok((segments, detected_language))
}

const SAMPLE_RATE: usize = 16_000;

const VAD_MERGE_GAP_MS: i64 = 2_000;

const VAD_PAD_MS: i64 = 150;

pub fn vad_speech_spans_ms(
    model_path: &std::path::Path,
    samples: &[f32],
    n_threads: usize,
    pad_ms: i64,
    merge_gap_ms: i64,
) -> Result<Vec<(i64, i64)>> {
    let mut ctx_params = whisper_rs::WhisperVadContextParams::default();
    ctx_params.set_n_threads(n_threads as i32);

    let mut vad = whisper_rs::WhisperVadContext::new(&model_path.to_string_lossy(), ctx_params)
        .map_err(|e| anyhow::anyhow!("Failed to load VAD model {}: {e:?}", model_path.display()))?;
    let detected = vad
        .segments_from_samples(whisper_rs::WhisperVadParams::default(), samples)
        .map_err(|e| anyhow::anyhow!("VAD speech detection failed: {e:?}"))?;

    let mut spans_ms: Vec<(i64, i64)> = Vec::new();
    for segment in detected {
        let start_ms = (segment.start as i64) * 10 - pad_ms;
        let end_ms = (segment.end as i64) * 10 + pad_ms;
        match spans_ms.last_mut() {
            Some((_, last_end)) if start_ms - *last_end <= merge_gap_ms => {
                *last_end = end_ms.max(*last_end);
            }
            _ => spans_ms.push((start_ms.max(0), end_ms)),
        }
    }
    Ok(spans_ms)
}

fn vad_speech_spans(
    model_path: &std::path::Path,
    samples: &[f32],
    options: &TranscribeOptions,
    cancel_token: Option<&CancellationToken>,
) -> Result<Vec<std::ops::Range<usize>>> {
    if cancel_token.is_some_and(CancellationToken::is_cancelled) {
        anyhow::bail!("Transcription cancelled");
    }
    let spans_ms = vad_speech_spans_ms(
        model_path,
        samples,
        options.n_threads.unwrap_or_else(default_n_threads),
        VAD_PAD_MS,
        VAD_MERGE_GAP_MS,
    )?;
    if cancel_token.is_some_and(CancellationToken::is_cancelled) {
        anyhow::bail!("Transcription cancelled");
    }

    Ok(spans_ms_to_sample_ranges(&spans_ms, samples.len()))
}

fn spans_ms_to_sample_ranges(
    spans_ms: &[(i64, i64)],
    sample_len: usize,
) -> Vec<std::ops::Range<usize>> {
    let per_ms = SAMPLE_RATE / 1000;
    spans_ms
        .iter()
        .map(|&(start_ms, end_ms)| {
            let end = end_ms
                .max(0)
                .saturating_mul(per_ms as i64)
                .min(sample_len as i64) as usize;
            let start = start_ms
                .max(0)
                .saturating_mul(per_ms as i64)
                .min(end as i64) as usize;
            start..end
        })
        .filter(|span| !span.is_empty())
        .collect()
}

#[derive(Debug, Clone)]
pub struct NormalizedText {
    pub raw: String,
    pub norm: String,
    pub tokens: Vec<String>,
    pub token_set: HashSet<String>,
    pub chars: Vec<char>,
}

impl NormalizedText {
    pub fn new(text: &str) -> Self {
        let norm = normalize_text(text);
        let tokens: Vec<String> = norm
            .split_whitespace()
            .filter(|token| token.len() > 1)
            .map(str::to_string)
            .collect();
        let token_set: HashSet<String> = tokens.iter().cloned().collect();
        let chars = norm.chars().collect();
        Self {
            raw: text.to_string(),
            norm,
            tokens,
            token_set,
            chars,
        }
    }

    pub fn similarity(&self, other: &Self) -> f64 {
        self.similarity_with_min_threshold(other, 0.0)
    }

    pub fn similarity_with_min_threshold(&self, other: &Self, min_threshold: f64) -> f64 {
        let token_score = token_overlap_score_precomputed(&self.tokens, &other.tokens);

        let l1 = self.chars.len();
        let l2 = other.chars.len();
        if l1 == 0 || l2 == 0 {
            return token_score * 0.7;
        }

        if min_threshold > 0.0 {
            let max_l = l1.max(l2) as f64;
            let diff_l = (l1 as f64 - l2 as f64).abs();
            let max_char_score = (1.0 - diff_l / max_l).max(0.0);
            if token_score * 0.7 + max_char_score * 0.3 < min_threshold {
                return token_score * 0.7 + max_char_score * 0.3;
            }
        }

        let char_score = char_similarity_precomputed(&self.chars, &other.chars);
        token_score * 0.7 + char_score * 0.3
    }
}

pub fn text_similarity(left: &str, right: &str) -> f64 {
    let left_norm = NormalizedText::new(left);
    let right_norm = NormalizedText::new(right);
    left_norm.similarity(&right_norm)
}

pub fn token_overlap_score_precomputed(left_tokens: &[String], right_tokens: &[String]) -> f64 {
    if left_tokens.is_empty() || right_tokens.is_empty() {
        return 0.0;
    }

    let (shorter, longer) = if left_tokens.len() <= right_tokens.len() {
        (left_tokens, right_tokens)
    } else {
        (right_tokens, left_tokens)
    };

    let mut remaining: HashMap<&str, usize> = HashMap::with_capacity(shorter.len());
    for token in shorter {
        *remaining.entry(token.as_str()).or_insert(0) += 1;
    }

    let mut overlap = 0usize;
    for token in longer {
        if let Some(count) = remaining.get_mut(token.as_str())
            && *count > 0
        {
            *count -= 1;
            overlap += 1;
        }
    }

    if overlap == 0 {
        return 0.0;
    }
    let overlap = overlap as f64;
    let precision = overlap / right_tokens.len() as f64;
    let recall = overlap / left_tokens.len() as f64;
    ((2.0 * precision * recall) / (precision + recall)).min(1.0)
}

pub fn char_similarity_precomputed(left_chars: &[char], right_chars: &[char]) -> f64 {
    if left_chars.is_empty() || right_chars.is_empty() {
        return 0.0;
    }

    let distance = levenshtein_distance(left_chars, right_chars) as f64;
    let max_len = left_chars.len().max(right_chars.len()) as f64;
    (1.0 - distance / max_len).max(0.0)
}

fn levenshtein_distance(left: &[char], right: &[char]) -> usize {
    if left == right {
        return 0;
    }

    // Ensure `right` is the shorter slice to minimize allocation/buffer size
    let (left, right) = if left.len() < right.len() {
        (right, left)
    } else {
        (left, right)
    };

    let r_len = right.len();
    if r_len == 0 {
        return left.len();
    }

    // Fast path: use stack-allocated buffers for typical subtitle strings (<= 255 chars)
    if r_len < 256 {
        let mut previous = [0usize; 256];
        let mut current = [0usize; 256];

        for (j, item) in previous.iter_mut().take(r_len + 1).enumerate() {
            *item = j;
        }

        for (i, &left_char) in left.iter().enumerate() {
            current[0] = i + 1;
            for (j, &right_char) in right.iter().enumerate() {
                let cost = usize::from(left_char != right_char);
                current[j + 1] = (previous[j + 1] + 1)
                    .min(current[j] + 1)
                    .min(previous[j] + cost);
            }
            previous[..=r_len].copy_from_slice(&current[..=r_len]);
        }

        previous[r_len]
    } else {
        let mut previous: Vec<usize> = (0..=r_len).collect();
        let mut current: Vec<usize> = vec![0; r_len + 1];

        for (i, &left_char) in left.iter().enumerate() {
            current[0] = i + 1;
            for (j, &right_char) in right.iter().enumerate() {
                let cost = usize::from(left_char != right_char);
                current[j + 1] = (previous[j + 1] + 1)
                    .min(current[j] + 1)
                    .min(previous[j] + cost);
            }
            std::mem::swap(&mut previous, &mut current);
        }

        previous[r_len]
    }
}

pub fn normalized_tokens(value: &str) -> Vec<String> {
    normalize_text(value)
        .split_whitespace()
        .filter(|token| token.len() > 1)
        .map(str::to_string)
        .collect()
}

pub fn normalize_text(value: &str) -> String {
    let mut result = String::with_capacity(value.len());
    let mut last_was_space = true; // Skip leading whitespace

    for ch in value.chars() {
        for low in ch.to_lowercase() {
            if low.is_alphanumeric() {
                result.push(low);
                last_was_space = false;
            } else if !last_was_space {
                result.push(' ');
                last_was_space = true;
            }
        }
    }

    if result.ends_with(' ') {
        result.pop();
    }
    result
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn native_abort_error_is_cancellation_only_when_requested() {
        let token = CancellationToken::new();
        let native_error = whisper_rs::WhisperError::GenericError(-6);
        assert!(
            check_inference_result(Err(native_error), Some(&token))
                .unwrap_err()
                .to_string()
                .contains("Whisper transcription failed")
        );
        assert!(check_inference_result(Ok(()), Some(&token)).is_ok());
        token.cancel();
        for result in [Ok(()), Err(native_error)] {
            assert_eq!(
                check_inference_result(result, Some(&token))
                    .unwrap_err()
                    .to_string(),
                "Transcription cancelled"
            );
        }
        assert!(check_inference_result(Err(native_error), None).is_err());
    }

    #[test]
    fn test_levenshtein_distance_basic() {
        let a: Vec<char> = "kitten".chars().collect();
        let b: Vec<char> = "sitting".chars().collect();
        assert_eq!(levenshtein_distance(&a, &b), 3);

        let empty: Vec<char> = Vec::new();
        assert_eq!(levenshtein_distance(&empty, &empty), 0);
        assert_eq!(levenshtein_distance(&a, &empty), a.len());
        assert_eq!(levenshtein_distance(&empty, &b), b.len());
    }

    #[test]
    fn test_levenshtein_distance_unicode_cjk_emoji() {
        let zh1: Vec<char> = "你好世界".chars().collect();
        let zh2: Vec<char> = "你好美丽的地球".chars().collect();
        // Replacing "世界" (2 chars) with "美丽的地球" (5 chars) -> 5 edits
        assert_eq!(levenshtein_distance(&zh1, &zh2), 5);

        let ja1: Vec<char> = "こんにちは".chars().collect();
        let ja2: Vec<char> = "こんばんは".chars().collect();
        assert_eq!(levenshtein_distance(&ja1, &ja2), 2);
    }

    #[test]
    fn test_levenshtein_distance_long_string_heap_path() {
        // Test strings >= 256 chars to test the heap allocation branch
        let base_pattern = "abcdefghijklmnopqrstuvwxyz0123456789";
        let str1: String = base_pattern.repeat(10); // 360 chars
        let mut str2 = str1.clone();
        str2.push_str("extra_diff");

        let chars1: Vec<char> = str1.chars().collect();
        let chars2: Vec<char> = str2.chars().collect();

        assert!(chars1.len() > 256);
        assert_eq!(levenshtein_distance(&chars1, &chars2), 10);
    }

    #[test]
    fn test_levenshtein_distance_stack_vs_heap_consistency() {
        // Exact boundary: 255 chars (stack) vs 256 chars (heap)
        let s255: Vec<char> = "a".repeat(255).chars().collect();
        let s256: Vec<char> = "a".repeat(256).chars().collect();
        assert_eq!(levenshtein_distance(&s255, &s256), 1);
    }

    #[test]
    fn test_normalize_text() {
        assert_eq!(normalize_text("  Hello,   World!  "), "hello world");
        assert_eq!(
            normalize_text("¿Cómo estás? ¡Muy bien!"),
            "cómo estás muy bien"
        );
        assert_eq!(normalize_text("你好，世界！"), "你好 世界");
        assert_eq!(normalize_text(""), "");
        assert_eq!(normalize_text("...---..."), "");
    }

    #[test]
    fn test_char_similarity_precomputed() {
        let left: Vec<char> = "abcdef".chars().collect();
        let right: Vec<char> = "abcdef".chars().collect();
        assert!((char_similarity_precomputed(&left, &right) - 1.0).abs() < 1e-6);

        let empty: Vec<char> = Vec::new();
        assert_eq!(char_similarity_precomputed(&left, &empty), 0.0);
    }

    #[test]
    fn test_token_overlap_score_precomputed() {
        let t1 = vec![
            "the".to_string(),
            "quick".to_string(),
            "brown".to_string(),
            "fox".to_string(),
        ];
        let t2 = vec![
            "the".to_string(),
            "fast".to_string(),
            "brown".to_string(),
            "fox".to_string(),
        ];
        let score = token_overlap_score_precomputed(&t1, &t2);
        assert!(score > 0.7 && score < 0.8);

        let empty: Vec<String> = Vec::new();
        assert_eq!(token_overlap_score_precomputed(&t1, &empty), 0.0);
    }

    #[test]
    fn test_normalized_text_similarity() {
        let n1 = NormalizedText::new("The quick brown fox jumps over the lazy dog.");
        let n2 = NormalizedText::new("The fast brown fox jumps over the lazy dog.");
        let sim = n1.similarity(&n2);
        assert!(sim > 0.85);

        let n3 = NormalizedText::new("Totally unrelated text about astronomy.");
        let sim_unrelated = n1.similarity(&n3);
        assert!(sim_unrelated < 0.2);
    }

    #[test]
    fn spans_ms_to_sample_ranges_clamps_negative_and_oversized_bounds() {
        let ranges = spans_ms_to_sample_ranges(&[(-200, 100), (-500, -100), (500, 5000)], 16_000);
        assert_eq!(ranges, vec![0..1600, 8000..16_000]);
        assert!(spans_ms_to_sample_ranges(&[(600, 400), (0, 0)], 16_000).is_empty());
    }

    #[test]
    fn vad_speech_spans_respects_cancellation_and_reports_missing_model() {
        let samples = vec![0.0f32; SAMPLE_RATE];
        let options = TranscribeOptions::default();

        let cancelled = CancellationToken::new();
        cancelled.cancel();
        let cancel_err = vad_speech_spans(
            std::path::Path::new("nonexistent-vad.bin"),
            &samples,
            &options,
            Some(&cancelled),
        )
        .unwrap_err();
        assert!(
            cancel_err
                .to_string()
                .to_ascii_lowercase()
                .contains("cancel")
        );

        let missing_err = vad_speech_spans(
            std::path::Path::new("nonexistent-vad.bin"),
            &samples,
            &options,
            None,
        )
        .unwrap_err();
        assert!(missing_err.to_string().contains("Failed to load VAD model"));
    }

    #[test]
    fn repeated_tokens_similarity_f1_is_bounded_by_one() {
        let repeated = ["go", "go", "go", "go"]
            .into_iter()
            .map(str::to_string)
            .collect::<Vec<_>>();
        let single = vec!["go".to_string()];

        let f1 = token_overlap_score_precomputed(&repeated, &single);
        assert!((0.0..=1.0).contains(&f1), "F1 out of range: {f1}");
        assert!(
            (f1 - 0.4).abs() < 1e-9,
            "expected 2*0.25*1/(1.25)=0.4, got {f1}"
        );
        assert_eq!(f1, token_overlap_score_precomputed(&single, &repeated));

        let n1 = NormalizedText::new("go go go go");
        let n2 = NormalizedText::new("go");
        let sim = n1.similarity(&n2);
        assert!((0.0..=1.0).contains(&sim), "similarity out of range: {sim}");
    }
}
