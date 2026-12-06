use crate::plugins::manifest::PluginManifest;
use crate::plugins::url::ResolvedPluginSource;
use flate2::read::GzDecoder;
use std::fs;
use std::io::{Cursor, Read};
use std::path::{Component, Path, PathBuf};
use std::process::Stdio;
use std::sync::LazyLock;
use std::time::Duration;

/// Maximum allowed uncompressed archive size (100 MB).
const MAX_ARCHIVE_BYTES: u64 = 100 * 1024 * 1024;
/// Maximum allowed number of entries in an archive.
const MAX_ARCHIVE_ENTRIES: usize = 10_000;

static ARCHIVE_HTTP_CLIENT: LazyLock<Result<reqwest::Client, String>> = LazyLock::new(|| {
    reqwest::Client::builder()
        .connect_timeout(Duration::from_secs(15))
        .timeout(Duration::from_secs(45))
        .user_agent("vesta-plugin-manager/1.0")
        .build()
        .map_err(|e| format!("Failed to create HTTP client: {e}"))
});

enum ArchiveDownloadError {
    /// Transport/HTTP availability failure where `git clone` fallback is allowed.
    FallbackEligible(String),
    /// Hard safety rejection (e.g. exceeded `MAX_ARCHIVE_BYTES`) where fallback must NOT run.
    Fatal(String),
}

/// Directories and files excluded when copying local plugin folders.
const EXCLUDED_NAMES: &[&str] = &[
    ".git",
    ".env",
    "node_modules",
    "__pycache__",
    ".venv",
    "venv",
    ".pytest_cache",
    ".DS_Store",
    "target",
];

async fn download_archive_inner(url: &str) -> Result<Vec<u8>, ArchiveDownloadError> {
    let client = ARCHIVE_HTTP_CLIENT
        .as_ref()
        .map_err(|e| ArchiveDownloadError::FallbackEligible(e.clone()))?;

    let mut response = client.get(url).send().await.map_err(|e| {
        ArchiveDownloadError::FallbackEligible(format!(
            "Failed to download archive from {url}: {e}"
        ))
    })?;

    if !response.status().is_success() {
        return Err(ArchiveDownloadError::FallbackEligible(format!(
            "Download failed with status {} for {}",
            response.status(),
            url
        )));
    }

    if let Some(content_len) = response.content_length()
        && content_len > MAX_ARCHIVE_BYTES
    {
        return Err(ArchiveDownloadError::Fatal(format!(
            "Archive size ({content_len} bytes) exceeds safety limit ({MAX_ARCHIVE_BYTES} bytes)"
        )));
    }

    let mut bytes = Vec::new();
    while let Some(chunk) = response.chunk().await.map_err(|e| {
        ArchiveDownloadError::FallbackEligible(format!("Failed to read archive chunk: {e}"))
    })? {
        let next_len = bytes
            .len()
            .checked_add(chunk.len())
            .filter(|&n| n as u64 <= MAX_ARCHIVE_BYTES)
            .ok_or_else(|| {
                ArchiveDownloadError::Fatal(format!(
                    "Archive download exceeds safety limit ({MAX_ARCHIVE_BYTES} bytes)"
                ))
            })?;
        bytes.reserve(next_len - bytes.len());
        bytes.extend_from_slice(&chunk);
    }

    if bytes.is_empty() {
        return Err(ArchiveDownloadError::Fatal(
            "Downloaded archive is empty".to_string(),
        ));
    }

    Ok(bytes)
}

fn validate_git_clone_args(git_url: &str, git_ref: &str) -> Result<(), String> {
    if git_ref.is_empty()
        || git_ref.starts_with('-')
        || git_ref.contains("..")
        || git_ref.chars().any(|c| c.is_whitespace() || c.is_control())
    {
        return Err(format!("Invalid git ref '{git_ref}'"));
    }
    if git_url.starts_with('-')
        || (!git_url.starts_with("https://") && !git_url.starts_with("http://"))
        || git_url.chars().any(|c| c.is_whitespace() || c.is_control())
    {
        return Err(format!(
            "Unsupported or invalid git repository URL '{git_url}'"
        ));
    }
    Ok(())
}

fn validate_cloned_tree(root: &Path, max_bytes: u64) -> Result<(), String> {
    let mut stack = vec![root.to_path_buf()];
    let mut total_bytes: u64 = 0;

    while let Some(dir) = stack.pop() {
        let entries = fs::read_dir(&dir)
            .map_err(|e| format!("Failed to inspect cloned directory {}: {e}", dir.display()))?;
        for entry in entries {
            let entry = entry.map_err(|e| format!("Failed to read cloned entry: {e}"))?;
            let path = entry.path();
            let meta = fs::symlink_metadata(&path)
                .map_err(|e| format!("Failed to inspect cloned path {}: {e}", path.display()))?;
            let file_type = meta.file_type();
            if file_type.is_symlink() {
                return Err(format!(
                    "Cloned plugin repository contains unsupported symlink: {}",
                    path.display()
                ));
            }
            if file_type.is_dir() {
                stack.push(path);
            } else if file_type.is_file() {
                total_bytes = total_bytes
                    .checked_add(meta.len())
                    .filter(|&n| n <= max_bytes)
                    .ok_or_else(|| {
                        format!(
                            "Cloned plugin repository size exceeds safety limit ({max_bytes} bytes)"
                        )
                    })?;
            } else {
                return Err(format!(
                    "Cloned plugin repository contains unsupported entry type: {}",
                    path.display()
                ));
            }
        }
    }

    Ok(())
}

