use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::{path::Path, process::Command, time::Duration};
use tauri::{Emitter, Manager};
use tokio::io::AsyncWriteExt;

static UPDATE_CLIENT: std::sync::LazyLock<Result<reqwest::Client, String>> =
    std::sync::LazyLock::new(|| {
        reqwest::Client::builder()
            .user_agent("Vesta-update-check")
            .timeout(Duration::from_secs(300))
            .build()
            .map_err(|e| e.to_string())
    });

// Repository ID survives a GitHub ownership transfer.
const RELEASE_API: &str = "https://api.github.com/repositories/1087904685/releases/latest";
const RELEASE_TAG_API_PREFIX: &str =
    "https://api.github.com/repositories/1087904685/releases/tags/";
static INSTALLING: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
struct InstallGuard;
impl Drop for InstallGuard {
    fn drop(&mut self) {
        INSTALLING.store(false, std::sync::atomic::Ordering::SeqCst);
    }
}
const MAX_INSTALLER_SIZE: u64 = 512 * 1024 * 1024;

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct UpdateInstallation {
    pub channel: String,
    pub os: String,
    pub arch: String,
}

async fn owned_by(program: &str, args: &[&str]) -> bool {
    tokio::time::timeout(
        Duration::from_secs(5),
        vesta_flashcards::media::media_command(program)
            .args(args)
            .output(),
    )
    .await
    .is_ok_and(|result| result.is_ok_and(|output| output.status.success()))
}

async fn installation() -> UpdateInstallation {
    let executable = std::env::current_exe().unwrap_or_default();
    let path = executable.to_string_lossy();
    let channel = if cfg!(debug_assertions) {
        "development"
    } else if std::env::var_os("FLATPAK_ID").is_some() || Path::new("/.flatpak-info").exists() {
        "flatpak"
    } else if std::env::var_os("SNAP").is_some() {
        "snap"
    } else if std::env::var_os("APPIMAGE").is_some() {
        "appimage"
    } else if cfg!(target_os = "linux") && owned_by("pacman", &["-Qo", &path]).await {
        "aur"
    } else if cfg!(target_os = "linux") && owned_by("dpkg-query", &["-S", &path]).await {
        "deb"
    } else if cfg!(target_os = "linux") && owned_by("rpm", &["-qf", &path]).await {
        "rpm"
    } else if cfg!(target_os = "windows") {
        "windows"
    } else {
        "unknown"
    };
    UpdateInstallation {
        channel: channel.into(),
        os: std::env::consts::OS.into(),
        arch: std::env::consts::ARCH.into(),
    }
}

#[tauri::command]
pub async fn get_update_installation() -> Result<UpdateInstallation, String> {
    Ok(installation().await)
}

#[derive(Debug, Deserialize)]
struct ReleaseAsset {
    name: String,
    browser_download_url: String,
    digest: Option<String>,
    size: u64,
}
#[derive(Deserialize)]
struct Release {
    tag_name: String,
    prerelease: bool,
    draft: bool,
    assets: Vec<ReleaseAsset>,
}

fn matching_asset(asset: &ReleaseAsset, install: &UpdateInstallation) -> bool {
    let name = asset.name.to_lowercase();
    let arch_matches = match install.arch.as_str() {
        "x86_64" => name.contains("x64") || name.contains("x86_64") || name.contains("amd64"),
        "aarch64" => name.contains("arm64") || name.contains("aarch64"),
        _ => false,
    };
    arch_matches
        && match install.channel.as_str() {
            "windows" => name.ends_with(".exe"),
            "deb" => name.ends_with(".deb"),
            "rpm" => name.ends_with(".rpm"),
            _ => false,
        }
}

fn expected_digest(asset: &ReleaseAsset) -> Result<String, String> {
    let digest = asset.digest.as_deref().and_then(|d| d.strip_prefix("sha256:"))
        .filter(|d| d.len() == 64 && d.bytes().all(|b| b.is_ascii_hexdigit()))
        .ok_or("Release does not provide a verifiable SHA-256 checksum. Download the package from the release page.")?;
    Ok(digest.to_lowercase())
}

