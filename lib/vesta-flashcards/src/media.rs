use anyhow::{Context as _, Result};
use std::path::{Path, PathBuf};
use tokio_util::sync::CancellationToken;

use super::types::{AudioFormat, SnapshotFormat};

/// Which per-card media file a name refers to.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MediaKind {
    Audio(AudioFormat),
    Snapshot(SnapshotFormat),
    /// Video clips keep their existing codec-derived extension.
    Video(&'static str),
}

impl MediaKind {
    fn extension(self) -> &'static str {
        match self {
            Self::Audio(f) => f.extension(),
            Self::Snapshot(f) => f.extension(),
            Self::Video(ext) => ext,
        }
    }
}

/// The single place that knows what a per-card media file is called.
///
/// The generator, the TSV exporter and the apkg exporter (both its field
/// references and its media manifest) must all agree on this name; when they
/// each built it themselves, adding a format meant a five-file hunt and any
/// miss shipped a deck whose media silently failed to resolve.
pub fn media_filename(kind: MediaKind, deck_sanitized: &str, ep: u32, seq_num: usize) -> String {
    format!(
        "{}_{:03}_{:04}.{}",
        deck_sanitized,
        ep,
        seq_num,
        kind.extension()
    )
}

/// Extension used for a video clip produced with `video_codec`.
pub fn video_clip_extension(video_codec: &str) -> &'static str {
    if video_codec == "h264" { "mp4" } else { "avi" }
}

/// Prefix relative paths that start with `-` or contain `:` with `./` so
/// FFmpeg/FFprobe never misinterprets a filename as a CLI flag or protocol.
pub(crate) fn ffmpeg_safe_path(path: &Path) -> String {
    let s = path.to_string_lossy();
    if path.is_relative() && (s.starts_with('-') || s.contains(':')) {
        format!("./{s}")
    } else {
        s.into_owned()
    }
}

/// Read an async stream to EOF, retaining at most `cap` bytes and discarding
/// any remainder so the child process never blocks on a full pipe or dies from `SIGPIPE`.
pub(crate) async fn read_bounded_and_drain<R: tokio::io::AsyncRead + Unpin>(
    mut reader: R,
    cap: usize,
) -> std::io::Result<(Vec<u8>, bool)> {
    use tokio::io::AsyncReadExt;

    let mut buf = Vec::new();
    let mut chunk = [0u8; 8192];
    let mut truncated = false;
    loop {
        let n = reader.read(&mut chunk).await?;
        if n == 0 {
            break;
        }
        if buf.len() < cap {
            let take = (cap - buf.len()).min(n);
            buf.extend_from_slice(&chunk[..take]);
            if take < n {
                truncated = true;
            }
        } else {
            truncated = true;
        }
    }
    Ok((buf, truncated))
}

pub fn media_command(cmd: &str) -> tokio::process::Command {
    let mut command = tokio::process::Command::new(cmd);
    command.stdin(std::process::Stdio::null());
    #[cfg(windows)]
    {
        command.creation_flags(0x0800_4000);
    }
    command.kill_on_drop(true);
    command
}

async fn spawn_retry_etxtbsy(
    cmd: &mut tokio::process::Command,
) -> std::io::Result<tokio::process::Child> {
    let mut attempts = 0;
    loop {
        match cmd.spawn() {
            Err(e) if e.raw_os_error() == Some(26) && attempts < 10 => {
                attempts += 1;
                tokio::time::sleep(std::time::Duration::from_millis(5)).await;
            }
            res => return res,
        }
    }
}

pub async fn check_ffmpeg(ffmpeg_cmd: &str) -> bool {
    tokio::time::timeout(
        std::time::Duration::from_secs(5),
        media_command(ffmpeg_cmd).arg("-version").output(),
    )
    .await
    .is_ok_and(|result| result.is_ok_and(|o| o.status.success()))
}

/// Compatibility wrapper: probe failures retain the historical `false` result.
/// Prefer `try_video_has_audio` to distinguish missing audio from probe errors.
pub fn video_has_audio(ffprobe_cmd: &str, video_path: &str) -> bool {
    let mut cmd = std::process::Command::new(ffprobe_cmd);
    cmd.stdin(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .args([
            "-v",
            "error",
            "-show_entries",
            "stream=codec_type",
            "-of",
            "csv=p=0",
            "-i",
            &ffmpeg_safe_path(Path::new(video_path)),
        ]);
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(0x0800_0000);
    }
    let Ok(output) = cmd.output() else {
        return false;
    };
    output.status.success()
        && String::from_utf8_lossy(&output.stdout)
            .lines()
            .any(|line| line.trim() == "audio")
}

pub async fn try_video_has_audio(ffprobe_cmd: &str, video_path: &str) -> Result<bool> {
    probe_audio_with_timeout(ffprobe_cmd, video_path, std::time::Duration::from_secs(5))
        .await
        .map(|count| count > 0)
}

pub(crate) async fn probe_audio_with_timeout(
    ffprobe_cmd: &str,
    video_path: &str,
    timeout: std::time::Duration,
) -> Result<usize> {
    let safe_path = ffmpeg_safe_path(Path::new(video_path));
    let run_probe = || {
        media_command(ffprobe_cmd)
            .args([
                "-v",
                "error",
                "-show_entries",
                "stream=codec_type",
                "-of",
                "csv=p=0",
                "-i",
                &safe_path,
            ])
            .output()
    };
    let output = tokio::time::timeout(timeout, async {
        let mut attempts = 0;
        loop {
            match run_probe().await {
                Err(e) if e.raw_os_error() == Some(26) && attempts < 10 => {
                    attempts += 1;
                    tokio::time::sleep(std::time::Duration::from_millis(5)).await;
                }
                res => break res,
            }
        }
    })
    .await
    .context("FFprobe audio probe timed out")?
    .context("Failed to run FFprobe audio probe")?;
    anyhow::ensure!(
        output.status.success(),
        "FFprobe audio probe failed: {}",
        output.status
    );
    Ok(String::from_utf8_lossy(&output.stdout)
        .lines()
        .filter(|line| {
            line.split(',')
                .next()
                .is_some_and(|kind| kind.trim() == "audio")
        })
        .count())
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum H264Encoder {
    #[default]
    Libx264,

    Nvenc,

    Amf,

    Qsv,

    Vaapi,

    VideoToolbox,
}

impl H264Encoder {
    pub fn ffmpeg_name(self) -> &'static str {
        match self {
            Self::Libx264 => "libx264",
            Self::Nvenc => "h264_nvenc",
            Self::Amf => "h264_amf",
            Self::Qsv => "h264_qsv",
            Self::Vaapi => "h264_vaapi",
            Self::VideoToolbox => "h264_videotoolbox",
        }
    }

    /// Human-readable label for logs/UI.
    pub fn label(self) -> &'static str {
        match self {
            Self::Libx264 => "libx264 (CPU)",
            Self::Nvenc => "NVENC (NVIDIA GPU)",
            Self::Amf => "AMF (AMD GPU)",
            Self::Qsv => "Quick Sync (Intel GPU)",
            Self::Vaapi => "VA-API (GPU)",
            Self::VideoToolbox => "VideoToolbox (Apple)",
        }
    }

    pub fn is_hardware(self) -> bool {
        self != Self::Libx264
    }
}

