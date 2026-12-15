//! On-demand "worker" binaries for GPU backends that aren't linked into the
//! launcher itself.
//!
//! The launcher only ships CPU+Vulkan in-process (see `Cargo.toml`). CUDA,
//! ROCm and SYCL each need their own toolchain at *compile* time and — per
//! a known whisper.cpp/ggml build-system limitation — ROCm can't safely
//! share a compile with CUDA in the same binary (it overrides the whole
//! project's C/C++ compiler). Rather than gamble on a single binary that
//! links all of them, each backend stays a separate build, exactly like
//! today: what changes is that build is `cli/vesta-transcribe-cli` (the exact
//! CLI/pipeline the main Vesta app uses, so the benchmark can never drift
//! from what users actually get) instead of a whole extra Tauri app bundle.
//!
//! At runtime the launcher detects matching hardware (`hardware.rs`),
//! downloads the matching worker binary from the same GitHub release the
//! launcher itself was published from, sha256-verifies it, caches it in the
//! app data dir, and runs it as a subprocess with `--json` so its output
//! slots into the same progress/result events as the in-process variants.

use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::sync::LazyLock;
use std::time::Duration;

use futures::{Stream, StreamExt};
use serde::Deserialize;
use sha2::{Digest, Sha256};
use tauri::{AppHandle, Manager};
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader, BufWriter};

const MAX_WORKER_BYTES: u64 = 512 * 1024 * 1024;

static WORKER_HTTP_CLIENT: LazyLock<Result<reqwest::Client, String>> = LazyLock::new(|| {
    reqwest::Client::builder()
        .connect_timeout(Duration::from_secs(15))
        .build()
        .map_err(|e| format!("Failed to initialize HTTP client: {e}"))
});

fn http_client() -> Result<&'static reqwest::Client, String> {
    WORKER_HTTP_CLIENT.as_ref().map_err(Clone::clone)
}

fn parse_sha256_checksum(text: &str) -> Result<String, String> {
    let token = text
        .split_whitespace()
        .next()
        .ok_or_else(|| "Published SHA-256 checksum file is empty".to_string())?;
    if token.len() != 64 || !token.bytes().all(|b| b.is_ascii_hexdigit()) {
        return Err(format!("Malformed published SHA-256 checksum '{token}'"));
    }
    Ok(token.to_ascii_lowercase())
}

use vesta_transcribe::pipeline::{ProgressUpdate, TranscriptionConfig, TranscriptionOutcome};

const RELEASE_BASE: &str =
    "https://github.com/vesta-learning/vesta/releases/download/whisper-bench-latest";

#[derive(Clone, Copy)]
pub struct Backend {
    pub id: &'static str,
    #[allow(dead_code)]
    pub display: &'static str,
}

/// GPU backends the launcher can fetch a worker for. Order is also the
/// order they're attempted in.
pub const BACKENDS: &[Backend] = &[
    Backend {
        id: "cuda",
        display: "CUDA",
    },
    Backend {
        id: "rocm",
        display: "ROCm",
    },
    Backend {
        id: "sycl",
        display: "SYCL (Intel)",
    },
];

/// ROCm on Windows is a known upstream build limitation (whisper.cpp#2202:
/// ROCm 5.7's hipBLAS doesn't link on Windows) — CI never publishes a
/// Windows ROCm worker, so don't try to fetch one.
pub fn applies_to_this_os(backend_id: &str) -> bool {
    !(backend_id == "rocm" && cfg!(windows))
}

pub fn hardware_wants(backend_id: &str, hw: &crate::hardware::DetectedHardware) -> bool {
    match backend_id {
        "cuda" => hw.nvidia,
        "rocm" => hw.amd,
        "sycl" => hw.intel_gpu,
        _ => false,
    }
}

fn os_slug() -> &'static str {
    if cfg!(windows) { "windows" } else { "linux" }
}

fn asset_name(backend_id: &str) -> String {
    let ext = if cfg!(windows) { ".exe" } else { "" };
    format!("srt-transcribe-{backend_id}-{}{ext}", os_slug())
}