/// Fallback: clones the git repository with `--depth 1` into the destination directory.
pub async fn git_clone_fallback(
    git_url: &str,
    git_ref: &str,
    dest_dir: &Path,
) -> Result<(), String> {
    validate_git_clone_args(git_url, git_ref)?;

    if dest_dir.exists() {
        let _ = fs::remove_dir_all(dest_dir);
    }
    fs::create_dir_all(dest_dir).map_err(|e| format!("Failed to create destination dir: {e}"))?;

    let mut cmd = tokio::process::Command::new("git");
    cmd.arg("clone")
        .arg("-c")
        .arg("core.symlinks=false")
        .arg("--depth")
        .arg("1");

    if git_ref != "HEAD" {
        cmd.arg("--branch").arg(git_ref);
    }

    cmd.arg("--")
        .arg(git_url)
        .arg(dest_dir)
        .env("GIT_TERMINAL_PROMPT", "0")
        .kill_on_drop(true)
        .stdin(Stdio::null());
    #[cfg(windows)]
    cmd.creation_flags(0x0800_0000);

    let output = tokio::time::timeout(Duration::from_secs(60), cmd.output())
        .await
        .map_err(|_| {
            let _ = fs::remove_dir_all(dest_dir);
            "git clone timed out after 60s".to_string()
        })?
        .map_err(|e| {
            let _ = fs::remove_dir_all(dest_dir);
            format!("Failed to execute 'git clone': {e}")
        })?;

    if !output.status.success() {
        let _ = fs::remove_dir_all(dest_dir);
        let stderr = String::from_utf8_lossy(&output.stderr);
        return Err(format!("git clone failed: {stderr}"));
    }

    // Clean up .git directory to save disk space
    let git_dir = dest_dir.join(".git");
    if git_dir.exists() {
        let _ = fs::remove_dir_all(git_dir);
    }

    if let Err(err) = validate_cloned_tree(dest_dir, MAX_ARCHIVE_BYTES) {
        let _ = fs::remove_dir_all(dest_dir);
        return Err(err);
    }

    Ok(())
}

/// Safely checks that a relative path does not escape the destination root.
fn is_safe_path(path: &Path) -> bool {
    for component in path.components() {
        match component {
            Component::Normal(_) => {}
            Component::CurDir => {}
            Component::ParentDir | Component::RootDir | Component::Prefix(_) => return false,
        }
    }
    true
}

/// Checks if bytes start with gzip magic header (0x1F, 0x8B).
fn is_gzip(bytes: &[u8]) -> bool {
    bytes.len() >= 2 && bytes[0] == 0x1f && bytes[1] == 0x8b
}

/// Checks if bytes start with ZIP magic header ('P', 'K', 0x03, 0x04).
fn is_zip(bytes: &[u8]) -> bool {
    bytes.len() >= 4 && bytes[0] == 0x50 && bytes[1] == 0x4b && bytes[2] == 0x03 && bytes[3] == 0x04
}

/// Safely extracts an archive (.tar.gz or .zip) into `dest_dir`, stripping
/// any common single root directory created by GitHub/GitLab tarballs.
pub fn extract_archive(bytes: &[u8], dest_dir: &Path) -> Result<(), String> {
    if dest_dir.exists() {
        let _ = fs::remove_dir_all(dest_dir);
    }
    fs::create_dir_all(dest_dir).map_err(|e| format!("Failed to create destination dir: {e}"))?;

    if is_gzip(bytes) {
        extract_tar_gz(bytes, dest_dir)
    } else if is_zip(bytes) {
        extract_zip(bytes, dest_dir)
    } else {
        extract_tar_gz(bytes, dest_dir).or_else(|_| extract_zip(bytes, dest_dir))
    }
}

fn extract_tar_gz(bytes: &[u8], dest_dir: &Path) -> Result<(), String> {
    extract_tar_gz_with_limit(bytes, dest_dir, MAX_ARCHIVE_BYTES)
}

struct CappedReader<R> {
    inner: R,
    read_bytes: u64,
    max_bytes: u64,
    error_limit: u64,
}

impl<R> CappedReader<R> {
    fn new(inner: R, max_bytes: u64, error_limit: u64) -> Self {
        Self {
            inner,
            read_bytes: 0,
            max_bytes,
            error_limit,
        }
    }
}

impl<R: Read> Read for CappedReader<R> {
    fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
        if buf.is_empty() {
            return Ok(0);
        }
        let n = self.inner.read(buf)?;
        self.read_bytes = self.read_bytes.saturating_add(n as u64);
        if self.read_bytes > self.max_bytes {
            return Err(std::io::Error::other(format!(
                "Archive extracted size exceeds safety limit ({} bytes)",
                self.error_limit
            )));
        }
        Ok(n)
    }
}