fn safe_h264_preset(preset: &str) -> &'static str {
    match preset.trim() {
        "ultrafast" => "ultrafast",
        "superfast" => "superfast",
        "veryfast" => "veryfast",
        "faster" => "faster",
        "fast" => "fast",
        "medium" => "medium",
        "slow" => "slow",
        "slower" => "slower",
        "veryslow" => "veryslow",
        _ => "veryfast",
    }
}

fn hw_preset_args(encoder: H264Encoder, x264_preset: &str) -> Vec<String> {
    let speed_rank = match safe_h264_preset(x264_preset) {
        "ultrafast" => 0,
        "superfast" => 1,
        "veryfast" => 2,
        "faster" => 3,
        "fast" => 4,
        "medium" => 5,
        "slow" => 6,
        "slower" => 7,
        _ => 8,
    };
    match encoder {
        H264Encoder::Nvenc => {
            let p = ["p1", "p1", "p2", "p3", "p4", "p5", "p6", "p7", "p7"][speed_rank];
            vec!["-preset".into(), p.into()]
        }
        H264Encoder::Qsv => {
            let p = [
                "veryfast", "veryfast", "veryfast", "faster", "fast", "medium", "slow", "slower",
                "veryslow",
            ][speed_rank];
            vec!["-preset".into(), p.into()]
        }
        H264Encoder::Amf => {
            let q = if speed_rank <= 2 {
                "speed"
            } else if speed_rank <= 5 {
                "balanced"
            } else {
                "quality"
            };
            vec!["-quality".into(), q.into()]
        }

        _ => Vec::new(),
    }
}

async fn test_h264_encoder(
    ffmpeg_cmd: &str,
    encoder: H264Encoder,
    cancel: &CancellationToken,
) -> bool {
    if cancel.is_cancelled() {
        return false;
    }
    let mut cmd = media_command(ffmpeg_cmd);
    cmd.args([
        "-nostdin",
        "-loglevel",
        "error",
        "-f",
        "lavfi",
        "-i",
        "color=black:s=256x144:d=0.2",
    ]);
    if encoder == H264Encoder::Vaapi {
        cmd.args([
            "-init_hw_device",
            "vaapi=va",
            "-filter_hw_device",
            "va",
            "-vf",
            "format=nv12,hwupload",
        ]);
    }
    cmd.args(["-c:v", encoder.ffmpeg_name(), "-f", "null", "-"]);
    cmd.kill_on_drop(true);
    let Ok(mut child) = cmd
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .spawn()
    else {
        return false;
    };
    tokio::select! {
        _ = cancel.cancelled() => {
            let _ = child.kill().await;
            let _ = child.wait().await;
            false
        }
        res = tokio::time::timeout(std::time::Duration::from_secs(5), child.wait()) => match res {
            Ok(Ok(status)) => status.success(),
            _ => {
                let _ = child.kill().await;
                let _ = child.wait().await;
                false
            }
        }
    }
}

pub async fn detect_h264_encoder(ffmpeg_cmd: &str) -> H264Encoder {
    detect_h264_encoder_cancellable(ffmpeg_cmd, &CancellationToken::new()).await
}

pub(crate) async fn detect_h264_encoder_cancellable(
    ffmpeg_cmd: &str,
    cancel: &CancellationToken,
) -> H264Encoder {
    #[cfg(target_os = "macos")]
    let candidates = [H264Encoder::VideoToolbox];
    #[cfg(windows)]
    let candidates = [H264Encoder::Nvenc, H264Encoder::Qsv, H264Encoder::Amf];
    #[cfg(all(unix, not(target_os = "macos")))]
    let candidates = [H264Encoder::Nvenc, H264Encoder::Vaapi, H264Encoder::Qsv];

    for encoder in candidates {
        if cancel.is_cancelled() {
            break;
        }
        if test_h264_encoder(ffmpeg_cmd, encoder, cancel).await {
            return encoder;
        }
    }
    H264Encoder::Libx264
}

#[derive(Debug, Clone)]
pub struct VideoStreamInfo {
    pub width: u32,
    pub height: u32,
    pub codec: String,
    pub duration_secs: f64,
}

pub async fn probe_video_stream(ffprobe_cmd: &str, video_path: &str) -> Option<VideoStreamInfo> {
    probe_video_stream_cancellable(ffprobe_cmd, video_path, &CancellationToken::new()).await
}

pub(crate) async fn probe_video_stream_cancellable(
    ffprobe_cmd: &str,
    video_path: &str,
    cancel: &CancellationToken,
) -> Option<VideoStreamInfo> {
    if cancel.is_cancelled() {
        return None;
    }
    let safe_path = ffmpeg_safe_path(Path::new(video_path));
    let mut cmd = media_command(ffprobe_cmd);
    cmd.args([
        "-v",
        "error",
        "-select_streams",
        "v:0",
        "-show_entries",
        "stream=width,height,codec_name:format=duration",
        "-of",
        "json",
        "-i",
        &safe_path,
    ]);
    cmd.kill_on_drop(true)
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::null());
    let mut child = spawn_retry_etxtbsy(&mut cmd).await.ok()?;
    let stdout = child.stdout.take()?;
    let reader = tokio::spawn(async move { read_bounded_and_drain(stdout, 1024 * 1024).await });
    let status = tokio::select! {
        _ = cancel.cancelled() => {
            let _ = child.kill().await;
            let _ = child.wait().await;
            reader.abort();
            return None;
        }
        res = tokio::time::timeout(std::time::Duration::from_secs(15), child.wait()) => match res {
            Ok(Ok(status)) => status,
            _ => {
                let _ = child.kill().await;
                let _ = child.wait().await;
                reader.abort();
                return None;
            }
        }
    };
    if !status.success() {
        reader.abort();
        return None;
    }
    let (stdout_bytes, truncated) = reader.await.ok()?.ok()?;
    if truncated {
        return None;
    }
    let val: serde_json::Value = serde_json::from_slice(&stdout_bytes).ok()?;
    let stream = val.get("streams")?.as_array()?.first()?;
    let width = stream.get("width")?.as_u64()? as u32;
    let height = stream.get("height")?.as_u64()? as u32;
    let codec = stream.get("codec_name")?.as_str()?.to_string();
    let duration = val
        .get("format")
        .and_then(|f| f.get("duration"))
        .and_then(|d| d.as_str())
        .and_then(|s| s.parse::<f64>().ok())
        .unwrap_or(0.0);

    Some(VideoStreamInfo {
        width,
        height,
        codec,
        duration_secs: duration,
    })
}