fn cached_path(app: &AppHandle, backend_id: &str) -> Result<PathBuf, String> {
    let dir = app
        .path()
        .app_local_data_dir()
        .map_err(|e| format!("Failed to get app data dir: {e}"))?
        .join("workers");
    let file = if cfg!(windows) {
        format!("{backend_id}.exe")
    } else {
        backend_id.to_string()
    };
    Ok(dir.join(file))
}

/// Ensure the worker binary for `backend_id` is present locally, downloading
/// and sha256-verifying it from the release on first use.
pub async fn ensure_worker(
    app: &AppHandle,
    backend_id: &str,
    log: &impl Fn(String),
) -> Result<PathBuf, String> {
    let dest = cached_path(app, backend_id)?;
    if dest.exists() {
        return Ok(dest);
    }
    let parent = dest
        .parent()
        .ok_or_else(|| "Invalid worker cache path".to_string())?;
    std::fs::create_dir_all(parent).map_err(|e| e.to_string())?;

    let asset = asset_name(backend_id);
    let bin_url = format!("{RELEASE_BASE}/{asset}");
    let sha_url = format!("{bin_url}.sha256");

    log(format!("Downloading {backend_id} worker ({asset})..."));
    let sha_text = fetch_text(&sha_url).await.map_err(|e| {
        format!("Failed to fetch mandatory SHA-256 checksum for {backend_id} worker: {e}")
    })?;
    let expected = parse_sha256_checksum(&sha_text)?;

    download_verified_to_file(&bin_url, &asset, &expected, &dest, log).await?;
    log("Checksum OK.".to_string());
    log(format!("{backend_id} worker ready: {}", dest.display()));
    Ok(dest)
}

async fn fetch_text(url: &str) -> Result<String, String> {
    http_client()?
        .get(url)
        .timeout(Duration::from_secs(30))
        .send()
        .await
        .map_err(|e| e.to_string())?
        .error_for_status()
        .map_err(|e| e.to_string())?
        .text()
        .await
        .map_err(|e| e.to_string())
}

fn validate_worker_content_length(
    content_length: Option<u64>,
    max_bytes: u64,
) -> Result<(), String> {
    if content_length.is_some_and(|len| len > max_bytes) {
        return Err(format!(
            "Worker binary download exceeds maximum allowed size of {max_bytes} bytes"
        ));
    }
    Ok(())
}

fn compute_progress_decile(downloaded: u64, total: u64) -> i64 {
    ((u128::from(downloaded) * 10) / u128::from(total)) as i64
}

async fn download_verified_to_file(
    url: &str,
    asset: &str,
    expected_sha256: &str,
    dest: &Path,
    log: &impl Fn(String),
) -> Result<(), String> {
    let response = http_client()?
        .get(url)
        .timeout(Duration::from_secs(300))
        .send()
        .await
        .map_err(|e| format!("Failed to reach {url}: {e}"))?
        .error_for_status()
        .map_err(|e| format!("Download failed for {url}: {e}"))?;
    let total = response.content_length();
    validate_worker_content_length(total, MAX_WORKER_BYTES)?;

    let stream = response
        .bytes_stream()
        .map(|res| res.map_err(|e| e.to_string()));
    stream_verified_to_file(
        stream,
        total,
        asset,
        expected_sha256,
        dest,
        MAX_WORKER_BYTES,
        log,
    )
    .await
}

