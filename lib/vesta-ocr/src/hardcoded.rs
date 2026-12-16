//! Hardcoded (burned-in) video subtitle ROI preview and frame deduplication extractor.

use crate::bitmap::{
    BitmapSubtitleCue, CueSink, decode_png, run_cancellable_output, safe_media_input_arg,
};
use anyhow::{Context as _, Result, bail};
use base64::Engine as _;
use serde::{Deserialize, Serialize};
use std::io::Cursor;
use std::path::Path;
use std::process::Stdio;
use std::time::Duration;
use tokio::io::AsyncReadExt as _;
use tokio_util::sync::CancellationToken;

const PNG_SIGNATURE: &[u8; 8] = b"\x89PNG\r\n\x1a\n";
const MAX_STDERR_BYTES: usize = 64 * 1024;
const MAX_PNG_STREAM_BUF_BYTES: usize = 32 * 1024 * 1024;

/// Normalized `[0.0, 1.0]` region of interest where burned-in subtitles appear.
#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq)]
pub struct VideoRoi {
    /// Normalized left coordinate in `0.0..=1.0`.
    pub x: f64,
    /// Normalized top coordinate in `0.0..=1.0`.
    pub y: f64,
    /// Normalized width (`>= 0.02`).
    pub width: f64,
    /// Normalized height (`>= 0.02`).
    pub height: f64,
}

impl VideoRoi {
    /// Validates that ROI coordinates are finite, non-tiny, and within normalized video bounds.
    pub fn validate(&self) -> Result<()> {
        anyhow::ensure!(
            self.x.is_finite()
                && self.y.is_finite()
                && self.width.is_finite()
                && self.height.is_finite(),
            "Video ROI coordinates must be finite numbers"
        );
        anyhow::ensure!(
            self.x >= 0.0 && self.y >= 0.0,
            "Video ROI x and y must be >= 0.0"
        );
        anyhow::ensure!(
            self.width >= 0.02 && self.height >= 0.02,
            "Video ROI width and height must be >= 0.02"
        );
        anyhow::ensure!(
            self.x + self.width <= 1.001 && self.y + self.height <= 1.001,
            "Video ROI extends beyond normalized frame bounds [0.0, 1.0]"
        );
        Ok(())
    }

    /// Validates this ROI and clamps `width`/`height` so `x + width <= 1.0` and `y + height <= 1.0`.
    pub fn clamped(&self) -> Result<Self> {
        self.validate()?;
        let x = self.x.clamp(0.0, 0.98);
        let y = self.y.clamp(0.0, 0.98);
        let width = self.width.min((1.0 - x).max(0.02));
        let height = self.height.min((1.0 - y).max(0.02));
        Ok(Self {
            x,
            y,
            width,
            height,
        })
    }
}

/// Base64-encoded PNG preview frame extracted from a video for ROI selection.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct VideoFramePreview {
    /// `data:image/png;base64,...` URI for UI display.
    pub data_url: String,
    /// Decoded preview image width in pixels.
    pub width: u32,
    /// Decoded preview image height in pixels.
    pub height: u32,
    /// Probed video duration in milliseconds (`0` if container lacks duration metadata).
    pub duration_ms: u64,
    /// Timestamp in milliseconds at which this frame was captured.
    pub time_ms: u64,
}

#[derive(Debug, Deserialize)]
struct FfprobeVideoProbe {
    streams: Option<Vec<FfprobeVideoStream>>,
    format: Option<FfprobeVideoFormat>,
}

#[derive(Debug, Deserialize)]
struct FfprobeVideoStream {
    width: Option<u32>,
    height: Option<u32>,
    duration: Option<String>,
    start_time: Option<String>,
}

#[derive(Debug, Deserialize)]
struct FfprobeVideoFormat {
    duration: Option<String>,
    start_time: Option<String>,
}

struct ProbedVideoInfo {
    duration_ms: u64,
    start_offset_ms: u64,
}

fn compute_stream_start_offset_ms(format_start: Option<&str>, stream_start: Option<&str>) -> u64 {
    let parse_sec = |raw: Option<&str>| -> Option<f64> {
        let secs = raw?.trim().parse::<f64>().ok()?;
        secs.is_finite().then_some(secs)
    };
    let fmt_start = parse_sec(format_start).unwrap_or(0.0);
    let strm_start = parse_sec(stream_start).unwrap_or(fmt_start);
    ((strm_start - fmt_start).max(0.0) * 1000.0).round() as u64
}