fn extract_tar_gz_with_limit(bytes: &[u8], dest_dir: &Path, max_bytes: u64) -> Result<(), String> {
    // Bound raw decompressed tar stream (payload + tar headers/padding) to prevent gzip bombs.
    let max_stream_bytes = max_bytes
        .saturating_mul(2)
        .saturating_add((max_bytes / 4).max(32 * 1024));

    let gz2 = CappedReader::new(GzDecoder::new(bytes), max_stream_bytes, max_bytes);
    let mut archive2 = tar::Archive::new(gz2);
    let mut paths: Vec<PathBuf> = Vec::new();
    let mut entry_count: usize = 0;
    let mut pass1_unpacked_bytes: u64 = 0;

    for entry in archive2
        .entries()
        .map_err(|e| format!("Failed to read tar entries: {e}"))?
    {
        let mut entry = entry.map_err(|e| format!("Corrupted tar entry: {e}"))?;
        entry_count += 1;
        if entry_count > MAX_ARCHIVE_ENTRIES {
            return Err(format!(
                "Archive exceeds maximum entry count ({MAX_ARCHIVE_ENTRIES})"
            ));
        }

        let entry_type = entry.header().entry_type();
        if entry_type.is_pax_global_extensions() {
            continue;
        }

        // Reject symlinks and hardlinks for security
        if entry_type.is_symlink() || entry_type.is_hard_link() {
            return Err("Tar archive contains unsupported symlink or hardlink entry".to_string());
        }

        let path = entry
            .path()
            .map_err(|e| format!("Invalid tar path: {e}"))?
            .into_owned();
        if !is_safe_path(&path) {
            return Err(format!("Unsafe path in archive: {}", path.display()));
        }

        if entry_type.is_file() {
            let header_size = entry.header().size().unwrap_or(0);
            if pass1_unpacked_bytes
                .checked_add(header_size)
                .is_none_or(|n| n > max_bytes)
            {
                return Err(format!(
                    "Archive extracted size exceeds safety limit ({max_bytes} bytes)"
                ));
            }
            let remaining = max_bytes.saturating_sub(pass1_unpacked_bytes);
            let mut limited = Read::take(&mut entry, remaining.saturating_add(1));
            let actual = std::io::copy(&mut limited, &mut std::io::sink())
                .map_err(|e| format!("Failed to scan tar entry {}: {e}", path.display()))?;
            if actual > remaining {
                return Err(format!(
                    "Archive extracted size exceeds safety limit ({max_bytes} bytes)"
                ));
            }
            pass1_unpacked_bytes = pass1_unpacked_bytes
                .checked_add(actual)
                .filter(|&n| n <= max_bytes)
                .ok_or_else(|| {
                    format!("Archive extracted size exceeds safety limit ({max_bytes} bytes)")
                })?;
        }

        paths.push(path);
    }

    let prefix_to_strip = detect_common_prefix(&paths);
    let gz = CappedReader::new(GzDecoder::new(bytes), max_stream_bytes, max_bytes);
    let mut archive = tar::Archive::new(gz);
    let entries = archive
        .entries()
        .map_err(|e| format!("Failed to read tar archive entries: {e}"))?;

    let mut total_unpacked_bytes: u64 = 0;

    for entry in entries {
        let mut entry = entry.map_err(|e| format!("Corrupted tar entry: {e}"))?;
        let entry_type = entry.header().entry_type();
        if entry_type.is_pax_global_extensions() {
            continue;
        }

        if entry_type.is_symlink() || entry_type.is_hard_link() {
            return Err("Tar archive contains unsupported symlink or hardlink entry".to_string());
        }

        let original_path = entry
            .path()
            .map_err(|e| format!("Invalid tar path: {e}"))?
            .into_owned();

        let stripped_path = if let Some(prefix) = &prefix_to_strip {
            match original_path.strip_prefix(prefix) {
                Ok(p) => p.to_path_buf(),
                Err(_) => original_path,
            }
        } else {
            original_path
        };

        if stripped_path.as_os_str().is_empty() {
            continue;
        }

        let target_path = dest_dir.join(&stripped_path);

        if entry_type.is_dir() {
            fs::create_dir_all(&target_path).map_err(|e| {
                format!("Failed to create directory {}: {e}", target_path.display())
            })?;
        } else if entry_type.is_file() {
            let header_size = entry.header().size().unwrap_or(0);
            if total_unpacked_bytes
                .checked_add(header_size)
                .is_none_or(|n| n > max_bytes)
            {
                return Err(format!(
                    "Archive extracted size exceeds safety limit ({max_bytes} bytes)"
                ));
            }

            if let Some(parent) = target_path.parent() {
                fs::create_dir_all(parent).map_err(|e| {
                    format!("Failed to create parent dir {}: {e}", parent.display())
                })?;
            }
            let remaining = max_bytes.saturating_sub(total_unpacked_bytes);
            let mut outfile = fs::File::create(&target_path).map_err(|e| {
                format!(
                    "Failed to create target file {}: {e}",
                    target_path.display()
                )
            })?;
            let mut limited = std::io::Read::take(&mut entry, remaining.saturating_add(1));
            let written = std::io::copy(&mut limited, &mut outfile)
                .map_err(|e| format!("Failed to extract file {}: {e}", target_path.display()))?;
            if written > remaining {
                return Err(format!(
                    "Archive extracted size exceeds safety limit ({max_bytes} bytes)"
                ));
            }
            total_unpacked_bytes = total_unpacked_bytes
                .checked_add(written)
                .filter(|&n| n <= max_bytes)
                .ok_or_else(|| {
                    format!("Archive extracted size exceeds safety limit ({max_bytes} bytes)")
                })?;
            #[cfg(unix)]
            if let Ok(mode) = entry.header().mode() {
                use std::os::unix::fs::PermissionsExt;
                let _ = fs::set_permissions(&target_path, fs::Permissions::from_mode(mode & 0o777));
            }
        }
    }

    Ok(())
}

fn extract_zip(bytes: &[u8], dest_dir: &Path) -> Result<(), String> {
    extract_zip_with_limit(bytes, dest_dir, MAX_ARCHIVE_BYTES)
}