async fn stream_verified_to_file<S, T, E>(
    mut stream: S,
    total: Option<u64>,
    asset: &str,
    expected_sha256: &str,
    dest: &Path,
    max_bytes: u64,
    log: &impl Fn(String),
) -> Result<(), String>
where
    S: Stream<Item = Result<T, E>> + Unpin,
    T: AsRef<[u8]>,
    E: std::fmt::Display,
{
    let parent = dest
        .parent()
        .ok_or_else(|| "Invalid worker cache path".to_string())?;
    let (std_file, temp_path) = tempfile::NamedTempFile::new_in(parent)
        .map_err(|e| format!("Failed to create temp worker file: {e}"))?
        .into_parts();

    let mut writer = BufWriter::new(tokio::fs::File::from_std(std_file));
    let mut hasher = Sha256::new();
    let mut downloaded: u64 = 0;
    let mut last_decile = -1i64;

    while let Some(chunk) = stream.next().await {
        let chunk = chunk.map_err(|e| e.to_string())?;
        let bytes = chunk.as_ref();
        downloaded = downloaded
            .checked_add(bytes.len() as u64)
            .ok_or_else(|| "Worker download size overflow".to_string())?;
        if downloaded > max_bytes {
            return Err(format!(
                "Worker binary download exceeds maximum allowed size of {max_bytes} bytes"
            ));
        }

        hasher.update(bytes);
        writer
            .write_all(bytes)
            .await
            .map_err(|e| format!("Failed to write temp worker file: {e}"))?;

        if let Some(total) = total.filter(|t| *t > 0) {
            let decile = compute_progress_decile(downloaded, total);
            if decile != last_decile {
                last_decile = decile;
                log(format!("  {}%", (decile * 10).min(100)));
            }
        }
    }

    writer
        .flush()
        .await
        .map_err(|e| format!("Failed to flush temp worker file: {e}"))?;
    let file = writer.into_inner();

    // `finalize()`'s output type doesn't implement `LowerHex` in the
    // resolved sha2/crypto-common version, so hex-encode by hand.
    let actual = hasher
        .finalize()
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect::<String>();
    if actual != expected_sha256 {
        return Err(format!(
            "Checksum mismatch for {asset}: expected {expected_sha256}, got {actual}. \
             The download may be corrupt or the release incomplete — try again."
        ));
    }

    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let mut perms = file
            .metadata()
            .await
            .map_err(|e| format!("Failed to inspect temp worker permissions: {e}"))?
            .permissions();
        perms.set_mode(0o755);
        file.set_permissions(perms)
            .await
            .map_err(|e| format!("Failed to set worker executable permissions: {e}"))?;
    }

    file.sync_all()
        .await
        .map_err(|e| format!("Failed to sync temp worker file: {e}"))?;
    drop(file);

    temp_path.persist(dest).map_err(|e| {
        format!(
            "Failed to install worker binary {}: {}",
            dest.display(),
            e.error
        )
    })?;
    Ok(())
}

/// One JSON line from a worker's stdout: either a progress update or the
/// final result (see `run_json` in `cli/vesta-transcribe-cli`).
#[derive(Deserialize)]
#[serde(untagged)]
enum WorkerLine {
    Progress(ProgressUpdate),
    Result {
        ok: bool,
        outcome: Option<TranscriptionOutcome>,
        error: Option<String>,
    },
}

fn build_worker_args(ffmpeg: &str, config: &TranscriptionConfig) -> Vec<String> {
    let mut args = vec![
        "run".to_string(),
        config.input_path.clone(),
        "--output".to_string(),
        config.output_path.clone(),
        "--model".to_string(),
        config.model.clone(),
        "--language".to_string(),
        config.language.clone(),
        "--ffmpeg".to_string(),
        ffmpeg.to_string(),
        "--json".to_string(),
    ];
    if !config.use_gpu {
        args.push("--no-gpu".to_string());
    }
    if config.vad {
        args.push("--vad".to_string());
    }
    args
}

fn resolve_worker_outcome(
    status: std::process::ExitStatus,
    final_result: Option<Result<TranscriptionOutcome, String>>,
) -> Result<TranscriptionOutcome, String> {
    match final_result {
        Some(Err(msg)) => Err(if status.success() {
            msg
        } else {
            format!("{msg} ({status})")
        }),
        _ if !status.success() => Err(format!("Worker exited with {status}")),
        Some(Ok(outcome)) => Ok(outcome),
        None => Err("Worker exited without reporting a result".to_string()),
    }
}

