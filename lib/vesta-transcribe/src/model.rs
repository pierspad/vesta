use anyhow::{Context as _, Result, anyhow};
use serde::{Deserialize, Serialize};
use std::path::PathBuf;
use tokio_util::sync::CancellationToken;
use vesta_download::download_to;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct WhisperModelInfo {
    pub id: String,
    pub name: String,
    pub size: String,
    pub speed: String,
    pub downloaded: bool,
}

pub const WHISPER_MODELS: &[(&str, &str, &str, &str)] = &[
    ("tiny", "Tiny", "~75 MB", "~32x"),
    ("base", "Base", "~150 MB", "~16x"),
    ("small", "Small", "~500 MB", "~6x"),
    ("medium", "Medium", "~1.5 GB", "~2x"),
    ("large", "Large", "~3 GB", "~1x"),
];

pub fn get_models_dir() -> Result<PathBuf> {
    let cache_dir = dirs::cache_dir().unwrap_or_else(|| {
        PathBuf::from(std::env::var("HOME").unwrap_or_else(|_| ".".to_string())).join(".cache")
    });
    Ok(cache_dir.join("whisper"))
}

pub fn model_file_path(model_id: &str) -> Result<PathBuf> {
    validate_model_id(model_id)?;
    let models_dir = get_models_dir()?;
    let filename = if model_id == "large" {
        "ggml-large-v3.bin".to_string()
    } else {
        format!("ggml-{model_id}.bin")
    };
    Ok(models_dir.join(filename))
}

pub fn validate_model_id(model_id: &str) -> Result<()> {
    if WHISPER_MODELS.iter().any(|(id, _, _, _)| *id == model_id) {
        Ok(())
    } else {
        Err(anyhow!("Unknown Whisper model: {model_id}"))
    }
}

pub fn list_models() -> Result<Vec<WhisperModelInfo>> {
    let mut result = Vec::new();
    for &(id, name, size, speed) in WHISPER_MODELS {
        let downloaded = model_file_path(id).is_ok_and(|path| path.exists());

        result.push(WhisperModelInfo {
            id: id.to_string(),
            name: name.to_string(),
            size: size.to_string(),
            speed: speed.to_string(),
            downloaded,
        });
    }
    Ok(result)
}

pub fn uninstall_model(model_id: &str) -> Result<bool> {
    validate_model_id(model_id)?;
    remove_if_present(&model_file_path(model_id)?)
}

pub const VAD_MODELS: &[(&str, &str, &str, &str)] = &[(
    "v6.2.0",
    "ggml-silero-v6.2.0.bin",
    "https://huggingface.co/ggml-org/whisper-vad/resolve/main/ggml-silero-v6.2.0.bin",
    "~0.9 MB",
)];

pub const DEFAULT_VAD_MODEL_ID: &str = "v6.2.0";

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct VadModelInfo {
    pub id: String,
    pub size: String,
    pub downloaded: bool,
}

fn vad_model_entry(
    id: &str,
) -> Result<&'static (&'static str, &'static str, &'static str, &'static str)> {
    VAD_MODELS
        .iter()
        .find(|(entry_id, _, _, _)| *entry_id == id)
        .ok_or_else(|| anyhow!("Unknown VAD model: {id}"))
}

/// Path where a given Silero VAD variant is (or would be) stored.
pub fn vad_model_path(id: &str) -> Result<PathBuf> {
    let (_, filename, _, _) = vad_model_entry(id)?;
    Ok(get_models_dir()?.join(filename))
}

/// Whether a given Silero VAD variant is present on disk.
pub fn vad_model_installed(id: &str) -> bool {
    id == "webrtc" || vad_model_path(id).is_ok_and(|p| p.exists())
}

/// List every known VAD variant with its download status.
pub fn list_vad_models() -> Vec<VadModelInfo> {
    let mut models: Vec<_> = VAD_MODELS
        .iter()
        .map(|&(id, _, _, size)| VadModelInfo {
            id: id.to_string(),
            size: size.to_string(),
            downloaded: vad_model_installed(id),
        })
        .collect();
    models.push(VadModelInfo {
        id: "webrtc".into(),
        size: String::new(),
        downloaded: true,
    });
    models
}

/// Delete a given Silero VAD variant. Returns `true` if a file was removed.
pub fn uninstall_vad_model(id: &str) -> Result<bool> {
    remove_if_present(&vad_model_path(id)?)
}

/// Download a given Silero VAD variant with progress reporting and cancellation.
pub async fn download_vad_model<F>(
    id: &str,
    progress_callback: F,
    cancel_token: Option<&CancellationToken>,
) -> Result<PathBuf>
where
    F: Fn(u32) + Send + 'static,
{
    let (_, _, url, _) = vad_model_entry(id)?;
    let path = vad_model_path(id)?;
    download_to(url, &path, progress_callback, cancel_token).await
}