fn extract_zip_with_limit(bytes: &[u8], dest_dir: &Path, max_bytes: u64) -> Result<(), String> {
    let cursor = Cursor::new(bytes);
    let mut archive =
        zip::ZipArchive::new(cursor).map_err(|e| format!("Failed to read zip archive: {e}"))?;

    if archive.len() > MAX_ARCHIVE_ENTRIES {
        return Err(format!(
            "Archive exceeds maximum entry count ({MAX_ARCHIVE_ENTRIES})"
        ));
    }

    let mut paths: Vec<PathBuf> = Vec::new();
    let mut declared_bytes: u64 = 0;

    for i in 0..archive.len() {
        let file = archive
            .by_index(i)
            .map_err(|e| format!("Corrupted zip entry at index {i}: {e}"))?;

        // Check for symlinks
        if let Some(mode) = file.unix_mode()
            && (mode & 0o170000) == 0o120000
        {
            return Err("Zip archive contains unsupported symlink entry".to_string());
        }

        declared_bytes = declared_bytes
            .checked_add(file.size())
            .filter(|&n| n <= max_bytes)
            .ok_or_else(|| {
                format!("Archive extracted size exceeds safety limit ({max_bytes} bytes)")
            })?;

        let enclosed = file
            .enclosed_name()
            .ok_or_else(|| format!("Unsafe zip path in entry at index {i}"))?;
        paths.push(enclosed.to_path_buf());
    }

    let prefix_to_strip = detect_common_prefix(&paths);
    let mut actual_unpacked_bytes: u64 = 0;

    for i in 0..archive.len() {
        let mut file = archive
            .by_index(i)
            .map_err(|e| format!("Failed to read zip entry: {e}"))?;

        let enclosed = file
            .enclosed_name()
            .ok_or_else(|| format!("Unsafe zip path in entry at index {i}"))?;

        let stripped_path = if let Some(prefix) = &prefix_to_strip {
            match enclosed.strip_prefix(prefix) {
                Ok(p) => p.to_path_buf(),
                Err(_) => enclosed.to_path_buf(),
            }
        } else {
            enclosed.to_path_buf()
        };

        if stripped_path.as_os_str().is_empty() {
            continue;
        }

        let target_path = dest_dir.join(&stripped_path);

        if file.is_dir() {
            fs::create_dir_all(&target_path).map_err(|e| {
                format!("Failed to create directory {}: {e}", target_path.display())
            })?;
        } else {
            if let Some(parent) = target_path.parent() {
                fs::create_dir_all(parent).map_err(|e| {
                    format!("Failed to create parent dir {}: {e}", parent.display())
                })?;
            }
            let remaining = max_bytes.saturating_sub(actual_unpacked_bytes);
            let mut outfile = fs::File::create(&target_path).map_err(|e| {
                format!(
                    "Failed to create target file {}: {e}",
                    target_path.display()
                )
            })?;
            let mut limited = std::io::Read::take(&mut file, remaining.saturating_add(1));
            let written = std::io::copy(&mut limited, &mut outfile)
                .map_err(|e| format!("Failed to write file {}: {e}", target_path.display()))?;
            if written > remaining {
                return Err(format!(
                    "Archive extracted size exceeds safety limit ({max_bytes} bytes)"
                ));
            }
            actual_unpacked_bytes = actual_unpacked_bytes
                .checked_add(written)
                .filter(|&n| n <= max_bytes)
                .ok_or_else(|| {
                    format!("Archive extracted size exceeds safety limit ({max_bytes} bytes)")
                })?;
            #[cfg(unix)]
            if let Some(mode) = file.unix_mode() {
                let exec_bits = mode & 0o111;
                if exec_bits != 0 {
                    use std::os::unix::fs::PermissionsExt;
                    let _ = fs::set_permissions(
                        &target_path,
                        fs::Permissions::from_mode(0o644 | exec_bits),
                    );
                }
            }
        }
    }

    Ok(())
}

/// Detects if all paths in the archive share a single root component (e.g. `repo-main/`).
fn detect_common_prefix(paths: &[PathBuf]) -> Option<PathBuf> {
    if paths.is_empty() {
        return None;
    }

    let mut first_components: Vec<Component> = Vec::new();
    for p in paths {
        if let Some(first) = p.components().next() {
            if first_components.is_empty() {
                first_components.push(first);
            } else if first_components[0] != first {
                return None;
            }
        }
    }

    if let Some(first) = first_components.first() {
        let has_nested = paths.iter().any(|p| p.components().count() > 1);
        if has_nested {
            return Some(PathBuf::from(first.as_os_str()));
        }
    }

    None
}

/// Finds the plugin directory containing `vesta-plugin.json`.
/// Checks `dir` first, then scans immediate 1-level subdirectories.
pub fn find_local_plugin_dir(dir: &Path) -> Result<PathBuf, String> {
    if dir.join("vesta-plugin.json").is_file() {
        return Ok(dir.to_path_buf());
    }

    if let Ok(entries) = fs::read_dir(dir) {
        for entry in entries.flatten() {
            let name = entry.file_name().to_string_lossy().to_string();
            if EXCLUDED_NAMES.contains(&name.as_str()) {
                continue;
            }
            if let Ok(file_type) = entry.file_type()
                && file_type.is_dir()
                && entry.path().join("vesta-plugin.json").is_file()
            {
                return Ok(entry.path());
            }
        }
    }

    Err(format!(
        "No vesta-plugin.json manifest found in '{}'",
        dir.display()
    ))
}

/// Reads and validates `vesta-plugin.json` from the root of an extracted directory.
pub fn load_manifest_from_dir(dir: &Path) -> Result<PluginManifest, String> {
    let manifest_path = dir.join("vesta-plugin.json");
    if !manifest_path.exists() {
        return Err(format!(
            "Missing 'vesta-plugin.json' manifest in plugin root ({})",
            dir.display()
        ));
    }

    let content = fs::read_to_string(&manifest_path)
        .map_err(|e| format!("Failed to read 'vesta-plugin.json': {e}"))?;

    let mut manifest: PluginManifest = serde_json::from_str(&content)
        .map_err(|e| format!("Failed to parse 'vesta-plugin.json': {e}"))?;

    // If manifest doesn't declare an explicit readme, scan for a markdown README in plugin root
    if manifest.readme.is_none() {
        for candidate in &[
            "README.md",
            "readme.md",
            "README",
            "Readme.md",
            "README.txt",
        ] {
            let readme_path = dir.join(candidate);
            if readme_path.is_file()
                && let Ok(readme_content) = fs::read_to_string(&readme_path)
            {
                let truncated = truncate_readme(readme_content, 128 * 1024);
                manifest.readme = Some(truncated);
                break;
            }
        }
    }

    manifest.validate()?;
    Ok(manifest)
}