pub struct OptimizedVideo {
    pub path: PathBuf,
    pub original_used: bool,
    pub crop_applied: bool,
    _temp_file: Option<tempfile::TempPath>,
}

impl OptimizedVideo {
    pub fn original(path: impl Into<PathBuf>) -> Self {
        Self {
            path: path.into(),
            original_used: true,
            crop_applied: false,
            _temp_file: None,
        }
    }
}

pub fn should_optimize_video(
    info: &VideoStreamInfo,
    target_width: u32,
    target_height: u32,
    crop_bottom: u32,
    _encoder: H264Encoder,
) -> bool {
    if crop_bottom > 0 {
        return true;
    }

    let is_heavy_codec = matches!(
        info.codec.to_lowercase().as_str(),
        "hevc" | "h265" | "av1" | "vp9" | "vp8" | "prores" | "vc1"
    );
    if is_heavy_codec {
        return true;
    }

    if info.width >= target_width.saturating_mul(2)
        || info.height >= target_height.saturating_mul(2)
    {
        return true;
    }

    false
}

#[allow(clippy::too_many_arguments)]
pub async fn optimize_video_source(
    source_path: &str,
    target_width: u32,
    target_height: u32,
    crop_bottom: u32,
    include_audio: bool,
    hw_accel_enabled: bool,
    ffmpeg_cmd: &str,
    ffprobe_cmd: &str,
    cancel: &CancellationToken,
) -> Result<OptimizedVideo> {
    optimize_video_source_with_progress(
        source_path,
        target_width,
        target_height,
        crop_bottom,
        include_audio,
        hw_accel_enabled,
        ffmpeg_cmd,
        ffprobe_cmd,
        cancel,
        &|_, _| {},
    )
    .await
}

#[allow(clippy::too_many_arguments)]
pub async fn optimize_video_source_with_progress(
    source_path: &str,
    target_width: u32,
    target_height: u32,
    crop_bottom: u32,
    include_audio: bool,
    hw_accel_enabled: bool,
    ffmpeg_cmd: &str,
    ffprobe_cmd: &str,
    cancel: &CancellationToken,
    progress: &(dyn Fn(f64, &str) + Send + Sync),
) -> Result<OptimizedVideo> {
    optimize_video_source_with_encoder(
        source_path,
        target_width,
        target_height,
        crop_bottom,
        include_audio,
        (!hw_accel_enabled).then_some(H264Encoder::Libx264),
        ffmpeg_cmd,
        ffprobe_cmd,
        cancel,
        progress,
    )
    .await
}

fn append_optimize_stream_args(args: &mut Vec<String>, include_audio: bool, dest_str: &str) {
    args.extend(["-map".into(), "0:v:0".into()]);
    if include_audio {
        args.extend([
            "-map".into(),
            "0:a?".into(),
            "-c:a".into(),
            "aac".into(),
            "-b:a".into(),
            "192k".into(),
        ]);
    } else {
        args.push("-an".into());
    }
    args.extend(["-sn".into(), "-dn".into(), "-y".into(), dest_str.into()]);
}

