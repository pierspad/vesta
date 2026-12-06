#![cfg_attr(
    not(test),
    deny(clippy::unwrap_used, clippy::expect_used, clippy::panic)
)]

//! Parallel, rate-limited SRT subtitle translation and repair engine supporting
//! tiered LLM provider pools, checkpoint resumption, and cooperative cancellation.

mod scheduler;
pub use scheduler::{
    PoolEntry, TierScheduler, TranslatorPool, is_rate_limit_error, pool_concurrency,
};
mod diagnostics;
mod language_info;
pub mod pool;
mod prompts;
mod rate_limiter;
mod translator;
pub use diagnostics::{
    ProviderError, ProviderFailureKind, TranslationCancelled, TranslationDiagnostic,
};

use anyhow::{Context, Result};
use futures::stream::{self, StreamExt};
use std::collections::{HashMap, VecDeque};
use std::sync::Arc;
use std::time::Instant;
use tokio_util::sync::CancellationToken;
use vesta_parser::{SrtParser, Subtitle};

pub use pool::{
    TierEntry, build_pool, build_pool_entry, provider_allows_missing_key, provider_defaults,
    try_build_pool_entry,
};
pub use rate_limiter::{
    RateLimitConfig, RateLimiter, create_rate_limiter, create_rate_limiter_with_burst,
};
pub use translator::{ApiType, Translator, TranslatorConfig};

#[derive(Debug, Clone)]
pub struct TranslationProgress {
    pub message: String,

    pub eta_seconds: Option<f64>,

    pub current_batch: usize,

    pub total_batches: usize,

    pub batch_start: usize,

    pub batch_end: usize,
}

#[derive(Debug, Clone)]
pub struct BatchResult {
    pub success: bool,

    pub batch_number: usize,

    pub error: Option<String>,
}

#[allow(clippy::too_many_arguments)]
pub async fn translate_subtitles_async<F>(
    translators: Vec<Translator>,
    subtitles: HashMap<u32, Subtitle>,
    target_lang: &str,
    batch_size: usize,
    resume_overlap: usize,
    title_context: Option<&str>,
    output_path: &std::path::Path,
    on_progress: F,
) -> Result<HashMap<u32, Subtitle>>
where
    F: FnMut(TranslationProgress) + Send + 'static,
{
    // Delegate to the rate-limited entry point without token-bucket limiters (concurrency-only).
    translate_subtitles_with_rate_limit(
        translators,
        None,
        subtitles,
        target_lang,
        batch_size,
        resume_overlap,
        title_context,
        output_path,
        on_progress,
    )
    .await
}

/// Translates all subtitles in parallel across configured providers with optional RPM rate limiting.
///
/// # Arguments
///
/// * `translators` - Pre-configured [`Translator`] instances (one per worker/endpoint).
/// * `rate_limiters` - Optional token-bucket [`RateLimiter`] list; if `None`, only worker concurrency bounds apply.
/// * `subtitles` - Input subtitle map keyed by 1-based cue ID.
/// * `target_lang` - Target language name or code (e.g. `"Italian"`, `"it"`, `"en"`).
/// * `batch_size` - Number of cues per batch prompt.
/// * `resume_overlap` - Number of trailing cues to re-translate when resuming from a clean prefix.
/// * `title_context` - Optional media title/context string.
/// * `output_path` - Destination SRT path used for incremental atomic checkpoints.
/// * `on_progress` - Callback invoked on each progress update.
#[allow(clippy::too_many_arguments)]
pub async fn translate_subtitles_with_rate_limit<F>(
    translators: Vec<Translator>,
    rate_limiters: Option<Vec<std::sync::Arc<RateLimiter>>>,
    subtitles: HashMap<u32, Subtitle>,
    target_lang: &str,
    batch_size: usize,
    resume_overlap: usize,
    title_context: Option<&str>,
    output_path: &std::path::Path,
    on_progress: F,
) -> Result<HashMap<u32, Subtitle>>
where
    F: FnMut(TranslationProgress) + Send + 'static,
{
    let cancellation_token = CancellationToken::new();
    translate_subtitles_with_rate_limit_cancellable(
        translators,
        rate_limiters,
        subtitles,
        target_lang,
        batch_size,
        resume_overlap,
        title_context,
        output_path,
        on_progress,
        cancellation_token,
    )
    .await
}

pub fn verify_translation_completeness(
    original: &HashMap<u32, Subtitle>,
    translated: &HashMap<u32, Subtitle>,
) -> Vec<u32> {
    get_missing_or_incorrect_subtitle_ids(original, translated)
}

pub fn get_missing_or_incorrect_subtitle_ids(
    original: &HashMap<u32, Subtitle>,
    translated: &HashMap<u32, Subtitle>,
) -> Vec<u32> {
    #[inline]
    fn count_lines(s: &str) -> usize {
        let trimmed = s.trim();
        if trimmed.is_empty() {
            0
        } else {
            trimmed.bytes().filter(|&b| b == b'\n').count() + 1
        }
    }

    original
        .iter()
        .filter(|(id, original_sub)| match translated.get(id) {
            None => true,
            Some(translated_sub) => {
                count_lines(&original_sub.text) != count_lines(&translated_sub.text)
            }
        })
        .map(|(id, _)| *id)
        .collect()
}

/// Returns IDs absent from the translation, without validating existing line counts.
/// For resume/repair use [`get_missing_or_incorrect_subtitle_ids`], which also
/// includes present entries whose line counts differ from the source.
#[deprecated(note = "Use get_missing_or_incorrect_subtitle_ids instead")]
pub fn get_missing_subtitle_ids(
    original: &HashMap<u32, Subtitle>,
    translated: &HashMap<u32, Subtitle>,
) -> Vec<u32> {
    original
        .keys()
        .filter(|id| !translated.contains_key(id))
        .copied()
        .collect()
}