/// Recursively copies files and subdirectories from src to dst,
/// skipping build/cache directories and symlinks.
pub fn copy_dir_recursive(src: &Path, dst: &Path) -> Result<(), String> {
    if !dst.exists() {
        fs::create_dir_all(dst).map_err(|e| format!("Failed to create {}: {e}", dst.display()))?;
    }

    for entry in
        fs::read_dir(src).map_err(|e| format!("Failed to read dir {}: {e}", src.display()))?
    {
        let entry = entry.map_err(|e| format!("Corrupted dir entry: {e}"))?;
        let name = entry.file_name().to_string_lossy().to_string();

        if EXCLUDED_NAMES.contains(&name.as_str()) {
            continue;
        }

        let file_type = entry
            .file_type()
            .map_err(|e| format!("Failed to get file type: {e}"))?;

        // Skip symlinks
        if file_type.is_symlink() {
            continue;
        }

        let src_path = entry.path();
        let dst_path = dst.join(entry.file_name());

        if file_type.is_dir() {
            copy_dir_recursive(&src_path, &dst_path)?;
        } else {
            fs::copy(&src_path, &dst_path).map_err(|e| {
                format!(
                    "Failed to copy {} to {}: {e}",
                    src_path.display(),
                    dst_path.display()
                )
            })?;
        }
    }

    Ok(())
}

/// High-level function: downloads, clones, or copies from `source` into `dest_dir`,
/// and verifies the manifest.
pub async fn fetch_and_extract_plugin(
    source: &ResolvedPluginSource,
    dest_dir: &Path,
) -> Result<PluginManifest, String> {
    // Check if source is a local directory or local archive
    let local_path = Path::new(&source.git_clone_url);
    if local_path.is_dir() {
        let plugin_dir = find_local_plugin_dir(local_path)?;
        if dest_dir.exists() {
            let _ = fs::remove_dir_all(dest_dir);
        }
        copy_dir_recursive(&plugin_dir, dest_dir)?;
        return load_manifest_from_dir(dest_dir);
    } else if local_path.is_file() {
        let meta = tokio::fs::metadata(local_path).await.map_err(|e| {
            format!(
                "Failed to inspect local archive file {}: {e}",
                local_path.display()
            )
        })?;
        if meta.len() > MAX_ARCHIVE_BYTES {
            return Err(format!(
                "Local archive file {} ({} bytes) exceeds safety limit ({MAX_ARCHIVE_BYTES} bytes)",
                local_path.display(),
                meta.len()
            ));
        }
        let bytes = tokio::fs::read(local_path).await.map_err(|e| {
            format!(
                "Failed to read local archive file {}: {e}",
                local_path.display()
            )
        })?;
        extract_archive(&bytes, dest_dir)?;
        return load_manifest_from_dir(dest_dir);
    }

    if let Some(archive_url) = &source.archive_url {
        match download_archive_inner(archive_url).await {
            Ok(bytes) => {
                extract_archive(&bytes, dest_dir)?;
                return load_manifest_from_dir(dest_dir);
            }
            Err(ArchiveDownloadError::Fatal(error)) => {
                return Err(error);
            }
            Err(ArchiveDownloadError::FallbackEligible(error)) => {
                eprintln!(
                    "Warning: Plugin archive download failed ({error}), falling back to git clone."
                );
                git_clone_fallback(&source.git_clone_url, &source.git_ref, dest_dir)
                    .await
                    .map_err(|clone_error| {
                        format!("Plugin archive failed: {error}; {clone_error}")
                    })?;
                return load_manifest_from_dir(dest_dir);
            }
        }
    }

    git_clone_fallback(&source.git_clone_url, &source.git_ref, dest_dir).await?;

    load_manifest_from_dir(dest_dir)
}

fn truncate_readme(content: String, max_bytes: usize) -> String {
    if content.len() <= max_bytes {
        return content;
    }
    let mut end = max_bytes;
    while end > 0 && !content.is_char_boundary(end) {
        end -= 1;
    }
    format!("{}...\n\n*(Truncated)*", &content[..end])
}

#[cfg(test)]
mod tests {
    use super::*;
    use flate2::Compression;
    use flate2::write::GzEncoder;

    #[test]
    fn test_is_safe_path() {
        assert!(is_safe_path(Path::new("foo/bar/baz.txt")));
        assert!(is_safe_path(Path::new("vesta-plugin.json")));
        assert!(!is_safe_path(Path::new("../escape.txt")));
        assert!(!is_safe_path(Path::new("foo/../../escape.txt")));
        assert!(!is_safe_path(Path::new("/root/escape.txt")));
    }