async fn probe_video_stream(
    ffprobe: &str,
    input: &Path,
    cancel: Option<&CancellationToken>,
) -> Result<ProbedVideoInfo> {
    let mut cmd = tokio::process::Command::new(ffprobe);
    cmd.stdin(Stdio::null())
        .args([
            "-v",
            "error",
            "-select_streams",
            "v:0",
            "-show_entries",
            "stream=width,height,duration,start_time:format=duration,start_time",
            "-of",
            "json",
            "-i",
        ])
        .arg(safe_media_input_arg(input));

    let out = run_cancellable_output(cmd, Duration::from_secs(30), cancel, "ffprobe video stream")
        .await?;
    if !out.status.success() {
        bail!(
            "Failed to probe video stream in {}: {}",
            input.display(),
            String::from_utf8_lossy(&out.stderr).trim()
        );
    }

    let probe: FfprobeVideoProbe =
        serde_json::from_slice(&out.stdout).context("Failed to parse ffprobe video JSON")?;
    let streams = probe.streams.unwrap_or_default();
    let stream = streams
        .iter()
        .find(|s| s.width.unwrap_or(0) > 0 && s.height.unwrap_or(0) > 0)
        .with_context(|| format!("No video stream found in {}", input.display()))?;

    let parse_dur_ms = |raw: Option<&str>| -> Option<u64> {
        let secs = raw?.trim().parse::<f64>().ok()?;
        if secs.is_finite() && secs > 0.0 {
            Some((secs * 1000.0).round() as u64)
        } else {
            None
        }
    };

    let format_info = probe.format.as_ref();
    let duration_ms = parse_dur_ms(format_info.and_then(|f| f.duration.as_deref()))
        .or_else(|| parse_dur_ms(stream.duration.as_deref()))
        .unwrap_or(0);
    let start_offset_ms = compute_stream_start_offset_ms(
        format_info.and_then(|f| f.start_time.as_deref()),
        stream.start_time.as_deref(),
    );

    Ok(ProbedVideoInfo {
        duration_ms,
        start_offset_ms,
    })
}

/// Extracts a single PNG preview frame from `input` at `time_ms` (or ~10% into the video, capped at 30s).
pub async fn extract_video_preview_frame(
    ffmpeg: &str,
    ffprobe: &str,
    input: &Path,
    time_ms: Option<u64>,
    cancel: Option<&CancellationToken>,
) -> Result<VideoFramePreview> {
    if cancel.is_some_and(CancellationToken::is_cancelled) {
        bail!("Video preview extraction cancelled");
    }

    let probed = probe_video_stream(ffprobe, input, cancel).await?;
    let default_ms = (probed.duration_ms / 10).min(30_000);
    let target_ms = if probed.duration_ms > 0 {
        time_ms
            .unwrap_or(default_ms)
            .min(probed.duration_ms.saturating_sub(100))
    } else {
        time_ms.unwrap_or(0)
    };
    let seek_sec = format!("{:.3}", target_ms as f64 / 1000.0);

    let mut cmd = tokio::process::Command::new(ffmpeg);
    cmd.stdin(Stdio::null())
        .args(["-nostdin", "-v", "error", "-ss", &seek_sec, "-i"])
        .arg(safe_media_input_arg(input))
        .args([
            "-frames:v",
            "1",
            "-vf",
            "scale='min(1280,iw*sar)':trunc(ow/dar/2)*2,setsar=1",
            "-f",
            "image2pipe",
            "-vcodec",
            "png",
            "-",
        ]);

    let out = run_cancellable_output(
        cmd,
        Duration::from_secs(30),
        cancel,
        "ffmpeg video preview frame",
    )
    .await?;
    if !out.status.success() {
        bail!(
            "Failed to extract video preview frame: {}",
            String::from_utf8_lossy(&out.stderr).trim()
        );
    }
    anyhow::ensure!(
        !out.stdout.is_empty(),
        "FFmpeg produced an empty preview frame for {}",
        input.display()
    );

    let decoder = png::Decoder::new(Cursor::new(&out.stdout));
    let reader = decoder
        .read_info()
        .context("Failed to read preview PNG header")?;
    let info = reader.info();
    let width = info.width;
    let height = info.height;

    let b64 = base64::engine::general_purpose::STANDARD.encode(&out.stdout);
    Ok(VideoFramePreview {
        data_url: format!("data:image/png;base64,{b64}"),
        width,
        height,
        duration_ms: probed.duration_ms,
        time_ms: target_ms,
    })
}

#[derive(Debug, Clone)]
struct FrameSignature {
    mask: Vec<u8>,
    sharpness_score: u64,
    strong: bool,
    width: u32,
    height: u32,
}