pub async fn repair_translation<F>(
    translators: Vec<Translator>,
    original: &HashMap<u32, Subtitle>,
    translated: &mut HashMap<u32, Subtitle>,
    missing_ids: Vec<u32>,
    target_lang: &str,
    title_context: Option<&str>,
    on_progress: F,
) -> Result<()>
where
    F: FnMut(TranslationProgress) + Send + 'static,
{
    // Delegate to the rate-limited repair entry point without token-bucket limiters.
    repair_translation_with_rate_limit(
        translators,
        None,
        original,
        translated,
        missing_ids,
        target_lang,
        title_context,
        on_progress,
    )
    .await
}

/// Repairs missing or line-count-mismatched subtitle cues individually with surrounding context
/// and optional RPM token-bucket rate limiting.
#[allow(clippy::too_many_arguments)]
pub async fn repair_translation_with_rate_limit<F>(
    translators: Vec<Translator>,
    rate_limiters: Option<Vec<std::sync::Arc<RateLimiter>>>,
    original: &HashMap<u32, Subtitle>,
    translated: &mut HashMap<u32, Subtitle>,
    missing_ids: Vec<u32>,
    target_lang: &str,
    title_context: Option<&str>,
    on_progress: F,
) -> Result<()>
where
    F: FnMut(TranslationProgress) + Send + 'static,
{
    use std::sync::Arc;
    use tokio::sync::Mutex;

    if missing_ids.is_empty() {
        return Ok(());
    }

    anyhow::ensure!(!translators.is_empty(), "No repair endpoints configured");
    anyhow::ensure!(
        rate_limiters
            .as_ref()
            .is_none_or(|limiters| !limiters.is_empty()),
        "Rate limiter list must not be empty"
    );
    let total = missing_ids.len();
    let translators_len = translators.len();

    let progress_callback = Arc::new(Mutex::new(on_progress));
    let repaired = Arc::new(Mutex::new(HashMap::new()));
    let failures = Arc::new(Mutex::new(Vec::new()));

    let rate_limiters: Option<Vec<Arc<RateLimiter>>> = rate_limiters;

    {
        let mut callback = progress_callback.lock().await;
        callback(TranslationProgress {
            message: format!(
                "Found {} missing subtitles, repairing with {} workers...",
                total, translators_len
            ),
            eta_seconds: None,
            current_batch: 0,
            total_batches: total,
            batch_start: 0,
            batch_end: 0,
        });
    }

    let timing_stats = Arc::new(Mutex::new((0.0_f64, 0_usize)));
    let start_time = Instant::now();

    // Bound in-flight futures directly; dropping this future drops requests too.
    let work_items: Vec<_> = missing_ids
        .iter()
        .enumerate()
        .filter_map(|(idx, id)| {
            original.get(id).map(|subtitle| {
                let context_text = build_repair_context(*id, original, translated);
                (idx, *id, subtitle.clone(), context_text)
            })
        })
        .collect();

    stream::iter(work_items)
        .for_each_concurrent(translators_len, |(idx, id, subtitle, context_text)| {
            let translator_idx = idx % translators_len;
            let translator = translators[translator_idx].clone();
            let rate_limiter = rate_limiters
                .as_ref()
                .map(|limiters| limiters[translator_idx % limiters.len()].clone());
            let target_lang = target_lang.to_string();
            let title_context = title_context.map(|s| s.to_string());
            let progress_callback = progress_callback.clone();
            let repaired = repaired.clone();
            let failures = failures.clone();
            let timing_stats = timing_stats.clone();

            async move {
                {
                    if let Some(ref limiter) = rate_limiter {
                        limiter.until_ready().await;
                    }

                    let task_start = Instant::now();

                    let eta = {
                        let stats = timing_stats.lock().await;
                        let (total_duration, completed) = *stats;
                        if completed > 0 {
                            let avg_duration = total_duration / completed as f64;
                            let remaining = total.saturating_sub(completed);
                            Some(avg_duration * remaining as f64)
                        } else {
                            None
                        }
                    };

                    {
                        let completed = timing_stats.lock().await.1;
                        let mut callback = progress_callback.lock().await;
                        callback(TranslationProgress {
                            message: format!(
                                "Repairing subtitle {} ({}/{}) [worker {}]",
                                id,
                                idx + 1,
                                total,
                                translator_idx + 1
                            ),
                            eta_seconds: eta,
                            current_batch: completed,
                            total_batches: total,
                            batch_start: idx + 1,
                            batch_end: total,
                        });
                    }

                    match translator
                        .translate_with_context(
                            &subtitle.text,
                            &target_lang,
                            title_context.as_deref(),
                            context_text.as_deref(),
                        )
                        .await
                    {
                        Ok(translation) => {
                            let mut new_subtitle = subtitle.clone();
                            new_subtitle.text = translation;
                            repaired.lock().await.insert(id, new_subtitle);

                            let duration = task_start.elapsed().as_secs_f64();
                            let mut stats = timing_stats.lock().await;
                            stats.0 += duration;
                            stats.1 += 1;
                        }
                        Err(e) => {
                            let completed = timing_stats.lock().await.1;
                            let mut callback = progress_callback.lock().await;
                            callback(TranslationProgress {
                                message: format!("Failed to repair subtitle {}: {}", id, e),
                                eta_seconds: None,
                                current_batch: completed,
                                total_batches: total,
                                batch_start: idx + 1,
                                batch_end: total,
                            });

                            failures.lock().await.push(format!("subtitle {id}: {e}"));
                        }
                    }
                }
            }
        })
        .await;

    let repaired_subs = repaired.lock().await;
    for (id, subtitle) in repaired_subs.iter() {
        translated.insert(*id, subtitle.clone());
    }

    let total_time = start_time.elapsed().as_secs_f64();
    let failures = failures.lock().await;
    let fixed = repaired_subs.len();
    let mut callback = progress_callback.lock().await;
    callback(TranslationProgress {
        message: format!(
            "Repair finished: fixed {} subtitles, {} failures in {:.1}s",
            fixed,
            failures.len(),
            total_time
        ),
        eta_seconds: Some(0.0),
        current_batch: total,
        total_batches: total,
        batch_start: total,
        batch_end: total,
    });

    anyhow::ensure!(
        failures.is_empty(),
        "Repair failed: {}",
        failures.join("; ")
    );
    Ok(())
}