    #[test]
    fn test_tar_gz_extraction_with_prefix_strip() {
        let temp = tempfile::tempdir().unwrap();
        let dest = temp.path().join("extracted");

        let mut enc = GzEncoder::new(Vec::new(), Compression::default());
        {
            let mut tar = tar::Builder::new(&mut enc);

            // GitHub source archives include a global PAX header before the repository root.
            let pax_content = b"14 comment=ok\n";
            let mut pax_header = tar::Header::new_ustar();
            pax_header.set_entry_type(tar::EntryType::XGlobalHeader);
            pax_header.set_size(pax_content.len() as u64);
            pax_header.set_mode(0o644);
            tar.append_data(&mut pax_header, "pax_global_header", &pax_content[..])
                .unwrap();

            let manifest_content = r#"{
                "id": "test-plugin",
                "name": "Test Plugin",
                "version": "1.0.0",
                "apiVersion": 1,
                "entry": { "command": ["python3", "main.py"] }
            }"#;

            let mut header = tar::Header::new_gnu();
            header.set_size(manifest_content.len() as u64);
            header.set_mode(0o644);
            header.set_cksum();

            tar.append_data(
                &mut header,
                "repo-main/vesta-plugin.json",
                manifest_content.as_bytes(),
            )
            .unwrap();
            tar.finish().unwrap();
        }
        let gz_bytes = enc.finish().unwrap();

        extract_archive(&gz_bytes, &dest).expect("extraction failed");