/// Run one variant through a worker binary, streaming its progress into
/// `on_progress` exactly like the in-process pipeline would.
pub async fn run_worker_variant(
    worker_path: &Path,
    ffmpeg: &str,
    config: &TranscriptionConfig,
    on_progress: impl Fn(ProgressUpdate),
) -> Result<TranscriptionOutcome, String> {
    let mut cmd = tokio::process::Command::new(worker_path);
    cmd.kill_on_drop(true)
        .stdin(Stdio::null())
        .args(build_worker_args(ffmpeg, config))
        .stdout(Stdio::piped())
        // Discarded rather than piped-and-ignored: an unread stderr pipe
        // can fill its OS buffer and deadlock the child if whisper.cpp's
        // own (stderr) logging gets chatty, since nothing here would be
        // draining it while we block reading stdout lines.
        .stderr(Stdio::null());

    let mut child = cmd
        .spawn()
        .map_err(|e| format!("Failed to launch worker {}: {e}", worker_path.display()))?;
    let stdout = child
        .stdout
        .take()
        .ok_or_else(|| "Failed to capture worker stdout pipe".to_string())?;
    let mut lines = BufReader::new(stdout).lines();

    let mut final_result: Option<Result<TranscriptionOutcome, String>> = None;
    while let Some(line) = lines
        .next_line()
        .await
        .map_err(|e| format!("Failed to read worker output: {e}"))?
    {
        match serde_json::from_str::<WorkerLine>(&line) {
            Ok(WorkerLine::Progress(update)) => on_progress(update),
            Ok(WorkerLine::Result { ok, outcome, error }) => {
                final_result = Some(if ok {
                    outcome.ok_or_else(|| "worker reported ok with no outcome".to_string())
                } else {
                    Err(error.unwrap_or_else(|| "worker reported an unspecified error".into()))
                });
            }
            Err(_) => {
                // Non-JSON noise on stdout (shouldn't normally happen in
                // --json mode) — ignore rather than fail the whole variant.
            }
        }
    }

    let status = child
        .wait()
        .await
        .map_err(|e| format!("Worker process error: {e}"))?;

    resolve_worker_outcome(status, final_result)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn test_config(use_gpu: bool, vad: bool) -> TranscriptionConfig {
        let mut cfg: TranscriptionConfig = serde_json::from_value(serde_json::json!({
            "input_path": "in.wav",
            "output_path": "out.srt",
            "model": "tiny",
            "language": "en",
            "translate_to_english": false,
            "word_timestamps": false,
            "max_segment_length": 0
        }))
        .unwrap();
        cfg.use_gpu = use_gpu;
        cfg.vad = vad;
        cfg
    }

    #[test]
    fn build_worker_args_omits_gpu_flag_and_passes_no_gpu_for_cpu() {
        let gpu_args = build_worker_args("ffmpeg", &test_config(true, false));
        assert!(!gpu_args.iter().any(|a| a == "--gpu"));
        assert!(!gpu_args.iter().any(|a| a == "--no-gpu"));
        assert!(!gpu_args.iter().any(|a| a == "--vad"));
        assert!(gpu_args.starts_with(&["run".to_string(), "in.wav".to_string()]));
        assert!(gpu_args.iter().any(|a| a == "--json"));

        let cpu_vad_args = build_worker_args("/opt/ffmpeg", &test_config(false, true));
        assert!(!cpu_vad_args.iter().any(|a| a == "--gpu"));
        assert!(cpu_vad_args.iter().any(|a| a == "--no-gpu"));
        assert!(cpu_vad_args.iter().any(|a| a == "--vad"));
    }

    #[test]
    fn validate_worker_size_and_progress_arithmetic() {
        assert!(validate_worker_content_length(Some(MAX_WORKER_BYTES), MAX_WORKER_BYTES).is_ok());
        assert!(
            validate_worker_content_length(Some(MAX_WORKER_BYTES + 1), MAX_WORKER_BYTES).is_err()
        );
        assert!(validate_worker_content_length(None, MAX_WORKER_BYTES).is_ok());

        assert_eq!(compute_progress_decile(u64::MAX / 2 + 1, u64::MAX), 5);
        assert_eq!(compute_progress_decile(u64::MAX, u64::MAX), 10);
        assert_eq!(compute_progress_decile(100, 100), 10);
    }

    #[tokio::test]
    async fn stream_verified_to_file_verifies_digest_and_cleans_up_on_error() {
        let dir = tempfile::tempdir().unwrap();
        let dest = dir.path().join("worker-bin");
        let payload = b"hello worker bytes";
        let expected_sha = Sha256::digest(payload)
            .iter()
            .map(|b| format!("{b:02x}"))
            .collect::<String>();

        let ok_stream = futures::stream::iter(vec![
            Ok::<_, String>(&payload[..6]),
            Ok::<_, String>(&payload[6..]),
        ]);
        let mut logs = std::cell::RefCell::new(Vec::new());
        stream_verified_to_file(
            ok_stream,
            Some(payload.len() as u64),
            "worker-bin",
            &expected_sha,
            &dest,
            1024,
            &|msg| logs.borrow_mut().push(msg),
        )
        .await
        .unwrap();
        assert_eq!(std::fs::read(&dest).unwrap(), payload);
        assert_eq!(std::fs::read_dir(dir.path()).unwrap().count(), 1);
        assert!(!logs.get_mut().is_empty());

        // Checksum mismatch removes temp file and leaves no dest.
        let bad_dest = dir.path().join("bad-worker");
        let bad_stream = futures::stream::iter(vec![Ok::<_, String>(payload.as_slice())]);
        let err = stream_verified_to_file(
            bad_stream,
            Some(payload.len() as u64),
            "bad-worker",
            &"0".repeat(64),
            &bad_dest,
            1024,
            &|_| {},
        )
        .await
        .unwrap_err();
        assert!(err.contains("Checksum mismatch"));
        assert!(!bad_dest.exists());
        assert_eq!(std::fs::read_dir(dir.path()).unwrap().count(), 1);

        // Size limit exceeded aborts and removes temp file.
        let oversized_dest = dir.path().join("oversized-worker");
        let oversized_stream =
            futures::stream::iter(vec![Ok::<_, String>(b"12345".as_slice()), Ok(b"67890")]);
        let err = stream_verified_to_file(
            oversized_stream,
            None,
            "oversized-worker",
            &expected_sha,
            &oversized_dest,
            8,
            &|_| {},
        )
        .await
        .unwrap_err();
        assert!(err.contains("exceeds maximum allowed size"));
        assert!(!oversized_dest.exists());
        assert_eq!(std::fs::read_dir(dir.path()).unwrap().count(), 1);
    }

    #[test]
    fn parse_sha256_checksum_enforces_valid_64_hex_digest() {
        let valid = "ABCDEF0123456789abcdef0123456789ABCDEF0123456789abcdef0123456789  worker-bin";
        assert_eq!(
            parse_sha256_checksum(valid).unwrap(),
            "abcdef0123456789abcdef0123456789abcdef0123456789abcdef0123456789"
        );
        assert!(parse_sha256_checksum("").is_err());
        assert!(parse_sha256_checksum("not-hex").is_err());
        assert!(parse_sha256_checksum(&"a".repeat(63)).is_err());
        assert!(parse_sha256_checksum(&format!("{}z", "a".repeat(63))).is_err());
    }
}

