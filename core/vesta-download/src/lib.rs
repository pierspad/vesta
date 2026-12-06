#![cfg_attr(
    not(test),
    deny(clippy::unwrap_used, clippy::expect_used, clippy::panic)
)]

//! Download mechanics, independent from font/model catalogs and desktop events.
use anyhow::{Context, Result};
use futures::StreamExt;
use std::path::{Path, PathBuf};
use std::sync::LazyLock;
use std::time::{Duration, Instant};
use tokio::io::AsyncWriteExt;
use tokio_util::sync::CancellationToken;

const DEFAULT_MAX_DOWNLOAD_BYTES: u64 = 4 * 1024 * 1024 * 1024;

fn is_https_downgrade<'a>(
    previous_schemes: impl IntoIterator<Item = &'a str>,
    next_scheme: &str,
) -> bool {
    next_scheme.eq_ignore_ascii_case("http")
        && previous_schemes
            .into_iter()
            .any(|scheme| scheme.eq_ignore_ascii_case("https"))
}

static HTTP_CLIENT: LazyLock<std::result::Result<reqwest::Client, String>> = LazyLock::new(|| {
    let redirect_policy = reqwest::redirect::Policy::custom(|attempt| {
        if is_https_downgrade(
            attempt.previous().iter().map(|url| url.scheme()),
            attempt.url().scheme(),
        ) {
            attempt.error("Blocked HTTPS to HTTP redirect downgrade")
        } else {
            reqwest::redirect::Policy::default().redirect(attempt)
        }
    });
    reqwest::Client::builder()
        .connect_timeout(Duration::from_secs(15))
        .read_timeout(Duration::from_secs(30))
        .timeout(Duration::from_secs(3600))
        .redirect(redirect_policy)
        .build()
        .map_err(|error| error.to_string())
});

/// Reuse a nonempty cached file or stream into a unique temporary sibling.
/// Publish only after HTTP, writes and flush succeed. Cancellation includes
/// waiting for headers/body, and dropping the future removes partial files.
/// Concurrent callers never share a temporary file or overwrite a completed one.
pub async fn download_to(
    url: &str,
    path: &Path,
    progress: impl Fn(u32),
    cancel: Option<&CancellationToken>,
) -> Result<PathBuf> {
    download_to_file_with_limit(url, path, progress, cancel, DEFAULT_MAX_DOWNLOAD_BYTES).await
}