        assert!(!dest.join("pax_global_header").exists());
        let manifest = load_manifest_from_dir(&dest).expect("manifest load failed");
        assert_eq!(manifest.id, "test-plugin");
        assert_eq!(manifest.name, "Test Plugin");
    }

    #[test]
    fn test_copy_dir_recursive_excludes() {
        let temp_src = tempfile::tempdir().unwrap();
        let temp_dst = tempfile::tempdir().unwrap();

        fs::write(temp_src.path().join("vesta-plugin.json"), "{}").unwrap();
        fs::write(temp_src.path().join(".env"), "SECRET=123").unwrap();
        fs::create_dir(temp_src.path().join(".git")).unwrap();
        fs::write(temp_src.path().join(".git").join("config"), "git config").unwrap();
        fs::create_dir(temp_src.path().join("node_modules")).unwrap();
        fs::write(
            temp_src.path().join("node_modules").join("pkg.js"),
            "module",
        )
        .unwrap();

        copy_dir_recursive(temp_src.path(), temp_dst.path()).unwrap();

        assert!(temp_dst.path().join("vesta-plugin.json").exists());
        assert!(!temp_dst.path().join(".env").exists());
        assert!(!temp_dst.path().join(".git").exists());
        assert!(!temp_dst.path().join("node_modules").exists());
    }

    #[test]
    fn test_copy_dir_recursive_excludes_pycache_and_venv() {
        let temp_src = tempfile::tempdir().unwrap();
        let temp_dst = tempfile::tempdir().unwrap();

        fs::write(temp_src.path().join("vesta-plugin.json"), "{}").unwrap();
        fs::create_dir(temp_src.path().join("__pycache__")).unwrap();
        fs::write(
            temp_src.path().join("__pycache__").join("test.pyc"),
            "bytecode",
        )
        .unwrap();
        fs::create_dir(temp_src.path().join(".venv")).unwrap();
        fs::write(temp_src.path().join(".venv").join("pip"), "binary").unwrap();
        fs::create_dir(temp_src.path().join(".pytest_cache")).unwrap();
        fs::write(temp_src.path().join(".pytest_cache").join("v"), "cache").unwrap();
        fs::create_dir(temp_src.path().join("target")).unwrap();
        fs::write(temp_src.path().join("target").join("debug"), "build").unwrap();

        copy_dir_recursive(temp_src.path(), temp_dst.path()).unwrap();

        assert!(temp_dst.path().join("vesta-plugin.json").exists());
        assert!(!temp_dst.path().join("__pycache__").exists());
        assert!(!temp_dst.path().join(".venv").exists());
        assert!(!temp_dst.path().join(".pytest_cache").exists());
        assert!(!temp_dst.path().join("target").exists());
    }

    #[test]
    fn test_find_local_plugin_dir_root_and_subfolder() {
        // 1. Manifest directly in root
        let temp_root = tempfile::tempdir().unwrap();
        fs::write(temp_root.path().join("vesta-plugin.json"), "{}").unwrap();
        assert_eq!(
            find_local_plugin_dir(temp_root.path()).unwrap(),
            temp_root.path().to_path_buf()
        );

        // 2. Manifest in 1-level subfolder
        let temp_parent = tempfile::tempdir().unwrap();
        let sub = temp_parent.path().join("my-plugin-sub");
        fs::create_dir(&sub).unwrap();
        fs::write(sub.join("vesta-plugin.json"), "{}").unwrap();
        assert_eq!(find_local_plugin_dir(temp_parent.path()).unwrap(), sub);

        // 3. Manifest missing entirely
        let temp_empty = tempfile::tempdir().unwrap();
        let err = find_local_plugin_dir(temp_empty.path()).unwrap_err();
        assert_eq!(
            err,
            format!(
                "No vesta-plugin.json manifest found in '{}'",
                temp_empty.path().display()
            )
        );
    }

    #[test]
    fn test_load_manifest_reads_readme() {
        let temp = tempfile::tempdir().unwrap();
        let manifest_content = r#"{
            "id": "readme-plugin",
            "name": "Readme Plugin",
            "version": "1.0.0",
            "apiVersion": 1,
            "entry": { "command": ["python3", "main.py"] }
        }"#;
        fs::write(temp.path().join("vesta-plugin.json"), manifest_content).unwrap();
        fs::write(
            temp.path().join("README.md"),
            "# Readme Plugin\nDetailed docs here.",
        )
        .unwrap();

        let manifest = load_manifest_from_dir(temp.path()).expect("manifest load failed");
        assert_eq!(manifest.id, "readme-plugin");
        assert_eq!(
            manifest.readme.as_deref(),
            Some("# Readme Plugin\nDetailed docs here.")
        );
    }

    #[test]
    fn test_multibyte_utf8_readme_truncates_on_char_boundary() {
        let temp = tempfile::tempdir().unwrap();
        let manifest_content = r#"{
            "id": "utf8-readme-plugin",
            "name": "UTF8 Readme Plugin",
            "version": "1.0.0",
            "apiVersion": 1,
            "entry": { "command": ["python3", "main.py"] }
        }"#;
        fs::write(temp.path().join("vesta-plugin.json"), manifest_content).unwrap();
        // 3-byte CJK chars ("あ") starting at offset 1 so byte 131072 falls mid-character.
        let mut readme = String::from("a");
        readme.push_str(&"あ".repeat(45_000));
        assert!(readme.len() > 128 * 1024);
        assert!(!readme.is_char_boundary(128 * 1024));
        fs::write(temp.path().join("README.md"), &readme).unwrap();

        let manifest = load_manifest_from_dir(temp.path()).expect("multibyte README should load");
        let loaded = manifest.readme.expect("readme missing");
        assert!(loaded.ends_with("...\n\n*(Truncated)*"));
    }

    #[tokio::test]
    async fn test_git_clone_fallback_rejects_option_injection_and_bad_schemes() {
        let temp = tempfile::tempdir().unwrap();
        let err = git_clone_fallback(
            "https://github.com/org/repo.git",
            "--upload-pack=sh",
            temp.path(),
        )
        .await
        .unwrap_err();
        assert!(err.contains("Invalid git ref"), "{err}");

        let err_ref = git_clone_fallback("https://github.com/org/repo.git", "../main", temp.path())
            .await
            .unwrap_err();
        assert!(err_ref.contains("Invalid git ref"), "{err_ref}");

        for bad_url in [
            "-oProxyCommand=id",
            "file:///etc/passwd",
            "ssh://git@example.com/repo.git",
        ] {
            let err_url = git_clone_fallback(bad_url, "HEAD", temp.path())
                .await
                .unwrap_err();
            assert!(
                err_url.contains("Unsupported or invalid git repository URL"),
                "{err_url}"
            );
        }
    }

    #[test]
    fn test_extract_zip_rejects_oversized_payload_against_limit() {
        use std::io::Write;
        let mut zip_buf = Vec::new();
        {
            let cursor = Cursor::new(&mut zip_buf);
            let mut writer = zip::ZipWriter::new(cursor);
            writer
                .start_file::<_, ()>("big.txt", zip::write::FileOptions::default())
                .unwrap();
            writer.write_all(&vec![b'A'; 4096]).unwrap();
            writer.finish().unwrap();
        }
        let dest = tempfile::tempdir().unwrap();
        let err = extract_zip_with_limit(&zip_buf, dest.path(), 1024).unwrap_err();
        assert!(err.contains("exceeds safety limit"), "{err}");
    }

    #[test]
    fn test_extract_tar_gz_rejects_oversized_payload_against_limit() {
        let mut tar_bytes = Vec::new();
        {
            let enc = flate2::write::GzEncoder::new(&mut tar_bytes, flate2::Compression::default());
            let mut builder = tar::Builder::new(enc);
            let data = vec![b'B'; 4096];
            let mut header = tar::Header::new_gnu();
            header.set_size(data.len() as u64);
            header.set_mode(0o644);
            header.set_cksum();
            builder
                .append_data(&mut header, "big.bin", &data[..])
                .unwrap();
            builder.into_inner().unwrap().finish().unwrap();
        }
        let dest = tempfile::tempdir().unwrap();
        let err = extract_tar_gz_with_limit(&tar_bytes, dest.path(), 1024).unwrap_err();
        assert!(err.contains("exceeds safety limit"), "{err}");
    }

    #[test]
    fn test_extract_tar_gz_pass1_caps_gzip_bomb_stream() {
        let mut bomb_bytes = Vec::new();
        {
            let enc = flate2::write::GzEncoder::new(&mut bomb_bytes, flate2::Compression::fast());
            let mut builder = tar::Builder::new(enc);
            // 100 valid 0-byte directory entries (~51 KiB tar stream) exceed Pass 1's
            // stream cap for max_bytes=1024 (max_stream_bytes = 34 KiB) with zero file payload.
            for idx in 0..100 {
                let mut header = tar::Header::new_gnu();
                header.set_entry_type(tar::EntryType::Directory);
                header.set_size(0);
                header.set_mode(0o755);
                header.set_cksum();
                builder
                    .append_data(&mut header, format!("dir_{idx}/"), std::io::empty())
                    .unwrap();
            }
            builder.into_inner().unwrap().finish().unwrap();
        }
        let dest = tempfile::tempdir().unwrap();
        let err = extract_tar_gz_with_limit(&bomb_bytes, dest.path(), 1024).unwrap_err();
        assert!(err.contains("exceeds safety limit"), "{err}");
    }

    #[cfg(unix)]
    #[test]
    fn test_extract_zip_restores_executable_permissions_on_unix() {
        use std::io::Write;
        use std::os::unix::fs::PermissionsExt;

        let mut zip_buf = Vec::new();
        {
            let cursor = Cursor::new(&mut zip_buf);
            let mut writer = zip::ZipWriter::new(cursor);
            let options = zip::write::SimpleFileOptions::default().unix_permissions(0o755);
            writer.start_file("plugin/run.sh", options).unwrap();
            writer.write_all(b"#!/bin/sh\necho ok\n").unwrap();
            let plain_options = zip::write::SimpleFileOptions::default().unix_permissions(0o644);
            writer.start_file("plugin/data.txt", plain_options).unwrap();
            writer.write_all(b"hello\n").unwrap();
            writer.finish().unwrap();
        }
        let dest = tempfile::tempdir().unwrap();
        extract_archive(&zip_buf, dest.path()).unwrap();

        let sh_mode = fs::metadata(dest.path().join("run.sh"))
            .unwrap()
            .permissions()
            .mode();
        assert_ne!(
            sh_mode & 0o111,
            0,
            "executable bits should be restored on run.sh (mode={sh_mode:#o})"
        );
    }

    #[tokio::test]
    async fn test_security_rejection_does_not_fallback_to_git_clone() {
        use tokio::io::{AsyncReadExt, AsyncWriteExt};

        async fn serve_once(status: &str, headers: &str, body: Vec<u8>) -> String {
            let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
            let addr = listener.local_addr().unwrap();
            let head = format!(
                "HTTP/1.1 {status}\r\nContent-Length: {}\r\n{headers}Connection: close\r\n\r\n",
                body.len()
            );
            tokio::spawn(async move {
                if let Ok((mut stream, _)) = listener.accept().await {
                    let mut req = [0u8; 1024];
                    let _ = stream.read(&mut req).await;
                    let _ = stream.write_all(head.as_bytes()).await;
                    let _ = stream.write_all(&body).await;
                }
            });
            format!("http://{addr}/plugin.tar.gz")
        }

        // 1. Zip-slip inside archive must fail directly without invoking git_clone_fallback
        let mut zip_slip = Vec::new();
        {
            use std::io::Write;
            let cursor = Cursor::new(&mut zip_slip);
            let mut writer = zip::ZipWriter::new(cursor);
            writer
                .start_file("../escape.txt", zip::write::SimpleFileOptions::default())
                .unwrap();
            writer.write_all(b"pwn").unwrap();
            writer.finish().unwrap();
        }
        let zip_url = serve_once("200 OK", "", zip_slip).await;
        let dest1 = tempfile::tempdir().unwrap();
        let src1 = ResolvedPluginSource {
            original_url: zip_url.clone(),
            archive_url: Some(zip_url),
            git_clone_url: "file:///must-not-run-git-clone".to_string(),
            git_ref: "HEAD".to_string(),
        };
        let err1 = fetch_and_extract_plugin(&src1, dest1.path())
            .await
            .unwrap_err();
        assert!(err1.contains("Unsafe zip path"), "{err1}");
        assert!(
            !err1.contains("git repository URL"),
            "must not fall back to git clone: {err1}"
        );

        // 2. Symlink inside tar.gz must fail directly without invoking git_clone_fallback
        let mut sym_tar = Vec::new();
        {
            let enc = flate2::write::GzEncoder::new(&mut sym_tar, flate2::Compression::default());
            let mut builder = tar::Builder::new(enc);
            let mut header = tar::Header::new_gnu();
            header.set_entry_type(tar::EntryType::Symlink);
            header.set_size(0);
            header.set_mode(0o777);
            header.set_cksum();
            builder
                .append_link(&mut header, "link", "/etc/passwd")
                .unwrap();
            builder.into_inner().unwrap().finish().unwrap();
        }
        let tar_url = serve_once("200 OK", "", sym_tar).await;
        let dest2 = tempfile::tempdir().unwrap();
        let src2 = ResolvedPluginSource {
            original_url: tar_url.clone(),
            archive_url: Some(tar_url),
            git_clone_url: "file:///must-not-run-git-clone".to_string(),
            git_ref: "HEAD".to_string(),
        };
        let err2 = fetch_and_extract_plugin(&src2, dest2.path())
            .await
            .unwrap_err();
        assert!(err2.contains("symlink"), "{err2}");
        assert!(
            !err2.contains("git repository URL"),
            "must not fall back to git clone: {err2}"
        );

        // 3. Oversized Content-Length must NOT fall back to git_clone_fallback
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        tokio::spawn(async move {
            if let Ok((mut stream, _)) = listener.accept().await {
                let mut req = [0u8; 1024];
                let _ = stream.read(&mut req).await;
                let resp = format!(
                    "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                    MAX_ARCHIVE_BYTES + 1
                );
                let _ = stream.write_all(resp.as_bytes()).await;
            }
        });
        let oversize_hdr_url = format!("http://{addr}/huge.tar.gz");
        let dest3 = tempfile::tempdir().unwrap();
        let src3 = ResolvedPluginSource {
            original_url: oversize_hdr_url.clone(),
            archive_url: Some(oversize_hdr_url),
            git_clone_url: "file:///must-not-run-git-clone".to_string(),
            git_ref: "HEAD".to_string(),
        };
        let err3 = fetch_and_extract_plugin(&src3, dest3.path())
            .await
            .unwrap_err();
        assert!(err3.contains("exceeds safety limit"), "{err3}");
        assert!(
            !err3.contains("git repository URL"),
            "oversized download must not fall back to git clone: {err3}"
        );

        // 4. HTTP 404 DOES fall back to git_clone_fallback
        let not_found_url = serve_once("404 Not Found", "", b"missing".to_vec()).await;
        let dest4 = tempfile::tempdir().unwrap();
        let src4 = ResolvedPluginSource {
            original_url: not_found_url.clone(),
            archive_url: Some(not_found_url),
            git_clone_url: "file:///must-reach-git-clone".to_string(),
            git_ref: "HEAD".to_string(),
        };
        let err4 = fetch_and_extract_plugin(&src4, dest4.path())
            .await
            .unwrap_err();
        assert!(
            err4.contains("Unsupported or invalid git repository URL"),
            "HTTP 404 should reach git_clone_fallback: {err4}"
        );
    }

    #[cfg(unix)]
    #[test]
    fn test_validate_cloned_tree_rejects_symlinks() {
        let dir = tempfile::tempdir().unwrap();
        std::os::unix::fs::symlink("/etc/passwd", dir.path().join("leak.txt")).unwrap();
        let err = validate_cloned_tree(dir.path(), MAX_ARCHIVE_BYTES).unwrap_err();
        assert!(err.contains("symlink"), "{err}");
    }
}