/// Reuse a generation-scoped encoder probe; `None` performs detection for
/// standalone callers. Never cache hardware availability across operations.
#[allow(clippy::too_many_arguments)]
pub(crate) async fn optimize_video_source_with_encoder(
    source_path: &str,
    target_width: u32,
    target_height: u32,
    crop_bottom: u32,
    include_audio: bool,
    selected_encoder: Option<H264Encoder>,
    ffmpeg_cmd: &str,
    ffprobe_cmd: &str,
    cancel: &CancellationToken,
    progress: &(dyn Fn(f64, &str) + Send + Sync),
) -> Result<OptimizedVideo> {
    if cancel.is_cancelled() {
        anyhow::bail!("Video preparation cancelled");
    }

    let Some(stream_info) = probe_video_stream_cancellable(ffprobe_cmd, source_path, cancel).await
    else {
        if cancel.is_cancelled() {
            anyhow::bail!("Video preparation cancelled");
        }
        return Ok(OptimizedVideo::original(source_path));
    };

    let encoder = match selected_encoder {
        Some(encoder) => encoder,
        None => detect_h264_encoder_cancellable(ffmpeg_cmd, cancel).await,
    };
    if cancel.is_cancelled() {
        anyhow::bail!("Video preparation cancelled");
    }

    if !should_optimize_video(
        &stream_info,
        target_width,
        target_height,
        crop_bottom,
        encoder,
    ) {
        return Ok(OptimizedVideo::original(source_path));
    }

    // Close the TempFile handle immediately via `into_temp_path()` so FFmpeg `-y`
    // can overwrite the path on Windows without sharing-violation errors.
    let temp_path = tempfile::Builder::new()
        .prefix("vesta_opt_")
        .suffix(".mp4")
        .tempfile()
        .context("Failed to create temporary file for optimized video")?
        .into_temp_path();
    let dest_path = temp_path.to_path_buf();
    let safe_source = ffmpeg_safe_path(Path::new(source_path));
    let safe_dest = ffmpeg_safe_path(&dest_path);

    let target_w = (target_width.max(256) / 2) * 2;
    let target_h = (target_height.max(144) / 2) * 2;

    let mut candidate_args: Vec<(&'static str, Vec<String>)> = Vec::new();

    match encoder {
        H264Encoder::Vaapi => {
            if crop_bottom == 0 {
                let mut full_hw = vec![
                    "-init_hw_device".into(),
                    "vaapi=va".into(),
                    "-filter_hw_device".into(),
                    "va".into(),
                    "-hwaccel".into(),
                    "vaapi".into(),
                    "-hwaccel_output_format".into(),
                    "vaapi".into(),
                    "-i".into(),
                    safe_source.clone(),
                    "-vf".into(),
                    format!("scale_vaapi=w={target_w}:h={target_h}:format=nv12"),
                    "-c:v".into(),
                    "h264_vaapi".into(),
                    "-b:v".into(),
                    "1500k".into(),
                    "-g".into(),
                    "24".into(),
                ];
                append_optimize_stream_args(&mut full_hw, include_audio, &safe_dest);
                candidate_args.push(("vaapi_full_hw", full_hw));
            }

            let vf = if crop_bottom > 0 {
                format!(
                    "crop=in_w:in_h-{crop_bottom}:0:0,scale={target_w}:{target_h},format=nv12,hwupload"
                )
            } else {
                format!("scale={target_w}:{target_h},format=nv12,hwupload")
            };
            let mut sw_hw = vec![
                "-init_hw_device".into(),
                "vaapi=va".into(),
                "-filter_hw_device".into(),
                "va".into(),
                "-i".into(),
                safe_source.clone(),
                "-vf".into(),
                vf,
                "-c:v".into(),
                "h264_vaapi".into(),
                "-b:v".into(),
                "1500k".into(),
                "-g".into(),
                "24".into(),
            ];
            append_optimize_stream_args(&mut sw_hw, include_audio, &safe_dest);
            candidate_args.push(("vaapi_sw_hw", sw_hw));
        }

        H264Encoder::Nvenc => {
            if crop_bottom == 0 {
                let mut hw_nv = vec![
                    "-hwaccel".into(),
                    "cuda".into(),
                    "-i".into(),
                    safe_source.clone(),
                    "-vf".into(),
                    format!("scale={target_w}:{target_h}"),
                    "-c:v".into(),
                    "h264_nvenc".into(),
                    "-preset".into(),
                    "p1".into(),
                    "-b:v".into(),
                    "1500k".into(),
                    "-g".into(),
                    "24".into(),
                ];
                append_optimize_stream_args(&mut hw_nv, include_audio, &safe_dest);
                candidate_args.push(("nvenc_hw", hw_nv));
            }

            let vf = if crop_bottom > 0 {
                format!("crop=in_w:in_h-{crop_bottom}:0:0,scale={target_w}:{target_h}")
            } else {
                format!("scale={target_w}:{target_h}")
            };
            let mut sw_nv = vec![
                "-i".into(),
                safe_source.clone(),
                "-vf".into(),
                vf,
                "-c:v".into(),
                "h264_nvenc".into(),
                "-preset".into(),
                "p1".into(),
                "-b:v".into(),
                "1500k".into(),
                "-g".into(),
                "24".into(),
            ];
            append_optimize_stream_args(&mut sw_nv, include_audio, &safe_dest);
            candidate_args.push(("nvenc_sw", sw_nv));
        }

        H264Encoder::VideoToolbox => {
            let vf = if crop_bottom > 0 {
                format!("crop=in_w:in_h-{crop_bottom}:0:0,scale={target_w}:{target_h}")
            } else {
                format!("scale={target_w}:{target_h}")
            };
            let mut vt = vec![
                "-i".into(),
                safe_source.clone(),
                "-vf".into(),
                vf,
                "-c:v".into(),
                "h264_videotoolbox".into(),
                "-b:v".into(),
                "1500k".into(),
                "-g".into(),
                "24".into(),
            ];
            append_optimize_stream_args(&mut vt, include_audio, &safe_dest);
            candidate_args.push(("videotoolbox", vt));
        }

        H264Encoder::Qsv => {
            let vf = if crop_bottom > 0 {
                format!("crop=in_w:in_h-{crop_bottom}:0:0,scale={target_w}:{target_h}")
            } else {
                format!("scale={target_w}:{target_h}")
            };
            let mut qsv = vec![
                "-init_hw_device".into(),
                "qsv=hw".into(),
                "-filter_hw_device".into(),
                "hw".into(),
                "-i".into(),
                safe_source.clone(),
                "-vf".into(),
                vf,
                "-c:v".into(),
                "h264_qsv".into(),
                "-preset".into(),
                "veryfast".into(),
                "-b:v".into(),
                "1500k".into(),
                "-g".into(),
                "24".into(),
            ];
            append_optimize_stream_args(&mut qsv, include_audio, &safe_dest);
            candidate_args.push(("qsv", qsv));
        }

        H264Encoder::Amf => {
            let vf = if crop_bottom > 0 {
                format!("crop=in_w:in_h-{crop_bottom}:0:0,scale={target_w}:{target_h}")
            } else {
                format!("scale={target_w}:{target_h}")
            };
            let mut amf = vec![
                "-i".into(),
                safe_source.clone(),
                "-vf".into(),
                vf,
                "-c:v".into(),
                "h264_amf".into(),
                "-quality".into(),
                "speed".into(),
                "-b:v".into(),
                "1500k".into(),
                "-g".into(),
                "24".into(),
            ];
            append_optimize_stream_args(&mut amf, include_audio, &safe_dest);
            candidate_args.push(("amf", amf));
        }

        _ => {}
    }

    // Always include fast CPU fallback
    let cpu_vf = if crop_bottom > 0 {
        format!("crop=in_w:in_h-{crop_bottom}:0:0,scale={target_w}:{target_h}")
    } else {
        format!("scale={target_w}:{target_h}")
    };
    let mut cpu = vec![
        "-i".into(),
        safe_source,
        "-vf".into(),
        cpu_vf,
        "-c:v".into(),
        "libx264".into(),
        "-preset".into(),
        "veryfast".into(),
        "-crf".into(),
        "23".into(),
        "-g".into(),
        "24".into(),
    ];
    append_optimize_stream_args(&mut cpu, include_audio, &safe_dest);
    candidate_args.push(("cpu_libx264", cpu));

    for (name, args) in candidate_args {
        if cancel.is_cancelled() {
            anyhow::bail!("Video preparation cancelled");
        }

        let mut cmd = media_command(ffmpeg_cmd);
        cmd.kill_on_drop(true);
        cmd.arg("-nostdin");
        cmd.arg("-loglevel").arg("error");
        cmd.args(["-progress", "pipe:1", "-nostats"]);
        cmd.args(&args);
        cmd.stdout(std::process::Stdio::piped());
        // Drain stderr through output inherited by the parent, preventing a
        // full pipe from stopping FFmpeg while retaining useful diagnostics.
        let mut child = match spawn_retry_etxtbsy(&mut cmd).await {
            Ok(child) => child,
            Err(_) => continue,
        };
        use tokio::io::{AsyncBufReadExt, BufReader};
        let stdout = child
            .stdout
            .take()
            .context("FFmpeg progress pipe unavailable")?;
        let mut lines = BufReader::new(stdout).lines();
        progress(0.0, name);
        loop {
            let line = tokio::select! {
                _ = cancel.cancelled() => {
                    let _ = child.kill().await;
                    let _ = child.wait().await;
                    anyhow::bail!("Video preparation cancelled");
                }
                line = tokio::time::timeout(std::time::Duration::from_secs(60), lines.next_line()) => {
                    match line {
                        Ok(Ok(Some(line))) => line,
                        Ok(Ok(None)) => break,
                        _ => {
                            let _ = child.kill().await;
                            let _ = child.wait().await;
                            break;
                        }
                    }
                }
            };
            if let Some(value) = line.strip_prefix("out_time_us=")
                && let Ok(micros) = value.parse::<f64>()
                && stream_info.duration_secs > 0.0
            {
                progress(
                    (micros / 1_000_000.0 / stream_info.duration_secs * 100.0).clamp(0.0, 99.9),
                    name,
                );
            }
        }
        let res = tokio::select! {
            _ = cancel.cancelled() => {
                let _ = child.kill().await;
                let _ = child.wait().await;
                anyhow::bail!("Video preparation cancelled");
            }
            result = child.wait() => result,
        };
        if let Ok(status) = res
            && status.success()
            && let Ok(meta) = std::fs::metadata(&dest_path)
            && meta.len() > 1000
        {
            progress(100.0, name);
            return Ok(OptimizedVideo {
                path: dest_path,
                original_used: false,
                crop_applied: crop_bottom > 0,
                _temp_file: Some(temp_path),
            });
        }
    }

    eprintln!("Warning: all video optimization attempts failed; using original video source");
    Ok(OptimizedVideo::original(source_path))
}

pub(crate) fn ms_to_ffmpeg_ts(ms: i64) -> String {
    let ms = ms.max(0);
    let total_secs = ms / 1000;
    let millis = ms % 1000;
    let secs = total_secs % 60;
    let mins = (total_secs / 60) % 60;
    let hours = total_secs / 3600;
    format!("{:02}:{:02}:{:02}.{:03}", hours, mins, secs, millis)
}

fn clip_window(
    start_ms: i64,
    end_ms: i64,
    pad_start_ms: i64,
    pad_end_ms: i64,
) -> Result<(String, String)> {
    let actual_start = start_ms.saturating_sub(pad_start_ms).max(0);
    let actual_end = end_ms.saturating_add(pad_end_ms).max(0);
    anyhow::ensure!(
        actual_end > actual_start,
        "Invalid clip window: end ({actual_end}ms) must be greater than start ({actual_start}ms)"
    );
    let duration_ms = actual_end.saturating_sub(actual_start);
    Ok((ms_to_ffmpeg_ts(actual_start), ms_to_ffmpeg_ts(duration_ms)))
}

pub(crate) fn scale_vf(width: u32, height: u32, crop_bottom: u32) -> String {
    let mut filters = Vec::new();
    if crop_bottom > 0 {
        filters.push(format!("crop=in_w:in_h-{crop_bottom}:0:0"));
    }
    filters.push(format!("scale={width}:{height}:flags=bicubic"));
    filters.join(",")
}

async fn run_ffmpeg(
    mut cmd: tokio::process::Command,
    what: &str,
    cancel: &CancellationToken,
) -> Result<()> {
    if cancel.is_cancelled() {
        anyhow::bail!("ffmpeg {what} cancelled");
    }
    cmd.kill_on_drop(true)
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::piped());
    let mut child = spawn_retry_etxtbsy(&mut cmd)
        .await
        .with_context(|| format!("Failed to run ffmpeg for {what}"))?;
    let stderr = child.stderr.take();
    let stderr_task = tokio::spawn(async move {
        match stderr {
            Some(err) => read_bounded_and_drain(err, 64 * 1024)
                .await
                .map(|(buf, _)| buf)
                .unwrap_or_default(),
            None => Vec::new(),
        }
    });
    let status = tokio::select! {
        _ = cancel.cancelled() => {
            let _ = child.kill().await;
            let _ = child.wait().await;
            stderr_task.abort();
            anyhow::bail!("ffmpeg {what} cancelled");
        }
        res = tokio::time::timeout(std::time::Duration::from_secs(120), child.wait()) => match res {
            Ok(Ok(status)) => status,
            Ok(Err(e)) => {
                stderr_task.abort();
                return Err(e).with_context(|| format!("Failed to wait on ffmpeg for {what}"));
            }
            Err(_) => {
                let _ = child.kill().await;
                let _ = child.wait().await;
                stderr_task.abort();
                anyhow::bail!("ffmpeg {what} timed out after 120s");
            }
        }
    };
    if !status.success() {
        let stderr_bytes = stderr_task.await.unwrap_or_default();
        let stderr = String::from_utf8_lossy(&stderr_bytes);
        anyhow::bail!("ffmpeg {what} error: {stderr}");
    }
    let _ = stderr_task.await;
    Ok(())
}