fn build_repair_context(
    missing_id: u32,
    original: &HashMap<u32, Subtitle>,
    translated: &HashMap<u32, Subtitle>,
) -> Option<String> {
    let mut context_parts = Vec::new();

    for offset in (1..=2).rev() {
        if let Some(prev_id) = missing_id.checked_sub(offset)
            && let (Some(orig), Some(trans)) = (original.get(&prev_id), translated.get(&prev_id))
        {
            context_parts.push(format!(
                "[{}] Original: {}\nTranslated: {}",
                prev_id, orig.text, trans.text
            ));
        }
    }

    for offset in 1..=2 {
        let Some(next_id) = missing_id.checked_add(offset) else {
            continue;
        };
        if let (Some(orig), Some(trans)) = (original.get(&next_id), translated.get(&next_id)) {
            context_parts.push(format!(
                "[{}] Original: {}\nTranslated: {}",
                next_id, orig.text, trans.text
            ));
        }
    }

    if context_parts.is_empty() {
        None
    } else {
        Some(format!(
            "Context from surrounding subtitles:\n\n{}",
            context_parts.join("\n\n")
        ))
    }
}

#[allow(clippy::too_many_arguments)]
pub async fn translate_subtitles_with_rate_limit_cancellable<F>(
    translators: Vec<Translator>,
    rate_limiters: Option<Vec<std::sync::Arc<RateLimiter>>>,
    subtitles: HashMap<u32, Subtitle>,
    target_lang: &str,
    batch_size: usize,
    resume_overlap: usize,
    title_context: Option<&str>,
    output_path: &std::path::Path,
    on_progress: F,
    cancellation_token: CancellationToken,
) -> Result<HashMap<u32, Subtitle>>
where
    F: FnMut(TranslationProgress) + Send + 'static,
{
    anyhow::ensure!(
        !translators.is_empty(),
        "No translation endpoints configured"
    );
    anyhow::ensure!(
        rate_limiters
            .as_ref()
            .is_none_or(|limiters| !limiters.is_empty()),
        "Rate limiter list must not be empty"
    );
    let pool = vec![
        translators
            .into_iter()
            .enumerate()
            .map(|(index, translator)| PoolEntry {
                translator,
                rate_limiter: rate_limiters
                    .as_ref()
                    .map(|limiters| limiters[index % limiters.len()].clone()),
                max_requests: None,
                label: format!("worker {}", index + 1),
            })
            .collect(),
    ];
    translate_subtitles_tiered_cancellable(
        pool,
        subtitles,
        target_lang,
        batch_size,
        resume_overlap,
        title_context,
        output_path,
        on_progress,
        cancellation_token,
    )
    .await
}