fn validate_installer_url(url_str: &str, tag_name: &str) -> Result<(), String> {
    let parsed = reqwest::Url::parse(url_str).map_err(|_| "Invalid installer URL".to_string())?;
    let valid_path = ["pierspad", "vesta-learning"].iter().any(|owner| {
        parsed
            .path()
            .strip_prefix(&format!("/{owner}/vesta/releases/download/{tag_name}/"))
            .is_some_and(|asset| !asset.is_empty() && !asset.contains('/'))
    });
    if parsed.scheme() != "https"
        || parsed.host_str() != Some("github.com")
        || parsed.port().is_some()
        || !parsed.username().is_empty()
        || parsed.password().is_some()
        || !valid_path
        || parsed
            .path_segments()
            .is_some_and(|mut segs| segs.any(|segment| segment == ".."))
        || parsed.query().is_some()
        || parsed.fragment().is_some()
    {
        return Err("Invalid installer URL".into());
    }
    Ok(())
}

#[tauri::command]
pub async fn install_release_update(app: tauri::AppHandle, version: String) -> Result<(), String> {
    INSTALLING
        .compare_exchange(
            false,
            true,
            std::sync::atomic::Ordering::SeqCst,
            std::sync::atomic::Ordering::SeqCst,
        )
        .map_err(|_| "Update download already in progress")?;
    let _guard = InstallGuard;
    // Re-resolve the official release here rather than accepting a URL/path from the webview.
    let install = get_update_installation().await?;
    if !matches!(install.channel.as_str(), "windows" | "deb" | "rpm") {
        return Err(
            "This installation must be updated via its package manager or the release page.".into(),
        );
    }
    let client = UPDATE_CLIENT.as_ref().map_err(Clone::clone)?;
    let release_url = if version.starts_with('v')
        && version[1..].chars().all(|c| c.is_ascii_digit() || c == '.')
        && version.matches('.').count() == 2
    {
        format!("{RELEASE_TAG_API_PREFIX}{version}")
    } else {
        RELEASE_API.to_string()
    };
    let release: Release = client
        .get(&release_url)
        .send()
        .await
        .map_err(|e| e.to_string())?
        .error_for_status()
        .map_err(|e| e.to_string())?
        .json()
        .await
        .map_err(|e| e.to_string())?;
    if release.tag_name != version || release.prerelease || release.draft {
        return Err("Release metadata has changed. Check for updates again.".into());
    }
    let asset = release
        .assets
        .iter()
        .find(|a| matching_asset(a, &install))
        .ok_or("No compatible installer available for this platform and architecture.")?;
    let digest = expected_digest(asset)?;
    if asset.size == 0 || asset.size > MAX_INSTALLER_SIZE {
        return Err("Invalid installer size".into());
    }
    validate_installer_url(&asset.browser_download_url, &release.tag_name)?;
    let directory = app
        .path()
        .app_cache_dir()
        .map_err(|e| e.to_string())?
        .join("updates");
    tokio::fs::create_dir_all(&directory)
        .await
        .map_err(|e| e.to_string())?;
    let extension = match install.channel.as_str() {
        "windows" => "exe",
        "deb" => "deb",
        _ => "rpm",
    };
    // A private unique directory keeps the verified installer separate from older downloads.
    let stage = tempfile::Builder::new()
        .prefix("release-")
        .tempdir_in(&directory)
        .map_err(|e| e.to_string())?;
    let destination = stage.path().join(format!("vesta-update.{extension}"));
    let file = tokio::fs::File::create(&destination)
        .await
        .map_err(|e| e.to_string())?;
    let mut writer = tokio::io::BufWriter::with_capacity(64 * 1024, file);
    let mut response = client
        .get(&asset.browser_download_url)
        .send()
        .await
        .map_err(|e| e.to_string())?
        .error_for_status()
        .map_err(|e| e.to_string())?;
    let mut hasher = Sha256::new();
    let mut downloaded = 0u64;
    let mut last_percent = 0;
    while let Some(chunk) = response.chunk().await.map_err(|e| e.to_string())? {
        downloaded += chunk.len() as u64;
        if downloaded > asset.size || downloaded > MAX_INSTALLER_SIZE {
            return Err("Unexpected download size".into());
        }
        hasher.update(&chunk);
        writer.write_all(&chunk).await.map_err(|e| e.to_string())?;
        let percent = (downloaded * 100 / asset.size) as u32;
        if percent != last_percent {
            last_percent = percent;
            let _ = app.emit("update-download-progress", percent);
        }
    }
    writer.flush().await.map_err(|e| e.to_string())?;
    writer
        .into_inner()
        .sync_all()
        .await
        .map_err(|e| e.to_string())?;
    if downloaded != asset.size
        || hasher
            .finalize()
            .iter()
            .map(|byte| format!("{byte:02x}"))
            .collect::<String>()
            != digest
    {
        return Err("SHA-256 verification failed. Installer was not opened.".into());
    }
    #[cfg(target_os = "windows")]
    let launched = Command::new(&destination).spawn();
    #[cfg(not(target_os = "windows"))]
    let launched = Command::new("xdg-open").arg(&destination).spawn();
    launched.map_err(|e| format!("Failed to launch installer: {e}"))?;
    let _ = stage.keep();
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    fn asset(name: &str) -> ReleaseAsset {
        ReleaseAsset {
            name: name.into(),
            browser_download_url: String::new(),
            digest: None,
            size: 1,
        }
    }
    #[test]
    fn selects_platform_arch_and_never_managed_installations() {
        let mut install = UpdateInstallation {
            channel: "windows".into(),
            os: "windows".into(),
            arch: "x86_64".into(),
        };
        assert!(matching_asset(
            &asset("vesta_1.2.3_x64-setup.exe"),
            &install
        ));
        assert!(!matching_asset(
            &asset("vesta_1.2.3_arm64-setup.exe"),
            &install
        ));
        install.channel = "aur".into();
        assert!(!matching_asset(&asset("vesta_1.2.3_amd64.deb"), &install));
        install.channel = "deb".into();
        assert!(matching_asset(&asset("vesta_1.2.3_amd64.deb"), &install));
    }
    #[test]
    fn requires_a_well_formed_sha256() {
        let mut candidate = asset("installer.exe");
        assert!(expected_digest(&candidate).is_err());
        candidate.digest = Some(format!("sha256:{}", "A".repeat(64)));
        assert_eq!(expected_digest(&candidate).unwrap(), "a".repeat(64));
        candidate.digest = Some("sha256:invalid".into());
        assert!(expected_digest(&candidate).is_err());
    }

    #[test]
    fn installer_url_validation_requires_clean_https_github_release_path() {
        assert!(
            validate_installer_url(
                "https://github.com/pierspad/vesta/releases/download/v0.34.1/vesta_0.34.1_amd64.deb",
                "v0.34.1",
            )
            .is_ok()
        );
        assert!(
            validate_installer_url(
                "https://github.com/vesta-learning/vesta/releases/download/v0.34.1/vesta.deb",
                "v0.34.1"
            )
            .is_ok()
        );
        for bad in [
            "https://github.com/vesta-learning/other/releases/download/v0.34.1/vesta.deb",
            "https://github.com/unrelated/vesta/releases/download/v0.34.1/vesta.deb",
            "http://github.com/pierspad/vesta/releases/download/v0.34.1/a.deb",
            "https://github.com@evil.example/pierspad/vesta/releases/download/v0.34.1/a.deb",
            "https://github.com:8443/pierspad/vesta/releases/download/v0.34.1/a.deb",
            "https://github.com/pierspad/vesta/releases/download/v0.34.1/../../evil/a.deb",
            "https://github.com/pierspad/vesta/releases/download/v0.34.1/a.deb?x=1",
            "https://github.com/pierspad/vesta/releases/download/v0.34.1/",
        ] {
            assert!(validate_installer_url(bad, "v0.34.1").is_err(), "{bad}");
        }
    }

    #[test]
    fn shared_update_client_initializes() {
        assert!(UPDATE_CLIENT.is_ok());
    }

    #[tokio::test]
    async fn buffered_async_write_flushes_and_syncs() {
        let dir = tempfile::tempdir().unwrap();
        let dest = dir.path().join("payload.bin");
        let file = tokio::fs::File::create(&dest).await.unwrap();
        let mut writer = tokio::io::BufWriter::with_capacity(64 * 1024, file);
        writer.write_all(b"installer-bytes").await.unwrap();
        writer.flush().await.unwrap();
        writer.into_inner().sync_all().await.unwrap();
        assert_eq!(tokio::fs::read(&dest).await.unwrap(), b"installer-bytes");
    }
}