pub(crate) struct AudioClip {
    pub seq: usize,
    pub output: PathBuf,
    pub start_ms: i64,
    pub end_ms: i64,
}

#[allow(clippy::too_many_arguments)]
pub(crate) async fn extract_audio_clips(
    source_path: &str,
    clips: &[AudioClip],
    pad_start_ms: i64,
    pad_end_ms: i64,
    bitrate: u32,
    audio_track_index: Option<usize>,
    format: AudioFormat,
    normalize: bool,
    gain_db: i32,
    ffmpeg_cmd: &str,
    cancel: &CancellationToken,
) -> Result<()> {
    let mut cmd = media_command(ffmpeg_cmd);
    cmd.args(["-nostdin", "-loglevel", "error", "-y"]);
    let source = ffmpeg_safe_path(Path::new(source_path));
    // Independent input seeks preserve the decoder state of single-clip exports.
    for clip in clips {
        let (start, duration) = clip_window(clip.start_ms, clip.end_ms, pad_start_ms, pad_end_ms)?;
        cmd.args(["-ss", &start, "-t", &duration, "-i", &source]);
    }
    for (input, clip) in clips.iter().enumerate() {
        cmd.args(["-vn", "-sn", "-dn"]);
        if clips.len() > 1 || audio_track_index.is_some() {
            cmd.args([
                "-map",
                &format!("{input}:a:{}", audio_track_index.unwrap_or(0)),
            ]);
        }
        cmd.args(["-ac", "2"]);

        // Loudness normalisation rides along with the one encode we already do.
        // Target -14 LUFS (modern web / dialogue standard) and optional gain.
        let mut af_filters = Vec::new();
        if normalize {
            af_filters.push("loudnorm=I=-14:TP=-1.5:LRA=11".to_string());
        }
        if gain_db != 0 {
            af_filters.push(format!("volume={gain_db}dB"));
            af_filters.push("alimiter=limit=-0.2dB".to_string());
        }
        if !af_filters.is_empty() {
            cmd.args(["-af", &af_filters.join(",")]);
        }

        for arg in format.ffmpeg_args(bitrate) {
            cmd.arg(arg);
        }
        cmd.arg(ffmpeg_safe_path(&clip.output));
    }
    run_ffmpeg(cmd, "audio", cancel).await
}

#[allow(clippy::too_many_arguments)]
pub(crate) async fn extract_snapshot(
    video_path: &str,
    output_path: &Path,
    start_ms: i64,
    end_ms: i64,
    width: u32,
    height: u32,
    crop_bottom: u32,
    format: SnapshotFormat,
    quality: u8,
    ffmpeg_cmd: &str,
    cancel: &CancellationToken,
) -> Result<()> {
    let midpoint_ms = start_ms.saturating_add(end_ms.saturating_sub(start_ms) / 2);
    let vf = scale_vf(width, height, crop_bottom);

    let mut cmd = media_command(ffmpeg_cmd);
    cmd.args([
        "-nostdin",
        "-loglevel",
        "error",
        "-y",
        "-ss",
        &ms_to_ffmpeg_ts(midpoint_ms),
        "-i",
        &ffmpeg_safe_path(Path::new(video_path)),
        "-an",
        "-sn",
        "-dn",
        "-vframes",
        "1",
        "-vf",
        &vf,
    ]);
    for arg in format.ffmpeg_args(quality) {
        cmd.arg(arg);
    }
    cmd.arg(ffmpeg_safe_path(output_path));

    run_ffmpeg(cmd, "snapshot", cancel).await
}