#[allow(clippy::too_many_arguments)]
pub async fn translate_subtitles_tiered_cancellable<F>(
    pool: TranslatorPool,
    subtitles: HashMap<u32, Subtitle>,
    target_lang: &str,
    batch_size: usize,
    resume_overlap: usize,
    title_context: Option<&str>,
    output_path: &std::path::Path,
    on_progress: F,
    cancellation_token: CancellationToken,
) -> Result<HashMap<u32, Subtitle>>
where
    F: FnMut(TranslationProgress) + Send + 'static,
{
    use tokio::sync::Mutex;
    anyhow::ensure!(
        batch_size > 0,
        "Translation batch size must be greater than zero"
    );
    let cancellation_token = cancellation_token.child_token();
    let _cancel_on_drop = cancellation_token.clone().drop_guard();

    if pool.is_empty() || pool.iter().all(|t| t.is_empty()) {
        anyhow::bail!("No translation endpoints configured (empty pool)");
    }

    let total = subtitles.len();
    let total_batches = total.div_ceil(batch_size);

    let progress_callback = Arc::new(Mutex::new(on_progress));
    let translated = Arc::new(Mutex::new(HashMap::new()));
    let timing_stats = Arc::new(Mutex::new((0.0_f64, 0_usize)));

    // Sort subtitles by ascending ID.
    let mut sorted: Vec<_> = subtitles.into_iter().collect();
    sorted.sort_by_key(|(id, _)| *id);
    let subtitles_map: HashMap<u32, Subtitle> = sorted.iter().cloned().collect();

    // Resume strategy when `output_path` already exists:
    //  - Small number of gaps (`<= batch_size * 2`): skip batch phase and let per-cue repair fix them
    //  - Larger gaps: queue only batches with missing/mismatched cues (plus `resume_overlap`
    //    preceding cues) so out-of-order completed batches from concurrent workers are preserved.
    let existing = if output_path.exists() {
        SrtParser::parse_file(output_path).unwrap_or_default()
    } else {
        HashMap::new()
    };
    if !existing.is_empty() {
        *translated.lock().await = existing.clone();
    }
    let batches_to_process = compute_resume_batches(
        &sorted,
        &subtitles_map,
        &existing,
        batch_size,
        resume_overlap,
    );

    let pool = Arc::new(pool);
    let scheduler = Arc::new(Mutex::new(TierScheduler::new(&pool)));
    let queue = Arc::new(Mutex::new(batches_to_process));
    let exhausted_flag = Arc::new(Mutex::new(false));
    let concurrency = pool_concurrency(&pool);

    let mut workers = tokio::task::JoinSet::new();

    for _ in 0..concurrency {
        let pool = pool.clone();
        let scheduler = scheduler.clone();
        let queue = queue.clone();
        let translated = translated.clone();
        let progress_callback = progress_callback.clone();
        let timing_stats = timing_stats.clone();
        let exhausted_flag = exhausted_flag.clone();
        let output_path = output_path.to_path_buf();
        let target_lang = target_lang.to_string();
        let title_context = title_context.map(|s| s.to_string());
        let token = cancellation_token.clone();

        workers.spawn(async move {
            loop {
                if token.is_cancelled() {
                    return Ok::<(), anyhow::Error>(());
                }

                let next = { queue.lock().await.pop_front() };
                let Some((batch_idx, batch_data)) = next else {
                    return Ok::<(), anyhow::Error>(());
                };

                let batch_start = batch_idx * batch_size + 1;
                let batch_end = (batch_start + batch_data.len() - 1).min(total);

                let texts_with_ids: Vec<(u32, String)> = batch_data
                    .iter()
                    .map(|(id, s)| (*id, s.text.clone()))
                    .collect();

                let mut retries = 0;
                loop {
                    if token.is_cancelled() {
                        return Ok::<(), anyhow::Error>(());
                    }

                    let acquired = { scheduler.lock().await.acquire() };
                    let Some((ti, ei)) = acquired else {
                        *exhausted_flag.lock().await = true;
                        queue
                            .lock()
                            .await
                            .push_front((batch_idx, batch_data.clone()));
                        return Ok::<(), anyhow::Error>(());
                    };

                    let entry = pool[ti][ei].clone();

                    if let Some(ref limiter) = entry.rate_limiter {
                        tokio::select! {
                            _ = token.cancelled() => return Ok(()),
                            _ = limiter.until_ready() => {}
                        }
                    }

                    let eta = {
                        let (total_dur, completed) = *timing_stats.lock().await;
                        if completed > 0 {
                            let avg = total_dur / completed as f64;
                            Some(avg * total_batches.saturating_sub(completed) as f64)
                        } else {
                            None
                        }
                    };

                    {
                        let completed = timing_stats.lock().await.1;
                        let mut cb = progress_callback.lock().await;
                        cb(TranslationProgress {
                            message: format!(
                                "Batch [{}-{}]/{} via {}...",
                                batch_start, batch_end, total, entry.label
                            ),
                            eta_seconds: eta,
                            current_batch: completed,
                            total_batches,
                            batch_start,
                            batch_end,
                        });
                    }

                    let batch_start_time = Instant::now();
                    let result = tokio::select! {
                        _ = token.cancelled() => return Ok(()),
                        result = entry.translator.translate_batch(
                            &texts_with_ids, &target_lang, title_context.as_deref()
                        ) => result,
                    };

                    if token.is_cancelled() {
                        return Ok::<(), anyhow::Error>(());
                    }

                    match result {
                        Ok(translations) => {
                            {
                                let mut map = translated.clone().lock_owned().await;
                                for (id, subtitle) in &batch_data {
                                    let mut new_sub = subtitle.clone();
                                    if let Some(tr) = translations.get(id) {
                                        new_sub.text = tr.clone();
                                    }
                                    map.insert(*id, new_sub);
                                }
                                save_translation_checkpoint(output_path.clone(), map).await?;
                            }

                            let dur = batch_start_time.elapsed().as_secs_f64();
                            let completed_after = {
                                let mut stats = timing_stats.lock().await;
                                stats.0 += dur;
                                stats.1 += 1;
                                stats.1
                            };

                            let mut cb = progress_callback.lock().await;
                            cb(TranslationProgress {
                                message: format!(
                                    "Batch [{}-{}] completed ✓",
                                    batch_start, batch_end
                                ),
                                eta_seconds: eta,
                                current_batch: completed_after,
                                total_batches,
                                batch_start,
                                batch_end,
                            });
                            break;
                        }
                        Err(e) if is_rate_limit_error(&e) => {
                            scheduler.lock().await.report_exhausted(ti, ei);
                            let tier_now = scheduler.lock().await.active_tier_human();
                            let completed = timing_stats.lock().await.1;
                            let mut cb = progress_callback.lock().await;
                            cb(TranslationProgress {
                                message: format!(
                                    "{} rate-limited — failing over (tier {}) ↻",
                                    entry.label, tier_now
                                ),
                                eta_seconds: None,
                                current_batch: completed,
                                total_batches,
                                batch_start,
                                batch_end,
                            });
                        }
                        Err(e) => {
                            if retries < 2 {
                                retries += 1;
                                {
                                    let completed = timing_stats.lock().await.1;
                                    let mut cb = progress_callback.lock().await;
                                    cb(TranslationProgress {
                                        message: format!(
                                            "Batch [{}-{}] error via {}: {} (retry {}/2) ↻",
                                            batch_start, batch_end, entry.label, e, retries
                                        ),
                                        eta_seconds: None,
                                        current_batch: completed,
                                        total_batches,
                                        batch_start,
                                        batch_end,
                                    });
                                }
                                tokio::select! {
                                    _ = token.cancelled() => return Ok(()),
                                    _ = tokio::time::sleep(std::time::Duration::from_millis(
                                        500 * retries as u64,
                                    )) => {}
                                }
                            } else {
                                let completed = timing_stats.lock().await.1;
                                let mut cb = progress_callback.lock().await;
                                cb(TranslationProgress {
                                    message: format!(
                                        "Batch [{}-{}] error via {}: {} ✗",
                                        batch_start, batch_end, entry.label, e
                                    ),
                                    eta_seconds: None,
                                    current_batch: completed,
                                    total_batches,
                                    batch_start,
                                    batch_end,
                                });
                                break;
                            }
                        }
                    }
                }
            }
        });
    }

    while let Some(result) = workers.join_next().await {
        result.context("Translation worker failed")??;
    }

    if cancellation_token.is_cancelled() {
        return Err(TranslationCancelled.into());
    }

    if *exhausted_flag.lock().await {
        let completed = timing_stats.lock().await.1;
        let mut cb = progress_callback.lock().await;
        cb(TranslationProgress {
            message: "All tiers exhausted — some subtitles may be untranslated. Re-run to resume."
                .to_string(),
            eta_seconds: None,
            current_batch: completed,
            total_batches,
            batch_start: 0,
            batch_end: 0,
        });
    }

    let missing_ids = {
        let map = translated.lock().await;
        get_missing_or_incorrect_subtitle_ids(&subtitles_map, &map)
    };

    if !missing_ids.is_empty() && !cancellation_token.is_cancelled() {
        {
            let mut cb = progress_callback.lock().await;
            cb(TranslationProgress {
                message: format!(
                    "Repairing {} missing/incorrect subtitles...",
                    missing_ids.len()
                ),
                eta_seconds: None,
                current_batch: total_batches,
                total_batches,
                batch_start: 0,
                batch_end: 0,
            });
        }

        repair_missing_tiered(
            pool.clone(),
            scheduler.clone(),
            &missing_ids,
            &subtitles_map,
            &translated,
            target_lang,
            title_context.map(|s| s.to_string()),
            output_path,
            progress_callback.clone(),
            &cancellation_token,
        )
        .await?;
    }

    let result = translated.lock().await.clone();
    Ok(result)
}