// A subtitle stroke has contrasting pixels on opposite sides. A scene
// boundary generally has contrast on only one side. Test both polarities.
fn stroke_mask(luma: &[u8], w: usize, h: usize, invert: bool) -> (Vec<u8>, bool) {
    let mut mask = vec![0; luma.len()];
    let radius = (w / 160).clamp(2, 7);
    let value = |i: usize| if invert { 255 - luma[i] } else { luma[i] };
    for y in 1..h - 1 {
        for x in 1..w - 1 {
            let i = y * w + x;
            let v = value(i);
            if v < 175 {
                continue;
            }
            let edge = 55;
            let across = |step: usize, n: usize| {
                (1..=n).any(|d| value(i - d * step) < edge)
                    && (1..=n).any(|d| value(i + d * step) < edge)
            };
            if across(1, radius.min(x).min(w - 1 - x)) || across(w, radius.min(y).min(h - 1 - y)) {
                mask[i] = v;
            }
        }
    }
    // Keep punctuation alongside glyphs, but discard sparse scene textures.
    let mut support = vec![0usize; h];
    for (row, n) in mask.chunks_exact(w).zip(&mut support) {
        *n = row.iter().filter(|&&v| v > 0).count();
    }
    let mut start = 0;
    let mut strong = false;
    while start < h {
        let mut end = start;
        while end < h && support[end] >= 2 {
            end += 1;
        }
        // A line needs a sustained core of strokes. Sparse credits and
        // isolated reflections otherwise turn into long strings of dots.
        let dense_rows = support[start..end]
            .iter()
            .filter(|&&n| n >= (w / 95).max(3))
            .count();
        // A single short word can have few strokes but a compact bounding box.
        let band = &mask[start * w..end * w];
        let compact = if dense_rows < (w / 120).max(3) && end - start >= (w / 80).max(5) {
            let (mut left, mut right) = (w, 0);
            for (i, &v) in band.iter().enumerate() {
                if v > 0 {
                    left = left.min(i % w);
                    right = right.max(i % w);
                }
            }
            right.saturating_sub(left) < w / 8
        } else {
            false
        };
        if dense_rows >= (w / 120).max(3)
            && end - start >= (w / 100).max(4)
            && support[start..end].iter().sum::<usize>() >= (w / 7).max(24)
        {
            strong = true;
        } else if !compact {
            mask[start * w..end * w].fill(0);
        }
        if end < h {
            mask[end * w..(end + 1) * w].fill(0);
        }
        start = end + 1;
    }
    (mask, strong)
}

fn analyze_roi_frame(png_bytes: &[u8]) -> Result<Option<FrameSignature>> {
    let (pixels, info) = decode_png(png_bytes)?;
    let (width, height) = (info.width, info.height);
    let (w, h) = (width as usize, height as usize);
    if w < 4 || h < 4 {
        return Ok(None);
    }
    let luma = match info.color_type {
        png::ColorType::Grayscale => pixels,
        png::ColorType::GrayscaleAlpha => pixels.into_iter().step_by(2).collect(),
        png::ColorType::Rgb | png::ColorType::Rgba => pixels
            .chunks_exact(info.color_type.samples())
            .map(|p| {
                ((77 * u32::from(p[0]) + 150 * u32::from(p[1]) + 29 * u32::from(p[2])) >> 8) as u8
            })
            .collect(),
        _ => bail!("Unsupported subtitle frame format"),
    };
    let (mut mask, mut strong) = stroke_mask(&luma, w, h, false);
    if !mask.iter().any(|&v| v > 0) && luma.iter().filter(|&&v| v > 160).count() > w * h / 2 {
        (mask, strong) = stroke_mask(&luma, w, h, true);
    }
    // Keep high-contrast block captions on a uniform background.
    if mask.iter().all(|&v| v == 0) {
        let bg = luma[0];
        let count = luma.iter().filter(|&&v| v.abs_diff(bg) > 180).count();
        if count < (w * h / 500).max(1)
            || count > w * h / 2
            || luma.iter().filter(|&&v| v.abs_diff(bg) < 12).count() + count < w * h * 99 / 100
        {
            return Ok(None);
        }
        strong = true;
        for (m, v) in mask.iter_mut().zip(luma) {
            *m = v.abs_diff(bg);
        }
    }
    let count = mask.iter().filter(|&&v| v > 0).count() as u64;
    let sharpness_score = mask.iter().map(|&v| u64::from(v).pow(2)).sum::<u64>() / count.max(1);
    Ok(Some(FrameSignature {
        mask,
        sharpness_score,
        strong,
        width,
        height,
    }))
}

struct OpenHardcodedCue {
    start_ms: u64,
    end_ms: u64,
    best: FrameSignature,
}

impl OpenHardcodedCue {
    fn from_frame(t_ms: u64, step_ms: u64, best: FrameSignature) -> Self {
        Self {
            start_ms: t_ms,
            end_ms: t_ms + step_ms,
            best,
        }
    }
    fn matches(&self, sig: &FrameSignature) -> bool {
        if self.best.width != sig.width || self.best.height != sig.height {
            return false;
        }
        let (mut common, mut union) = (0usize, 0usize);
        for (&a, &b) in self.best.mask.iter().zip(&sig.mask) {
            common += usize::from(a != 0 && b != 0);
            union += usize::from(a != 0 || b != 0);
        }
        common * 100 >= union * 65
    }
    fn merge(&mut self, t_ms: u64, step_ms: u64, sig: FrameSignature) {
        self.end_ms = t_ms + step_ms;
        if sig.sharpness_score > self.best.sharpness_score {
            self.best = sig;
        }
    }
    async fn emit(self, cues: &mut CueSink, end: Option<u64>, step_ms: u64) -> Result<()> {
        // Require a second observation for sparse, compact marks at high sampling rates.
        if !self.best.strong && step_ms <= 333 && self.end_ms - self.start_ms <= step_ms {
            return Ok(());
        }
        let id = u32::try_from(cues.count + 1).context("Cue count overflow")?;
        cues.push(self.into_cue(id, end)?).await
    }