fn remove_if_present(path: &std::path::Path) -> Result<bool> {
    match std::fs::remove_file(path) {
        Ok(()) => Ok(true),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(false),
        Err(error) => {
            Err(error).with_context(|| format!("Failed to remove model file: {}", path.display()))
        }
    }
}

pub async fn download_model<F>(
    model_id: &str,
    progress_callback: F,
    cancel_token: Option<&CancellationToken>,
) -> Result<PathBuf>
where
    F: Fn(u32) + Send + 'static,
{
    validate_model_id(model_id)?;
    let path = model_file_path(model_id)?;

    let url_id = if model_id == "large" {
        "large-v3"
    } else {
        model_id
    };
    let url =
        format!("https://huggingface.co/ggerganov/whisper.cpp/resolve/main/ggml-{url_id}.bin");

    download_to(&url, &path, progress_callback, cancel_token).await
}

/// Reuse a small CPU model across transcription and auto-sync, never sharing
/// a live context between simultaneous clients. Callers create fresh state.
pub fn cpu_context(
    path: &str,
) -> Result<std::sync::Arc<whisper_rs::WhisperContext>, whisper_rs::WhisperError> {
    use std::{sync::Arc, time::Duration};
    use whisper_rs::{WhisperContext, WhisperContextParameters};
    static CACHE: vesta_resources::ModelCache<FileKey, WhisperContext> =
        vesta_resources::ModelCache::new(Duration::from_secs(60));
    let load = || {
        let mut params = WhisperContextParameters::default();
        params.use_gpu(false);
        WhisperContext::new_with_params(path, params)
    };
    if let Some(key) = file_key(path) {
        CACHE.load(key, true, load)
    } else {
        load().map(Arc::new)
    }
}

#[derive(PartialEq, Eq)]
struct FileKey {
    path: PathBuf,
    len: u64,
    modified: std::time::SystemTime,
    #[cfg(unix)]
    identity: (u64, u64, i64, i64),
    #[cfg(not(unix))]
    created: std::time::SystemTime,
}

fn file_key(path: &str) -> Option<FileKey> {
    #[cfg(unix)]
    use std::os::unix::fs::MetadataExt;
    let path = std::fs::canonicalize(path).ok()?;
    let meta = path.metadata().ok()?;
    if !meta.is_file() || meta.len() == 0 || meta.len() > 160 * 1024 * 1024 {
        return None;
    }
    Some(FileKey {
        path,
        len: meta.len(),
        modified: meta.modified().ok()?,
        #[cfg(unix)]
        identity: (meta.dev(), meta.ino(), meta.ctime(), meta.ctime_nsec()),
        #[cfg(not(unix))]
        created: meta.created().ok()?,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn webrtc_is_available_without_a_downloadable_model_path() {
        assert!(vad_model_installed("webrtc"));
        let entry = list_vad_models()
            .into_iter()
            .find(|model| model.id == "webrtc")
            .unwrap();
        assert!(entry.downloaded);
        assert!(vad_model_path("webrtc").is_err());
    }

    #[test]
    fn paths_require_catalog_model_ids() {
        for id in ["../tiny", "tiny/../../outside", "", "unknown"] {
            assert!(model_file_path(id).is_err());
        }
        assert_eq!(
            model_file_path("tiny").unwrap().file_name().unwrap(),
            "ggml-tiny.bin"
        );
    }

    #[test]
    fn deleted_and_oversized_models_are_not_cached() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("model.bin");
        let path = file.to_str().unwrap();
        std::fs::write(path, b"small").unwrap();
        let key = file_key(path).unwrap();
        std::fs::write(path, b"replacement").unwrap();
        assert!(file_key(path).unwrap() != key);
        std::fs::File::create(path)
            .unwrap()
            .set_len(161 * 1024 * 1024)
            .unwrap();
        assert!(file_key(path).is_none());
        std::fs::remove_file(path).unwrap();
        assert!(file_key(path).is_none());
    }

    #[test]
    #[ignore = "requires VESTA_TEST_WHISPER pointing to a small local CPU model"]
    fn measure_model_reuse() -> anyhow::Result<()> {
        use std::{sync::Arc, time::Instant};
        let path = std::env::var("VESTA_TEST_WHISPER")?;
        let start = Instant::now();
        let first = cpu_context(&path)?;
        let cold = start.elapsed();
        let weak = Arc::downgrade(&first);
        drop(first.create_state()?);
        drop(first);
        let start = Instant::now();
        let next = cpu_context(&path)?;
        eprintln!("Whisper cold {cold:?}, warm {:?}", start.elapsed());
        assert!(Arc::ptr_eq(&weak.upgrade().unwrap(), &next));
        drop(next.create_state()?);
        Ok(())
    }
}