async fn flush_repairs_if_needed(
    repaired_since_last_save: &mut usize,
    translated: &Arc<tokio::sync::Mutex<HashMap<u32, Subtitle>>>,
    output_path: &std::path::Path,
) -> Result<()> {
    if *repaired_since_last_save > 0 {
        let map = translated.clone().lock_owned().await;
        save_translation_checkpoint(output_path.to_path_buf(), map).await?;
        *repaired_since_last_save = 0;
    }
    Ok(())
}

#[allow(clippy::too_many_arguments)]
async fn repair_missing_tiered(
    pool: Arc<TranslatorPool>,
    scheduler: Arc<tokio::sync::Mutex<TierScheduler>>,
    missing_ids: &[u32],
    original_subtitles: &HashMap<u32, Subtitle>,
    translated: &Arc<tokio::sync::Mutex<HashMap<u32, Subtitle>>>,
    target_lang: &str,
    title_context: Option<String>,
    output_path: &std::path::Path,
    progress_callback: Arc<tokio::sync::Mutex<impl FnMut(TranslationProgress) + Send>>,
    cancellation_token: &CancellationToken,
) -> Result<()> {
    let total = missing_ids.len();
    let mut repaired_since_last_save = 0;

    'outer: for (idx, &id) in missing_ids.iter().enumerate() {
        if cancellation_token.is_cancelled() {
            flush_repairs_if_needed(&mut repaired_since_last_save, translated, output_path).await?;
            return Err(TranslationCancelled.into());
        }

        let Some(original) = original_subtitles.get(&id) else {
            continue;
        };

        let context = {
            let map = translated.lock().await;
            build_repair_context(id, original_subtitles, &map)
        };

        loop {
            if cancellation_token.is_cancelled() {
                flush_repairs_if_needed(&mut repaired_since_last_save, translated, output_path)
                    .await?;
                return Err(TranslationCancelled.into());
            }

            let acquired = { scheduler.lock().await.acquire() };
            let Some((ti, ei)) = acquired else {
                break 'outer;
            };
            let entry = pool[ti][ei].clone();

            if let Some(ref limiter) = entry.rate_limiter {
                tokio::select! {
                    _ = cancellation_token.cancelled() => {
                        flush_repairs_if_needed(&mut repaired_since_last_save, translated, output_path).await?;
                        return Err(TranslationCancelled.into());
                    }
                    _ = limiter.until_ready() => {}
                }
            }

            let result = tokio::select! {
                _ = cancellation_token.cancelled() => {
                    flush_repairs_if_needed(&mut repaired_since_last_save, translated, output_path).await?;
                    return Err(TranslationCancelled.into());
                }
                result = entry.translator.translate_with_context(
                    &original.text, target_lang, title_context.as_deref(), context.as_deref()
                ) => result,
            };
            match result {
                Ok(translation) => {
                    let mut new_sub = original.clone();
                    new_sub.text = translation;
                    let mut map = translated.clone().lock_owned().await;
                    map.insert(id, new_sub);
                    repaired_since_last_save += 1;
                    if repaired_since_last_save >= 10 {
                        save_translation_checkpoint(output_path.to_path_buf(), map).await?;
                        repaired_since_last_save = 0;
                    }
                    break;
                }
                Err(e) if is_rate_limit_error(&e) => {
                    scheduler.lock().await.report_exhausted(ti, ei);
                }
                Err(e) => {
                    let mut cb = progress_callback.lock().await;
                    cb(TranslationProgress {
                        message: format!("Repair failed for subtitle {}: {}", id, e),
                        eta_seconds: None,
                        current_batch: idx,
                        total_batches: total,
                        batch_start: id as usize,
                        batch_end: id as usize,
                    });
                    break;
                }
            }
        }
    }

    flush_repairs_if_needed(&mut repaired_since_last_save, translated, output_path).await?;

    Ok(())
}