pub(crate) async fn download_to_file_with_limit(
    url: &str,
    path: &Path,
    progress: impl Fn(u32),
    cancel: Option<&CancellationToken>,
    max_bytes: u64,
) -> Result<PathBuf> {
    let download = async {
        match tokio::fs::metadata(path).await {
            Ok(metadata) => {
                anyhow::ensure!(
                    metadata.is_file() && metadata.len() > 0,
                    "Cached download is not a nonempty file: {}",
                    path.display()
                );
                progress(100);
                return Ok(path.to_path_buf());
            }
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
            Err(error) => return Err(error).context("Failed to inspect cached download"),
        }
        let client = HTTP_CLIENT
            .as_ref()
            .map_err(|error| anyhow::anyhow!("Failed to create download client: {error}"))?;
        let response = client
            .get(url)
            .send()
            .await
            .context("Failed to send download request")?
            .error_for_status()
            .context("Download HTTP error")?;
        let total = response.content_length();
        if let Some(total) = total {
            anyhow::ensure!(
                total <= max_bytes,
                "Download exceeds max allowed size ({total} > {max_bytes} bytes)"
            );
        }
        let parent = path
            .parent()
            .filter(|p| !p.as_os_str().is_empty())
            .unwrap_or(Path::new("."));
        tokio::fs::create_dir_all(parent)
            .await
            .context("Failed to create download directory")?;
        let parent_owned = parent.to_path_buf();
        let named_temp = tokio::task::spawn_blocking(move || {
            tempfile::Builder::new()
                .prefix(".vesta-download-")
                .tempfile_in(&parent_owned)
        })
        .await
        .context("Failed to join temporary download file task")?
        .context("Failed to create download temporary file")?;
        let (std_file, temporary) = named_temp.into_parts();
        let tokio_file = tokio::fs::File::from_std(std_file);
        let mut writer = tokio::io::BufWriter::with_capacity(64 * 1024, tokio_file);
        let mut stream = response.bytes_stream();
        let mut downloaded = 0u64;
        let mut last_emit = Instant::now();
        progress(0);
        while let Some(chunk) = stream.next().await {
            let chunk = chunk.context("Failed to read download chunk")?;
            let next_downloaded = downloaded
                .checked_add(chunk.len() as u64)
                .ok_or_else(|| anyhow::anyhow!("Download size overflow"))?;
            anyhow::ensure!(
                next_downloaded <= max_bytes,
                "Download exceeds max allowed size ({max_bytes} bytes)"
            );
            writer
                .write_all(&chunk)
                .await
                .context("Failed to write download chunk")?;
            downloaded = next_downloaded;
            if let Some(total) = total.filter(|total| *total > 0)
                && last_emit.elapsed() >= Duration::from_millis(150)
            {
                // Completion is emitted only after successful publication.
                progress(((u128::from(downloaded) * 100 / u128::from(total)).min(99)) as u32);
                last_emit = Instant::now();
            }
        }
        anyhow::ensure!(downloaded > 0, "Download was empty");
        if let Some(total) = total {
            anyhow::ensure!(
                downloaded == total,
                "Download truncated: expected {total} bytes, got {downloaded} bytes"
            );
        }
        writer.flush().await.context("Failed to flush download")?;
        let file = writer.into_inner();
        file.sync_all()
            .await
            .context("Failed to synchronize download")?;
        drop(file);
        let dest_path = path.to_path_buf();
        tokio::task::spawn_blocking(move || publish_download(temporary, &dest_path))
            .await
            .context("Failed to join download publish task")??;
        progress(100);
        Ok(path.to_path_buf())
    };
    if let Some(cancel) = cancel {
        tokio::select! {
            biased;
            _ = cancel.cancelled() => anyhow::bail!("Download cancelled"),
            result = download => result,
        }
    } else {
        download.await
    }
}

fn publish_download(temporary: tempfile::TempPath, path: &Path) -> Result<()> {
    match temporary.persist_noclobber(path) {
        Ok(()) => Ok(()),
        Err(error) if error.error.kind() == std::io::ErrorKind::AlreadyExists => {
            let metadata = std::fs::metadata(path)?;
            anyhow::ensure!(
                metadata.is_file() && metadata.len() > 0,
                "Concurrent download destination is not a nonempty file"
            );
            Ok(())
        }
        Err(error)
            if matches!(
                error.error.kind(),
                std::io::ErrorKind::PermissionDenied | std::io::ErrorKind::Unsupported
            ) =>
        {
            // Filesystems like FAT32, exFAT, or FUSE may return EPERM or EOPNOTSUPP
            // for RENAME_NOREPLACE / hard_link used by persist_noclobber.
            match std::fs::symlink_metadata(path) {
                Ok(metadata) => {
                    anyhow::ensure!(
                        metadata.is_file() && metadata.len() > 0,
                        "Concurrent download destination is not a nonempty file"
                    );
                    Ok(())
                }
                Err(meta_err) if meta_err.kind() == std::io::ErrorKind::NotFound => error
                    .path
                    .persist(path)
                    .map_err(|persist_err| persist_err.error)
                    .context("Failed to publish download"),
                Err(meta_err) => Err(meta_err).context("Failed to inspect download destination"),
            }
        }
        Err(error) => Err(error.error).context("Failed to publish download"),
    }
}

#[cfg(test)]
mod tests;