#[allow(clippy::too_many_arguments)]
pub(crate) async fn extract_video_clip(
    video_path: &str,
    output_path: &Path,
    start_ms: i64,
    end_ms: i64,
    pad_start_ms: i64,
    pad_end_ms: i64,
    codec: &str,
    preset: &str,
    encoder: H264Encoder,
    video_bitrate: u32,
    audio_bitrate: u32,
    audio_track_index: Option<usize>,
    width: u32,
    height: u32,
    crop_bottom: u32,
    normalize: bool,
    gain_db: i32,
    ffmpeg_cmd: &str,
    cancel: &CancellationToken,
) -> Result<()> {
    let (start_ts, duration_ts) = clip_window(start_ms, end_ms, pad_start_ms, pad_end_ms)?;
    let even_w = (width.max(2) / 2) * 2;
    let even_h = (height.max(2) / 2) * 2;

    let mut cmd = media_command(ffmpeg_cmd);
    cmd.args([
        "-nostdin",
        "-loglevel",
        "error",
        "-y",
        "-ss",
        &start_ts,
        "-t",
        &duration_ts,
        "-i",
        &ffmpeg_safe_path(Path::new(video_path)),
        "-sn",
        "-dn",
    ]);

    let vf = if codec == "h264" && encoder == H264Encoder::Vaapi {
        cmd.args(["-init_hw_device", "vaapi=va", "-filter_hw_device", "va"]);
        format!(
            "{},format=nv12,hwupload",
            scale_vf(even_w, even_h, crop_bottom)
        )
    } else {
        scale_vf(even_w, even_h, crop_bottom)
    };
    cmd.args(["-vf", &vf]);

    let mut af_filters = Vec::new();
    if normalize {
        af_filters.push("loudnorm=I=-14:TP=-1.5:LRA=11".to_string());
    }
    if gain_db != 0 {
        af_filters.push(format!("volume={gain_db}dB"));
        af_filters.push("alimiter=limit=-0.2dB".to_string());
    }
    if !af_filters.is_empty() {
        cmd.args(["-af", &af_filters.join(",")]);
    }

    if let Some(track_index) = audio_track_index {
        let audio_map = format!("0:a:{}", track_index);
        cmd.args(["-map", "0:v:0", "-map", audio_map.as_str()]);
    }

    match codec {
        "h264" => {
            cmd.args(["-c:v", encoder.ffmpeg_name()]);
            if encoder == H264Encoder::Libx264 {
                cmd.args(["-preset", safe_h264_preset(preset)]);
            } else {
                for arg in hw_preset_args(encoder, preset) {
                    cmd.arg(arg);
                }
            }
            cmd.args([
                "-b:v",
                &format!("{}k", video_bitrate),
                "-c:a",
                "aac",
                "-b:a",
                &format!("{}k", audio_bitrate),
            ]);
        }
        _ => {
            cmd.args([
                "-c:v",
                "mpeg4",
                "-b:v",
                &format!("{}k", video_bitrate),
                "-c:a",
                "mp3",
                "-b:a",
                &format!("{}k", audio_bitrate),
            ]);
        }
    }

    cmd.arg(ffmpeg_safe_path(output_path));

    run_ffmpeg(cmd, "video", cancel).await
}

#[allow(clippy::too_many_arguments)]
pub async fn extract_preview_audio_clip(
    source_path: &str,
    output_path: &Path,
    start_ms: i64,
    end_ms: i64,
    pad_start_ms: i64,
    pad_end_ms: i64,
    bitrate: u32,
    audio_track_index: Option<usize>,
    format: AudioFormat,
    normalize: bool,
    gain_db: i32,
    ffmpeg_cmd: &str,
) -> Result<()> {
    extract_audio_clips(
        source_path,
        &[AudioClip {
            seq: 1,
            output: output_path.to_owned(),
            start_ms,
            end_ms,
        }],
        pad_start_ms,
        pad_end_ms,
        bitrate,
        audio_track_index,
        format,
        normalize,
        gain_db,
        ffmpeg_cmd,
        &CancellationToken::new(),
    )
    .await
}