// Keep checkpoint ordering and per-batch durability without blocking Tokio's
// async workers. The owned guard also prevents overlapping writes if the
// awaiting task is dropped while a blocking write is still finishing.
async fn save_translation_checkpoint(
    path: std::path::PathBuf,
    map: tokio::sync::OwnedMutexGuard<HashMap<u32, Subtitle>>,
) -> Result<()> {
    tokio::task::spawn_blocking(move || {
        SrtParser::save_file(path, &map).context("Failed to save translated subtitles")
    })
    .await
    .context("Translation checkpoint worker failed")?
}

fn compute_resume_batches(
    sorted: &[(u32, Subtitle)],
    subtitles_map: &HashMap<u32, Subtitle>,
    existing: &HashMap<u32, Subtitle>,
    batch_size: usize,
    resume_overlap: usize,
) -> VecDeque<(usize, Vec<(u32, Subtitle)>)> {
    if batch_size == 0 {
        return VecDeque::new();
    }
    if existing.is_empty() {
        return sorted
            .chunks(batch_size)
            .enumerate()
            .map(|(idx, chunk)| (idx, chunk.to_vec()))
            .collect();
    }
    let missing_ids: std::collections::HashSet<u32> =
        get_missing_or_incorrect_subtitle_ids(subtitles_map, existing)
            .into_iter()
            .collect();
    if missing_ids.len() <= batch_size * 2 {
        return VecDeque::new();
    }

    let mut needs_translation: Vec<bool> = sorted
        .iter()
        .map(|(id, _)| missing_ids.contains(id))
        .collect();
    if resume_overlap > 0 {
        for idx in 1..sorted.len() {
            if missing_ids.contains(&sorted[idx].0) && !missing_ids.contains(&sorted[idx - 1].0) {
                let overlap_start = idx.saturating_sub(resume_overlap);
                for flag in &mut needs_translation[overlap_start..idx] {
                    *flag = true;
                }
            }
        }
    }

    sorted
        .chunks(batch_size)
        .enumerate()
        .filter(|(batch_idx, chunk)| {
            let start = batch_idx * batch_size;
            let end = start + chunk.len();
            needs_translation[start..end].iter().any(|&needed| needed)
        })
        .map(|(batch_idx, chunk)| (batch_idx, chunk.to_vec()))
        .collect()
}

#[cfg(test)]
mod checkpoint_tests {
    use super::*;

    fn make_sub(id: u32, text: &str) -> Subtitle {
        Subtitle {
            id,
            start: vesta_parser::Timestamp {
                milliseconds: id as u64 * 1000,
            },
            end: vesta_parser::Timestamp {
                milliseconds: id as u64 * 1000 + 500,
            },
            text: text.to_string(),
        }
    }

    #[test]
    fn compute_resume_batches_handles_complete_partial_and_out_of_order_checkpoints() {
        let sorted: Vec<(u32, Subtitle)> = (1..=30)
            .map(|id| (id, make_sub(id, &format!("Source {id}"))))
            .collect();
        let subtitles_map: HashMap<u32, Subtitle> = sorted.iter().cloned().collect();
        let batch_size = 5;
        let resume_overlap = 2;

        let batch_indices = |batches: VecDeque<(usize, Vec<(u32, Subtitle)>)>| -> Vec<usize> {
            batches.into_iter().map(|(idx, _)| idx).collect()
        };

        // 1. Empty existing -> process all 6 batches
        assert_eq!(
            batch_indices(compute_resume_batches(
                &sorted,
                &subtitles_map,
                &HashMap::new(),
                batch_size,
                resume_overlap
            )),
            vec![0, 1, 2, 3, 4, 5]
        );

        // 2. Complete checkpoint -> skip all batches
        let full_existing: HashMap<u32, Subtitle> = (1..=30)
            .map(|id| (id, make_sub(id, &format!("Trad {id}"))))
            .collect();
        assert!(
            compute_resume_batches(
                &sorted,
                &subtitles_map,
                &full_existing,
                batch_size,
                resume_overlap
            )
            .is_empty()
        );

        // 3. Small scattered gaps (<= batch_size * 2) -> defer to per-cue repair
        let mut mostly_done = full_existing.clone();
        mostly_done.remove(&3);
        mostly_done.remove(&17);
        assert!(
            compute_resume_batches(
                &sorted,
                &subtitles_map,
                &mostly_done,
                batch_size,
                resume_overlap
            )
            .is_empty()
        );

        // 4. Clean 50% prefix (15 of 30 done) -> skip batches 0..2, keep batch 2 for overlap
        let half_existing: HashMap<u32, Subtitle> = (1..=15)
            .map(|id| (id, make_sub(id, &format!("Trad {id}"))))
            .collect();
        assert_eq!(
            batch_indices(compute_resume_batches(
                &sorted,
                &subtitles_map,
                &half_existing,
                batch_size,
                resume_overlap
            )),
            vec![2, 3, 4, 5]
        );

        // 5. Out-of-order concurrent checkpoint: batch 0 missing, batches 1..=3 saved, 4..=5 missing
        let out_of_order: HashMap<u32, Subtitle> = (6..=20)
            .map(|id| (id, make_sub(id, &format!("Trad {id}"))))
            .collect();
        assert_eq!(
            batch_indices(compute_resume_batches(
                &sorted,
                &subtitles_map,
                &out_of_order,
                batch_size,
                0
            )),
            vec![0, 4, 5]
        );

        // 6. Prefix with missing cue inside batch 0 -> retry batch 0 without discarding batch 1
        let mut broken_prefix = half_existing;
        broken_prefix.insert(1, make_sub(1, ""));
        assert_eq!(
            batch_indices(compute_resume_batches(
                &sorted,
                &subtitles_map,
                &broken_prefix,
                batch_size,
                resume_overlap
            )),
            vec![0, 2, 3, 4, 5]
        );
    }