    fn into_cue(self, id: u32, clamp_end_ms: Option<u64>) -> Result<BitmapSubtitleCue> {
        let end_ms = clamp_end_ms
            .unwrap_or(self.end_ms)
            .min(self.end_ms)
            .max(self.start_ms + 1);
        let FrameSignature {
            mask,
            width,
            height,
            ..
        } = self.best;
        let mut png_bytes = Vec::new();
        {
            let mut encoder = png::Encoder::new(&mut png_bytes, width, height);
            encoder.set_color(png::ColorType::Grayscale);
            encoder.set_depth(png::BitDepth::Eight);
            encoder.set_compression(png::Compression::Fast);
            encoder.write_header()?.write_image_data(&mask)?;
        }
        Ok(BitmapSubtitleCue {
            id,
            start_ms: self.start_ms,
            end_ms,
            width,
            height,
            png_bytes,
        })
    }
}

/// Attempts to pop one complete PNG frame (`\x89PNG...IEND`) from `buf`, updating `scan_pos`.
fn pop_complete_png(buf: &mut Vec<u8>, scan_pos: &mut usize) -> Result<Option<Vec<u8>>> {
    if buf.len() < PNG_SIGNATURE.len() {
        return Ok(None);
    }
    if !buf.starts_with(PNG_SIGNATURE) {
        let Some(sig_idx) = buf
            .windows(PNG_SIGNATURE.len())
            .position(|w| w == PNG_SIGNATURE)
        else {
            // Preserve up to PNG_SIGNATURE.len() - 1 trailing bytes in case the
            // 8-byte PNG signature straddles consecutive read() boundaries.
            let keep = buf.len().min(PNG_SIGNATURE.len() - 1);
            let drain_end = buf.len() - keep;
            buf.drain(..drain_end);
            *scan_pos = 0;
            return Ok(None);
        };
        buf.drain(..sig_idx);
        *scan_pos = PNG_SIGNATURE.len();
    } else if *scan_pos < PNG_SIGNATURE.len() {
        *scan_pos = PNG_SIGNATURE.len();
    }

    while *scan_pos + 12 <= buf.len() {
        let len_bytes = [
            buf[*scan_pos],
            buf[*scan_pos + 1],
            buf[*scan_pos + 2],
            buf[*scan_pos + 3],
        ];
        let chunk_len = u32::from_be_bytes(len_bytes) as usize;
        let chunk_type = [
            buf[*scan_pos + 4],
            buf[*scan_pos + 5],
            buf[*scan_pos + 6],
            buf[*scan_pos + 7],
        ];
        let chunk_total = 12usize
            .checked_add(chunk_len)
            .context("PNG chunk size overflow")?;
        if *scan_pos + chunk_total > buf.len() {
            return Ok(None);
        }
        *scan_pos += chunk_total;
        if &chunk_type == b"IEND" {
            let png = buf.drain(..*scan_pos).collect();
            *scan_pos = 0;
            return Ok(Some(png));
        }
    }

    Ok(None)
}

struct ChildCleanupGuard {
    child: Option<tokio::process::Child>,
    stderr_task: Option<tokio::task::JoinHandle<String>>,
}

impl ChildCleanupGuard {
    fn new(child: tokio::process::Child, stderr_task: tokio::task::JoinHandle<String>) -> Self {
        Self {
            child: Some(child),
            stderr_task: Some(stderr_task),
        }
    }

    async fn kill_and_cleanup(&mut self) {
        if let Some(task) = self.stderr_task.take() {
            task.abort();
        }
        if let Some(mut child) = self.child.take() {
            let _ = child.kill().await;
            let _ = child.wait().await;
        }
    }

    fn disarm(&mut self) -> Option<(tokio::process::Child, tokio::task::JoinHandle<String>)> {
        match (self.child.take(), self.stderr_task.take()) {
            (Some(child), Some(task)) => Some((child, task)),
            (Some(mut child), None) => {
                let _ = child.start_kill();
                None
            }
            (None, Some(task)) => {
                task.abort();
                None
            }
            (None, None) => None,
        }
    }
}