pub async fn extract_preview_snapshot(
    video_path: &str,
    output_path: &Path,
    time_ms: i64,
    ffmpeg_cmd: &str,
) -> Result<()> {
    extract_snapshot(
        video_path,
        output_path,
        time_ms,
        time_ms,
        320,
        180,
        0,
        SnapshotFormat::Jpeg,
        80,
        ffmpeg_cmd,
        &CancellationToken::new(),
    )
    .await
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn mp3_batches_match_independent_seeks_byte_for_byte() {
        if !check_ffmpeg("ffmpeg").await {
            return;
        }
        let dir = tempfile::tempdir().unwrap();
        let source = dir.path().join("two tracks.mkv");
        let status = media_command("ffmpeg")
            .args([
                "-loglevel",
                "error",
                "-f",
                "lavfi",
                "-i",
                "sine=frequency=440:duration=5",
                "-f",
                "lavfi",
                "-i",
                "sine=frequency=880:duration=5",
                "-map",
                "0:a",
                "-map",
                "1:a",
                "-c:a",
                "aac",
            ])
            .arg(&source)
            .status()
            .await
            .unwrap();
        assert!(status.success());
        let source = source.to_str().unwrap();
        let cancel = CancellationToken::new();
        let clips: Vec<_> = [0, 873, 2350, 1640]
            .into_iter()
            .enumerate()
            .map(|(seq, start_ms)| AudioClip {
                seq,
                start_ms,
                end_ms: start_ms + 1100,
                output: dir.path().join(format!("{seq}.mp3")),
            })
            .collect();
        for (track, normalize, gain) in [(0, false, 0), (1, true, 6)] {
            let extract = async |group: &[AudioClip]| {
                extract_audio_clips(
                    source,
                    group,
                    120,
                    70,
                    128,
                    Some(track),
                    AudioFormat::Mp3,
                    normalize,
                    gain,
                    "ffmpeg",
                    &cancel,
                )
                .await
                .unwrap()
            };
            extract(&clips).await;
            for clip in &clips {
                let bytes = std::fs::read(&clip.output).unwrap();
                assert!(!bytes.is_empty());
                extract(std::slice::from_ref(clip)).await;
                assert!(
                    bytes == std::fs::read(&clip.output).unwrap(),
                    "clip {} differs on track {track}",
                    clip.seq
                );
            }
        }
    }

    #[tokio::test]
    async fn audio_probe_reports_missing_executable() {
        let directory = tempfile::tempdir().unwrap();
        let missing = directory.path().join("missing-ffprobe");
        assert!(
            try_video_has_audio(missing.to_str().unwrap(), "video.mp4")
                .await
                .is_err()
        );
        assert!(!video_has_audio(missing.to_str().unwrap(), "video.mp4"));
    }

    #[test]
    fn video_has_audio_sync_outside_tokio() {
        let directory = tempfile::tempdir().unwrap();
        let missing = directory.path().join("missing-ffprobe");
        assert!(!video_has_audio(missing.to_str().unwrap(), "video.mp4"));
    }

    #[cfg(unix)]
    fn write_executable_script(path: &Path, content: &str) {
        use std::io::Write;
        use std::os::unix::fs::OpenOptionsExt;
        let mut file = std::fs::OpenOptions::new()
            .create(true)
            .truncate(true)
            .write(true)
            .mode(0o700)
            .open(path)
            .unwrap();
        file.write_all(content.as_bytes()).unwrap();
        file.sync_all().unwrap();
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn audio_probe_distinguishes_streams_failures_and_timeout() {
        let directory = tempfile::tempdir().unwrap();
        for (index, (body, expected)) in [
            ("printf 'video\\naudio\\n'", Some(true)),
            ("printf 'video\\n'", Some(false)),
            ("printf 'notaudio\\n'", Some(false)),
            ("printf 'audio\\n'; exit 1", None),
        ]
        .into_iter()
        .enumerate()
        {
            // Each scenario gets a fresh inode; never rewrite a recently executed file.
            let script = directory.path().join(format!("ffprobe-{index}"));
            let executable = script.to_str().unwrap();
            write_executable_script(&script, &format!("#!/bin/sh\n{body}\n"));
            let result = try_video_has_audio(executable, "path with spaces.mp4").await;
            match expected {
                Some(value) => assert_eq!(result.unwrap(), value),
                None => assert!(result.is_err()),
            }
        }
        let pid_file = directory.path().join("pid");
        let script = directory.path().join("ffprobe-timeout");
        let executable = script.to_str().unwrap();
        write_executable_script(
            &script,
            &format!(
                "#!/bin/sh\necho $$ > '{}'\nexec sleep 30\n",
                pid_file.display()
            ),
        );
        let result = probe_audio_with_timeout(
            executable,
            "video.mp4",
            std::time::Duration::from_millis(200),
        )
        .await;
        assert!(format!("{:#}", result.unwrap_err()).contains("timed out"));
        let pid = std::fs::read_to_string(pid_file).unwrap();
        for _ in 0..100 {
            let alive = std::process::Command::new("kill")
                .args(["-0", pid.trim()])
                .output()
                .unwrap()
                .status
                .success();
            if !alive {
                return;
            }
            tokio::time::sleep(std::time::Duration::from_millis(10)).await;
        }
        panic!("Timed-out FFprobe remained alive");
    }

    #[tokio::test]
    async fn preparation_reports_completion_and_honors_cancellation() {
        let directory = tempfile::tempdir().unwrap();
        let input = directory.path().join("input.mp4");
        let status = std::process::Command::new("ffmpeg")
            .args([
                "-nostdin",
                "-v",
                "error",
                "-f",
                "lavfi",
                "-i",
                "testsrc2=size=320x240:duration=1",
                "-c:v",
                "libx264",
                "-y",
            ])
            .arg(&input)
            .status()
            .expect("FFmpeg is required for the preparation integration test");
        assert!(status.success());
        let progress = std::sync::Mutex::new(Vec::new());
        let cancel = CancellationToken::new();
        let prepared = optimize_video_source_with_progress(
            input.to_str().unwrap(),
            256,
            144,
            2,
            false,
            false,
            "ffmpeg",
            "ffprobe",
            &cancel,
            &|percent, _| {
                progress.lock().unwrap().push(percent);
            },
        )
        .await
        .unwrap();
        assert!(!prepared.original_used);
        assert_eq!(progress.lock().unwrap().last(), Some(&100.0));
        let cancelled = optimize_video_source_with_progress(
            input.to_str().unwrap(),
            256,
            144,
            2,
            false,
            false,
            "ffmpeg",
            "ffprobe",
            &cancel,
            &|_, _| {
                cancel.cancel();
            },
        )
        .await;
        assert!(cancelled.is_err());
    }

    #[test]
    fn modest_h264_sources_do_not_need_full_film_conversion() {
        let info = VideoStreamInfo {
            width: 512,
            height: 304,
            codec: "h264".into(),
            duration_secs: 6000.0,
        };
        assert!(!should_optimize_video(
            &info,
            480,
            270,
            0,
            H264Encoder::Vaapi
        ));
        assert!(should_optimize_video(
            &VideoStreamInfo {
                codec: "hevc".into(),
                ..info.clone()
            },
            480,
            270,
            0,
            H264Encoder::Libx264
        ));
        assert!(should_optimize_video(
            &info,
            480,
            270,
            20,
            H264Encoder::Libx264
        ));
    }

    #[test]
    fn filenames_carry_the_extension_of_their_format() {
        assert_eq!(
            media_filename(MediaKind::Audio(AudioFormat::Opus), "Deck", 3, 42),
            "Deck_003_0042.opus"
        );
        assert_eq!(
            media_filename(MediaKind::Snapshot(SnapshotFormat::Webp), "Deck", 3, 42),
            "Deck_003_0042.webp"
        );
        assert_eq!(
            media_filename(MediaKind::Snapshot(SnapshotFormat::Jpeg), "Deck", 1, 1),
            "Deck_001_0001.jpg"
        );
    }

    #[test]
    fn sequence_and_episode_stay_zero_padded() {
        // Anki sorts these as strings; losing the padding reorders the deck.
        assert_eq!(
            media_filename(MediaKind::Audio(AudioFormat::Mp3), "D", 1, 7),
            "D_001_0007.mp3"
        );
        assert_eq!(
            media_filename(MediaKind::Audio(AudioFormat::Mp3), "D", 12, 1234),
            "D_012_1234.mp3"
        );
    }

    #[test]
    fn video_extension_follows_codec() {
        assert_eq!(video_clip_extension("h264"), "mp4");
        assert_eq!(video_clip_extension("mpeg4"), "avi");
    }

    #[tokio::test]
    async fn detects_vaapi_on_linux_when_available() {
        let cancel = CancellationToken::new();
        let enc = detect_h264_encoder("ffmpeg").await;
        #[cfg(all(unix, not(target_os = "macos")))]
        {
            if test_h264_encoder("ffmpeg", H264Encoder::Vaapi, &cancel).await {
                assert!(enc.is_hardware());
                if !test_h264_encoder("ffmpeg", H264Encoder::Nvenc, &cancel).await {
                    assert_eq!(enc, H264Encoder::Vaapi);
                }
            }
        }
        #[cfg(not(all(unix, not(target_os = "macos"))))]
        let _ = (enc, cancel);
    }

    #[tokio::test]
    async fn probes_detour_video_stream() {
        let path = "../../Test_Subs/FILM/Detour(1945).mp4";
        if Path::new(path).exists() {
            let info = probe_video_stream("ffprobe", path).await.expect("probed");
            assert_eq!(info.width, 412);
            assert_eq!(info.height, 300);
            assert_eq!(info.codec, "h264");
            assert!(info.duration_secs > 4000.0);
        }
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn multi_audio_track_clip_and_optimize_preserve_audio_selection() {
        let dir = tempfile::tempdir().unwrap();
        let probe_json = dir.path().join("probe.json");
        std::fs::write(
            &probe_json,
            br#"{"streams":[{"width":1920,"height":1080,"codec_name":"hevc"}],"format":{"duration":"12.5"}}"#,
        )
        .unwrap();
        let args_log = dir.path().join("ffmpeg.log");
        let ffprobe = dir.path().join("mock-ffprobe");
        let ffmpeg = dir.path().join("mock-ffmpeg");
        write_executable_script(
            &ffprobe,
            &format!("#!/bin/sh\ncat '{}'\n", probe_json.display()),
        );
        write_executable_script(
            &ffmpeg,
            &format!(
                "#!/bin/sh\nprintf '%s\\n' \"$*\" >> '{}'\nfor last do out=\"$last\"; done\nprintf '%02048d' 0 > \"$out\"\n",
                args_log.display()
            ),
        );

        let src = dir.path().join("dual_audio.mkv");
        std::fs::write(&src, b"stub").unwrap();
        let cancel = CancellationToken::new();

        let optimized = optimize_video_source_with_encoder(
            src.to_str().unwrap(),
            854,
            480,
            0,
            true,
            Some(H264Encoder::Libx264),
            ffmpeg.to_str().unwrap(),
            ffprobe.to_str().unwrap(),
            &cancel,
            &|_, _| {},
        )
        .await
        .unwrap();
        assert!(!optimized.original_used);

        let clip_out = dir.path().join("clip.mp4");
        extract_video_clip(
            optimized.path.to_str().unwrap(),
            &clip_out,
            1000,
            2500,
            0,
            0,
            "h264",
            "ultrafast",
            H264Encoder::Libx264,
            800,
            128,
            Some(1),
            640,
            360,
            0,
            false,
            0,
            ffmpeg.to_str().unwrap(),
            &cancel,
        )
        .await
        .unwrap();
        assert!(clip_out.exists());

        let logged = std::fs::read_to_string(&args_log).unwrap();
        let lines: Vec<&str> = logged.lines().collect();
        assert_eq!(lines.len(), 2);
        assert!(lines[0].contains("-map 0:v:0 -map 0:a?"));
        assert!(lines[1].contains("-map 0:v:0 -map 0:a:1"));
        assert!(lines[1].contains("-sn -dn"));
    }

    #[tokio::test]
    async fn read_bounded_and_drain_discards_beyond_cap_and_reports_truncation() {
        let payload = vec![b'x'; 256 * 1024];
        let (buf, truncated) = read_bounded_and_drain(&payload[..], 1024).await.unwrap();
        assert_eq!(buf.len(), 1024);
        assert!(truncated);

        let (exact, truncated_exact) = read_bounded_and_drain(&payload[..1024], 1024)
            .await
            .unwrap();
        assert_eq!(exact.len(), 1024);
        assert!(!truncated_exact);
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn run_ffmpeg_drains_oversized_stderr_without_sigpipe_or_deadlock() {
        let dir = tempfile::tempdir().unwrap();
        let ffmpeg = dir.path().join("noisy-ffmpeg");
        // Write >128 KiB to stderr (well past typical 64 KiB pipe buffer and the 64 KiB cap)
        // before exiting cleanly so any failure to drain would deadlock or SIGPIPE.
        write_executable_script(
            &ffmpeg,
            "#!/bin/sh\nhead -c 200000 /dev/zero | tr '\\0' 'e' >&2\nexit 0\n",
        );
        let cmd = media_command(ffmpeg.to_str().unwrap());
        tokio::time::timeout(
            std::time::Duration::from_secs(5),
            run_ffmpeg(cmd, "drain-test", &CancellationToken::new()),
        )
        .await
        .expect("timed out draining stderr")
        .unwrap();
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn extract_preview_snapshot_seeks_to_exact_midpoint_and_passes_safe_paths() {
        let dir = tempfile::tempdir().unwrap();
        let args_log = dir.path().join("args.log");
        let ffmpeg = dir.path().join("mock-ffmpeg");
        write_executable_script(
            &ffmpeg,
            &format!(
                "#!/bin/sh\nprintf '%s\\n' \"$*\" > '{}'\n",
                args_log.display()
            ),
        );
        let out = dir.path().join("preview.jpg");
        extract_preview_snapshot("-dash.mp4", &out, 12_345, ffmpeg.to_str().unwrap())
            .await
            .unwrap();
        let logged = std::fs::read_to_string(&args_log).unwrap();
        assert!(logged.contains("-ss 00:00:12.345"));
        assert!(logged.contains("-i ./-dash.mp4"));
    }

    #[test]
    fn ffmpeg_safe_path_prefixes_only_risky_relative_paths() {
        assert_eq!(ffmpeg_safe_path(Path::new("-evil.mp4")), "./-evil.mp4");
        assert_eq!(
            ffmpeg_safe_path(Path::new("http:evil.mp4")),
            "./http:evil.mp4"
        );
        assert_eq!(ffmpeg_safe_path(Path::new("normal.mp4")), "normal.mp4");
        assert_eq!(
            ffmpeg_safe_path(Path::new("/abs/-dash:colon.mp4")),
            "/abs/-dash:colon.mp4"
        );
    }

    #[test]
    fn safe_h264_preset_allowlists_known_presets() {
        assert_eq!(safe_h264_preset("slow"), "slow");
        assert_eq!(safe_h264_preset("ultrafast"), "ultrafast");
        assert_eq!(safe_h264_preset("-invalid"), "veryfast");
    }

    #[test]
    fn clip_window_uses_saturating_math_and_rejects_empty_ranges() {
        assert!(clip_window(2000, 1000, 0, 0).is_err());
        assert!(clip_window(1000, 1000, 0, 0).is_err());
        assert!(clip_window(i64::MIN, i64::MIN + 10, 100, -50).is_err());
        let (start, dur) = clip_window(1000, 2000, 500, 500).unwrap();
        assert_eq!(start, "00:00:00.500");
        assert_eq!(dur, "00:00:02.000");
    }

    #[test]
    fn should_optimize_video_handles_large_target_dimensions_without_overflow() {
        let info = VideoStreamInfo {
            width: 1920,
            height: 1080,
            codec: "h264".into(),
            duration_secs: 10.0,
        };
        assert!(!should_optimize_video(
            &info,
            u32::MAX,
            u32::MAX,
            0,
            H264Encoder::Libx264
        ));
    }
}