    #[tokio::test(flavor = "current_thread")]
    async fn concurrent_checkpoints_preserve_all_completed_batches() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("translated.srt");
        let translated = Arc::new(tokio::sync::Mutex::new(HashMap::new()));
        let mut workers = tokio::task::JoinSet::new();
        for id in 1..=8 {
            let translated = translated.clone();
            let path = path.clone();
            workers.spawn(async move {
                let mut map = translated.lock_owned().await;
                map.insert(
                    id,
                    Subtitle {
                        id,
                        start: vesta_parser::Timestamp { milliseconds: 1000 },
                        end: vesta_parser::Timestamp { milliseconds: 2000 },
                        text: format!("Translated {id}"),
                    },
                );
                save_translation_checkpoint(path, map).await.unwrap();
            });
        }
        while let Some(result) = workers.join_next().await {
            result.unwrap();
        }
        let saved = SrtParser::parse_file(path).unwrap();
        assert_eq!(saved.len(), 8);
        for id in 1..=8 {
            assert_eq!(saved[&id].text, format!("Translated {id}"));
        }
    }

    #[tokio::test]
    async fn repair_missing_tiered_repairs_missing_entries_and_persists_checkpoint() {
        use tokio::io::{AsyncReadExt, AsyncWriteExt};

        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let url = format!("http://{}/v1", listener.local_addr().unwrap());

        let server = tokio::spawn(async move {
            for reply_text in ["Ciao due", "Ciao quattro"] {
                let (mut stream, _) = listener.accept().await.unwrap();
                let mut buf = [0u8; 8192];
                let n = stream.read(&mut buf).await.unwrap();
                assert!(n > 0);
                let body = serde_json::json!({
                    "choices": [{"message": {"role": "assistant", "content": reply_text}}]
                })
                .to_string();
                let resp = format!(
                    "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                    body.len()
                );
                stream.write_all(resp.as_bytes()).await.unwrap();
            }
        });

        let dir = tempfile::tempdir().unwrap();
        let output_path = dir.path().join("repaired.srt");

        let sub = |id: u32, text: &str| Subtitle {
            id,
            start: vesta_parser::Timestamp {
                milliseconds: u64::from(id) * 1000,
            },
            end: vesta_parser::Timestamp {
                milliseconds: u64::from(id) * 1000 + 800,
            },
            text: text.to_string(),
        };
        let originals = HashMap::from([
            (1, sub(1, "One")),
            (2, sub(2, "Two")),
            (3, sub(3, "Three")),
            (4, sub(4, "Four")),
        ]);
        let initial_translated = HashMap::from([(1, sub(1, "Uno")), (3, sub(3, "Tre"))]);

        let pool = Arc::new(vec![vec![PoolEntry {
            translator: Translator::new(TranslatorConfig {
                api_type: ApiType::Local,
                api_key: None,
                base_url: url,
                model: "test-model".to_string(),
            }),
            rate_limiter: None,
            max_requests: Some(4),
            label: "mock-local".to_string(),
        }]]);
        let scheduler = Arc::new(tokio::sync::Mutex::new(TierScheduler::new(&pool)));
        let translated = Arc::new(tokio::sync::Mutex::new(initial_translated));
        let progress = Arc::new(tokio::sync::Mutex::new(|_: TranslationProgress| {}));
        let cancel = CancellationToken::new();

        repair_missing_tiered(
            pool,
            scheduler,
            &[2, 4],
            &originals,
            &translated,
            "it",
            Some("Test Show".to_string()),
            &output_path,
            progress,
            &cancel,
        )
        .await
        .unwrap();

        server.await.unwrap();

        let map = translated.lock().await;
        assert_eq!(map[&2].text, "Ciao due");
        assert_eq!(map[&4].text, "Ciao quattro");

        let saved = SrtParser::parse_file(&output_path).unwrap();
        assert_eq!(saved.len(), 4);
        assert_eq!(saved[&2].text, "Ciao due");
        assert_eq!(saved[&4].text, "Ciao quattro");
    }

    #[tokio::test]
    async fn out_of_order_checkpoint_resume_preserves_saved_batches() {
        use tokio::io::{AsyncReadExt, AsyncWriteExt};

        let dir = tempfile::tempdir().unwrap();
        let output_path = dir.path().join("resumed.srt");

        let sub = |id: u32, text: &str| Subtitle {
            id,
            start: vesta_parser::Timestamp {
                milliseconds: u64::from(id) * 1000,
            },
            end: vesta_parser::Timestamp {
                milliseconds: u64::from(id) * 1000 + 800,
            },
            text: text.to_string(),
        };

        // 8 cues, batch_size = 2 -> 4 batches: [1,2], [3,4], [5,6], [7,8].
        // Existing checkpoint has batch 1 ([3,4]) saved out-of-order, while [1,2], [5,6], [7,8] are missing (> 2*2=4).
        let originals: HashMap<u32, Subtitle> = (1..=8)
            .map(|id| (id, sub(id, &format!("Source {id}"))))
            .collect();
        let existing = HashMap::from([(3, sub(3, "Kept 3")), (4, sub(4, "Kept 4"))]);
        SrtParser::save_file(&output_path, &existing).unwrap();

        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let url = format!("http://{}/v1", listener.local_addr().unwrap());

        let server = tokio::spawn(async move {
            // Only the 3 missing batches should be requested (not batch 1 [3,4]).
            let mut requests = 0usize;
            for expected_ids in [&[1u32, 2u32], &[5u32, 6u32], &[7u32, 8u32]] {
                let (mut stream, _) = listener.accept().await.unwrap();
                let mut buf = [0u8; 8192];
                let n = stream.read(&mut buf).await.unwrap();
                assert!(n > 0);
                requests += 1;
                let items: Vec<_> = expected_ids
                    .iter()
                    .map(|id| serde_json::json!({ "id": id, "text": format!("Translated {id}") }))
                    .collect();
                let body = serde_json::json!({
                    "choices": [{"message": {"role": "assistant", "content": serde_json::Value::Array(items).to_string()}}]
                })
                .to_string();
                let resp = format!(
                    "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                    body.len()
                );
                stream.write_all(resp.as_bytes()).await.unwrap();
            }
            requests
        });

        let pool = vec![vec![PoolEntry {
            translator: Translator::new(TranslatorConfig {
                api_type: ApiType::Local,
                api_key: None,
                base_url: url,
                model: "test-model".to_string(),
            }),
            rate_limiter: None,
            max_requests: None,
            label: "mock-local".to_string(),
        }]];

        let result = translate_subtitles_tiered_cancellable(
            pool,
            originals,
            "it",
            2,
            0,
            None,
            &output_path,
            |_| {},
            CancellationToken::new(),
        )
        .await
        .unwrap();

        assert_eq!(server.await.unwrap(), 3);
        assert_eq!(result[&3].text, "Kept 3");
        assert_eq!(result[&4].text, "Kept 4");
        assert_eq!(result[&1].text, "Translated 1");
        assert_eq!(result[&8].text, "Translated 8");
    }

    #[tokio::test]
    async fn repair_missing_tiered_flushes_unsaved_repairs_on_cancellation() {
        use tokio::io::{AsyncReadExt, AsyncWriteExt};

        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let url = format!("http://{}/v1", listener.local_addr().unwrap());

        let cancel = CancellationToken::new();
        let cancel_on_second = cancel.clone();

        let server = tokio::spawn(async move {
            // 1st repair succeeds.
            let (mut s1, _) = listener.accept().await.unwrap();
            let mut buf = [0u8; 8192];
            assert!(s1.read(&mut buf).await.unwrap() > 0);
            let body = serde_json::json!({
                "choices": [{"message": {"role": "assistant", "content": "Riparato due"}}]
            })
            .to_string();
            s1.write_all(
                format!(
                    "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                    body.len()
                )
                .as_bytes(),
            )
            .await
            .unwrap();

            // 2nd repair triggers cancellation while in-flight.
            let (mut s2, _) = listener.accept().await.unwrap();
            assert!(s2.read(&mut buf).await.unwrap() > 0);
            cancel_on_second.cancel();
            tokio::time::sleep(std::time::Duration::from_secs(5)).await;
        });

        let dir = tempfile::tempdir().unwrap();
        let output_path = dir.path().join("partial_repair.srt");

        let sub = |id: u32, text: &str| Subtitle {
            id,
            start: vesta_parser::Timestamp {
                milliseconds: u64::from(id) * 1000,
            },
            end: vesta_parser::Timestamp {
                milliseconds: u64::from(id) * 1000 + 800,
            },
            text: text.to_string(),
        };
        let originals =
            HashMap::from([(1, sub(1, "One")), (2, sub(2, "Two")), (3, sub(3, "Three"))]);
        let initial_translated = HashMap::from([(1, sub(1, "Uno"))]);

        let pool = Arc::new(vec![vec![PoolEntry {
            translator: Translator::new(TranslatorConfig {
                api_type: ApiType::Local,
                api_key: None,
                base_url: url,
                model: "test-model".to_string(),
            }),
            rate_limiter: None,
            max_requests: None,
            label: "mock-local".to_string(),
        }]]);
        let scheduler = Arc::new(tokio::sync::Mutex::new(TierScheduler::new(&pool)));
        let translated = Arc::new(tokio::sync::Mutex::new(initial_translated));
        let progress = Arc::new(tokio::sync::Mutex::new(|_: TranslationProgress| {}));

        let err = repair_missing_tiered(
            pool,
            scheduler,
            &[2, 3],
            &originals,
            &translated,
            "it",
            None,
            &output_path,
            progress,
            &cancel,
        )
        .await
        .unwrap_err();
        assert!(err.downcast_ref::<TranslationCancelled>().is_some());
        server.abort();

        // Cue 2 was repaired before cancellation (< 10 batch threshold) and must be flushed to disk.
        let saved = SrtParser::parse_file(&output_path).unwrap();
        assert_eq!(saved[&2].text, "Riparato due");
        assert!(!saved.contains_key(&3));
    }
}