impl Drop for ChildCleanupGuard {
    fn drop(&mut self) {
        if let Some(task) = self.stderr_task.take() {
            task.abort();
        }
        if let Some(mut child) = self.child.take() {
            let _ = child.start_kill();
        }
    }
}

/// Samples burned-in subtitle ROI frames via FFmpeg and emits deduplicated [`BitmapSubtitleCue`] intervals.
pub async fn extract_hardcoded_subtitles(
    ffmpeg: &str,
    ffprobe: &str,
    input: &Path,
    roi: VideoRoi,
    sample_fps: f64,
    limit: Option<usize>,
    cancel: Option<&CancellationToken>,
) -> Result<Vec<BitmapSubtitleCue>> {
    produce_hardcoded(
        ffmpeg,
        ffprobe,
        input,
        roi,
        sample_fps,
        limit,
        cancel,
        CueSink::default(),
    )
    .await
}

#[allow(clippy::too_many_arguments)]
pub(crate) async fn produce_hardcoded(
    ffmpeg: &str,
    ffprobe: &str,
    input: &Path,
    roi: VideoRoi,
    sample_fps: f64,
    limit: Option<usize>,
    cancel: Option<&CancellationToken>,
    mut cues: CueSink,
) -> Result<Vec<BitmapSubtitleCue>> {
    if cancel.is_some_and(CancellationToken::is_cancelled) {
        bail!("Hardcoded subtitle extraction cancelled");
    }
    let roi = roi.clamped()?;
    anyhow::ensure!(
        sample_fps.is_finite() && (0.5..=15.0).contains(&sample_fps),
        "sample_fps must be finite and within 0.5..=15.0 (got {sample_fps})"
    );

    let probed = probe_video_stream(ffprobe, input, cancel).await?;
    if limit == Some(0) {
        return Ok(Vec::new());
    }

    let _media = vesta_resources::Pool::Media.acquire(1, cancel).await?;
    let filter = format!(
        "setpts=PTS-STARTPTS,crop=max(16\\,iw*{w:.6}):max(16\\,ih*{h:.6}):iw*{x:.6}:ih*{y:.6},fps={fps:.3},scale='min(960,iw)':-2",
        w = roi.width,
        h = roi.height,
        x = roi.x,
        y = roi.y,
        fps = sample_fps
    );

    let mut cmd = tokio::process::Command::new(ffmpeg);
    #[cfg(windows)]
    cmd.creation_flags(0x0800_4000);
    cmd.kill_on_drop(true)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .args([
            "-nostdin",
            "-v",
            "error",
            "-threads",
            "2",
            "-filter_threads",
            "1",
            "-i",
        ])
        .arg(safe_media_input_arg(input))
        .args([
            "-vf",
            &filter,
            "-f",
            "image2pipe",
            "-pix_fmt",
            "gray",
            "-vcodec",
            "png",
            "-threads",
            "2",
            "-compression_level",
            "1",
            "-",
        ]);

    let mut attempts = 0;
    let mut child = loop {
        match cmd.spawn() {
            Err(e) if e.raw_os_error() == Some(26) && attempts < 10 => {
                attempts += 1;
                tokio::time::sleep(Duration::from_millis(5)).await;
            }
            res => {
                break res.context("Failed to spawn ffmpeg for hardcoded subtitle extraction")?;
            }
        }
    };
    let mut stdout = child
        .stdout
        .take()
        .context("FFmpeg child stdout pipe missing")?;
    let stderr_pipe = child.stderr.take();
    let stderr_task = tokio::spawn(async move {
        let mut buf = Vec::new();
        if let Some(mut err) = stderr_pipe {
            let mut tmp = [0u8; 4096];
            loop {
                match err.read(&mut tmp).await {
                    Ok(0) | Err(_) => break,
                    Ok(n) => {
                        let remaining = MAX_STDERR_BYTES.saturating_sub(buf.len());
                        if remaining > 0 {
                            buf.extend_from_slice(&tmp[..n.min(remaining)]);
                        }
                    }
                }
            }
        }
        String::from_utf8_lossy(&buf).into_owned()
    });
    let mut guard = ChildCleanupGuard::new(child, stderr_task);

    let step_ms = (1000.0 / sample_fps).round() as u64;
    let mut buf = Vec::with_capacity(64 * 1024);
    let mut scan_pos = 0usize;
    let mut chunk = [0u8; 32 * 1024];
    let mut frame_idx: u64 = 0;

    let mut open_cue: Option<OpenHardcodedCue> = None;
    let mut hit_limit = false;

    loop {
        if cancel.is_some_and(CancellationToken::is_cancelled) {
            guard.kill_and_cleanup().await;
            bail!("Hardcoded subtitle extraction cancelled");
        }

        let n = if let Some(token) = cancel {
            tokio::select! {
                biased;
                _ = token.cancelled() => {
                    guard.kill_and_cleanup().await;
                    bail!("Hardcoded subtitle extraction cancelled");
                }
                res = stdout.read(&mut chunk) => res.context("Failed reading ffmpeg PNG stream")?,
            }
        } else {
            stdout
                .read(&mut chunk)
                .await
                .context("Failed reading ffmpeg PNG stream")?
        };

        if n > 0 {
            anyhow::ensure!(
                buf.len().saturating_add(n) <= MAX_PNG_STREAM_BUF_BYTES,
                "FFmpeg PNG stream buffer exceeded {MAX_PNG_STREAM_BUF_BYTES} byte limit"
            );
            buf.extend_from_slice(&chunk[..n]);
        }

        while let Some(png_bytes) = pop_complete_png(&mut buf, &mut scan_pos)? {
            let t_ms =
                probed.start_offset_ms + ((frame_idx as f64 / sample_fps) * 1000.0).round() as u64;
            frame_idx += 1;
            cues.position(
                t_ms.saturating_sub(probed.start_offset_ms),
                probed.duration_ms,
            );

            let maybe_sig = tokio::task::spawn_blocking(move || analyze_roi_frame(&png_bytes))
                .await
                .context("Hardcoded subtitle frame analysis task failed")??;
            if let Some(mut open) = open_cue.take() {
                if maybe_sig.as_ref().is_some_and(|sig| open.matches(sig)) {
                    if let Some(sig) = maybe_sig {
                        open.merge(t_ms, step_ms, sig);
                    }
                    open_cue = Some(open);
                    continue;
                }
                open.emit(&mut cues, Some(t_ms), step_ms).await?;
                if limit.is_some_and(|max| cues.count >= max) {
                    hit_limit = true;
                    break;
                }
            }
            open_cue = maybe_sig.map(|sig| OpenHardcodedCue::from_frame(t_ms, step_ms, sig));
        }

        if hit_limit {
            guard.kill_and_cleanup().await;
            break;
        }
        if n == 0 {
            break;
        }
    }

    if !hit_limit && let Some(open) = open_cue.take() {
        open.emit(&mut cues, None, step_ms).await?;
    }

    if !hit_limit && let Some((mut child, stderr_task)) = guard.disarm() {
        let status = child
            .wait()
            .await
            .context("Failed waiting for ffmpeg hardcoded subtitle process")?;
        let stderr_text = stderr_task.await.unwrap_or_default();
        if !status.success() {
            bail!(
                "FFmpeg hardcoded subtitle extraction failed: {}",
                stderr_text.trim()
            );
        }
    }

    Ok(cues.collected)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;

    #[test]
    fn stroke_mask_rejects_scene_edges_and_keeps_both_text_polarities() {
        let mut frame = vec![0; 128 * 32];
        for row in frame.as_chunks_mut::<128>().0 {
            row[96..].fill(255);
        }
        assert!(
            stroke_mask(&frame, 128, 32, false)
                .0
                .iter()
                .all(|&v| v == 0)
        );
        for y in 5..24 {
            for x in [20, 30, 40, 50] {
                frame[y * 128 + x] = 250;
            }
        }
        let (mask, strong) = stroke_mask(&frame, 128, 32, false);
        assert!(strong);
        assert_eq!(mask[10 * 128 + 30], 250);
        assert_eq!(mask[10 * 128 + 96], 0);
        for v in &mut frame {
            *v = 255 - *v;
        }
        assert_eq!(stroke_mask(&frame, 128, 32, true).0, mask);
    }

    #[tokio::test]
    async fn sparse_marks_require_temporal_support_only_at_high_frame_rates() {
        let sig = FrameSignature {
            width: 8,
            height: 8,
            mask: vec![255; 64],
            strong: false,
            sharpness_score: 1,
        };
        let mut sink = CueSink::default();
        let single = OpenHardcodedCue::from_frame(0, 333, sig.clone());
        single.emit(&mut sink, None, 333).await.unwrap();
        assert_eq!(sink.count, 0);
        let mut pair = OpenHardcodedCue::from_frame(0, 333, sig.clone());
        pair.merge(333, 333, sig.clone());
        pair.emit(&mut sink, None, 333).await.unwrap();
        assert_eq!(sink.collected[0].end_ms, 666);
        OpenHardcodedCue::from_frame(2000, 1000, sig)
            .emit(&mut sink, None, 1000)
            .await
            .unwrap();
        assert_eq!(sink.count, 2);
    }

    #[test]
    fn video_roi_validate_and_clamp() {
        for bad in [
            VideoRoi {
                x: -0.01,
                y: 0.7,
                width: 0.5,
                height: 0.2,
            },
            VideoRoi {
                x: 0.1,
                y: -0.1,
                width: 0.5,
                height: 0.2,
            },
            VideoRoi {
                x: 0.1,
                y: 0.7,
                width: 0.01,
                height: 0.2,
            },
            VideoRoi {
                x: 0.1,
                y: 0.7,
                width: 0.5,
                height: 0.019,
            },
            VideoRoi {
                x: 0.5,
                y: 0.7,
                width: 0.55,
                height: 0.2,
            },
            VideoRoi {
                x: 0.1,
                y: 0.85,
                width: 0.5,
                height: 0.2,
            },
            VideoRoi {
                x: f64::NAN,
                y: 0.7,
                width: 0.5,
                height: 0.2,
            },
            VideoRoi {
                x: 0.1,
                y: 0.7,
                width: f64::INFINITY,
                height: 0.2,
            },
        ] {
            assert!(bad.validate().is_err(), "expected invalid: {bad:?}");
        }

        let valid = VideoRoi {
            x: 0.1,
            y: 0.7,
            width: 0.9005,
            height: 0.3005,
        };
        let clamped = valid.clamped().unwrap();
        assert!((clamped.x + clamped.width - 1.0).abs() < 1e-9);
        assert!((clamped.y + clamped.height - 1.0).abs() < 1e-9);
    }

    fn create_synthetic_burned_in_mkv(dir: &Path) -> PathBuf {
        let mkv_path = dir.join("burned_in.mkv");
        let vf = concat!(
            "drawbox=x=80:y=270:w=220:h=36:color=white@1.0:t=fill:enable='between(t,0.4,1.4)',",
            "drawbox=x=320:y=270:w=220:h=36:color=white@1.0:t=fill:enable='between(t,2.0,3.0)'"
        );
        let status = std::process::Command::new("ffmpeg")
            .args([
                "-nostdin",
                "-v",
                "error",
                "-f",
                "lavfi",
                "-i",
                "color=c=black:s=640x360:d=3.5:r=10",
                "-vf",
                vf,
                "-c:v",
                "libx264",
                "-preset",
                "ultrafast",
                "-y",
            ])
            .arg(&mkv_path)
            .status()
            .expect("ffmpeg required for hardcoded subtitle integration test");
        assert!(status.success());
        mkv_path
    }

    #[tokio::test]
    async fn extracts_preview_frame_and_deduplicated_hardcoded_cues() {
        let dir = tempfile::tempdir().unwrap();
        let mkv = create_synthetic_burned_in_mkv(dir.path());

        let preview = extract_video_preview_frame("ffmpeg", "ffprobe", &mkv, Some(500), None)
            .await
            .unwrap();
        assert!(preview.data_url.starts_with("data:image/png;base64,"));
        assert_eq!(preview.width, 640);
        assert_eq!(preview.height, 360);
        assert_eq!(preview.time_ms, 500);
        assert!((3300..=3700).contains(&preview.duration_ms));

        let roi = VideoRoi {
            x: 0.05,
            y: 0.65,
            width: 0.90,
            height: 0.30,
        };
        let cues = extract_hardcoded_subtitles("ffmpeg", "ffprobe", &mkv, roi, 5.0, None, None)
            .await
            .unwrap();
        assert_eq!(cues.len(), 2, "expected 2 cues, got {cues:?}");

        assert_eq!(cues[0].id, 1);
        assert!(
            (350..=550).contains(&cues[0].start_ms),
            "cue0 start={}",
            cues[0].start_ms
        );
        assert!(
            (1250..=1650).contains(&cues[0].end_ms),
            "cue0 end={}",
            cues[0].end_ms
        );

        assert_eq!(cues[1].id, 2);
        assert!(
            (1950..=2250).contains(&cues[1].start_ms),
            "cue1 start={}",
            cues[1].start_ms
        );
        assert!(
            (2850..=3250).contains(&cues[1].end_ms),
            "cue1 end={}",
            cues[1].end_ms
        );

        let limited =
            extract_hardcoded_subtitles("ffmpeg", "ffprobe", &mkv, roi, 5.0, Some(1), None)
                .await
                .unwrap();
        assert_eq!(limited.len(), 1);
        assert_eq!(limited[0].id, 1);

        let cancel = CancellationToken::new();
        cancel.cancel();
        let err =
            extract_hardcoded_subtitles("ffmpeg", "ffprobe", &mkv, roi, 5.0, None, Some(&cancel))
                .await
                .unwrap_err();
        assert!(err.to_string().to_lowercase().contains("cancel"));
    }

    #[test]
    fn compute_stream_start_offset_ms_handles_relative_and_invalid_values() {
        assert_eq!(
            compute_stream_start_offset_ms(Some("1.000"), Some("3.250")),
            2250
        );
        assert_eq!(
            compute_stream_start_offset_ms(Some("5.000"), Some("5.000")),
            0
        );
        assert_eq!(
            compute_stream_start_offset_ms(Some("5.000"), Some("2.000")),
            0
        );
        assert_eq!(compute_stream_start_offset_ms(None, Some("1.500")), 1500);
        assert_eq!(compute_stream_start_offset_ms(Some("bad"), Some("NaN")), 0);
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn extract_hardcoded_subtitles_applies_setpts_and_stream_start_offset() {
        use std::io::Write;
        use std::os::unix::fs::OpenOptionsExt;

        let dir = tempfile::tempdir().unwrap();
        let encode_solid_png = |luma: u8| -> Vec<u8> {
            let mut rgba = vec![16u8; 32 * 8 * 4];
            for px in rgba.as_chunks_mut::<4>().0 {
                px[3] = 255;
            }
            if luma > 100 {
                for y in 2..6 {
                    for x in 4..28 {
                        let off = (y * 32 + x) * 4;
                        rgba[off..off + 4].copy_from_slice(&[luma, luma, luma, 255]);
                    }
                }
            }
            let mut out = Vec::new();
            let mut encoder = png::Encoder::new(&mut out, 32, 8);
            encoder.set_color(png::ColorType::Rgba);
            encoder.set_depth(png::BitDepth::Eight);
            encoder
                .write_header()
                .unwrap()
                .write_image_data(&rgba)
                .unwrap();
            out
        };

        let mut stream_bytes = Vec::new();
        stream_bytes.extend_from_slice(&encode_solid_png(16)); // t = offset + 0ms (dark)
        stream_bytes.extend_from_slice(&encode_solid_png(240)); // t = offset + 500ms (bright cue)
        stream_bytes.extend_from_slice(&encode_solid_png(16)); // t = offset + 1000ms (dark close)

        let png_stream_path = dir.path().join("frames.pngs");
        std::fs::write(&png_stream_path, &stream_bytes).unwrap();
        let probe_path = dir.path().join("probe.json");
        std::fs::write(
            &probe_path,
            br#"{"streams":[{"width":320,"height":240,"duration":"2.0","start_time":"5.500"}],"format":{"duration":"2.0","start_time":"1.000"}}"#,
        )
        .unwrap();
        let args_log = dir.path().join("ffmpeg.args");

        let ffprobe_script = dir.path().join("mock-ffprobe");
        let ffmpeg_script = dir.path().join("mock-ffmpeg");
        std::fs::OpenOptions::new()
            .create(true)
            .truncate(true)
            .write(true)
            .mode(0o700)
            .open(&ffprobe_script)
            .unwrap()
            .write_all(format!("#!/bin/sh\ncat '{}'\n", probe_path.display()).as_bytes())
            .unwrap();
        std::fs::OpenOptions::new()
            .create(true)
            .truncate(true)
            .write(true)
            .mode(0o700)
            .open(&ffmpeg_script)
            .unwrap()
            .write_all(
                format!(
                    "#!/bin/sh\nprintf '%s\\n' \"$*\" > '{}'\ncat '{}'\n",
                    args_log.display(),
                    png_stream_path.display()
                )
                .as_bytes(),
            )
            .unwrap();

        let video = dir.path().join("offset.mkv");
        std::fs::write(&video, b"stub").unwrap();
        let roi = VideoRoi {
            x: 0.1,
            y: 0.7,
            width: 0.8,
            height: 0.2,
        };
        let cues = extract_hardcoded_subtitles(
            ffmpeg_script.to_str().unwrap(),
            ffprobe_script.to_str().unwrap(),
            &video,
            roi,
            2.0,
            None,
            None,
        )
        .await
        .unwrap();

        assert_eq!(cues.len(), 1);
        assert_eq!(cues[0].start_ms, 5000);
        assert_eq!(cues[0].end_ms, 5500);
        let logged = std::fs::read_to_string(&args_log).unwrap();
        assert!(logged.contains("setpts=PTS-STARTPTS,"));
    }

    #[test]
    fn pop_complete_png_preserves_signature_split_across_reads() {
        let mut fake_png = Vec::new();
        fake_png.extend_from_slice(PNG_SIGNATURE);
        // Minimal IEND chunk: length=0, type=IEND, crc=0
        fake_png.extend_from_slice(&0u32.to_be_bytes());
        fake_png.extend_from_slice(b"IEND");
        fake_png.extend_from_slice(&0u32.to_be_bytes());

        let mut payload = b"leading-junk".to_vec();
        payload.extend_from_slice(&fake_png);

        // Split right inside PNG_SIGNATURE (e.g., 12 junk bytes + first 5 bytes of signature).
        let split_at = 12 + 5;
        let mut buf = payload[..split_at].to_vec();
        let mut scan_pos = 0usize;
        assert!(pop_complete_png(&mut buf, &mut scan_pos).unwrap().is_none());
        assert_eq!(buf.len(), PNG_SIGNATURE.len() - 1);

        buf.extend_from_slice(&payload[split_at..]);
        let popped = pop_complete_png(&mut buf, &mut scan_pos)
            .unwrap()
            .expect("split PNG signature should reassemble across chunks");
        assert_eq!(popped, fake_png);
        assert!(buf.is_empty());
    }
}