#[cfg(all(test, unix))]
mod unix_tests {
    use super::*;
    use std::os::unix::fs::PermissionsExt;

    #[tokio::test]
    async fn result_requires_successful_exit_and_preserves_json_error() {
        let config: TranscriptionConfig = serde_json::from_value(serde_json::json!({
            "input_path":"in.wav", "output_path":"out.srt", "model":"tiny", "language":"en",
            "translate_to_english":false, "word_timestamps":false, "max_segment_length":0
        }))
        .unwrap();
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("worker");
        let result = r#"{"ok":true,"outcome":{"output_path":"out.srt","subtitle_count":1,"detected_language":null},"error":null}"#;
        for exit in [0, 7] {
            std::fs::write(
                &path,
                format!("#!/bin/sh\nprintf '%s\\n' '{result}'\nexit {exit}\n"),
            )
            .unwrap();
            std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o700)).unwrap();
            let outcome = run_worker_variant(&path, "ffmpeg", &config, |_| {}).await;
            if exit == 0 {
                assert_eq!(outcome.unwrap().subtitle_count, 1);
            } else {
                assert!(outcome.unwrap_err().contains("exited"));
            }
        }

        let err_json = r#"{"ok":false,"outcome":null,"error":"CUDA initialization failed"}"#;
        std::fs::write(
            &path,
            format!("#!/bin/sh\nprintf '%s\\n' '{err_json}'\nexit 1\n"),
        )
        .unwrap();
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o700)).unwrap();
        let err = run_worker_variant(&path, "ffmpeg", &config, |_| {})
            .await
            .unwrap_err();
        assert!(err.contains("CUDA initialization failed"), "got: {err}");

        std::fs::write(&path, "#!/bin/sh\nprintf '\\377'\n").unwrap();
        assert!(
            run_worker_variant(&path, "ffmpeg", &config, |_| {})
                .await
                .unwrap_err()
                .contains("read worker output")
        );
    }
}
