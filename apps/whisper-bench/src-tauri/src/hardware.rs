//! Best-effort runtime hardware detection.
//!
//! This only decides *which* variants are worth attempting (and, for
//! CUDA/ROCm/SYCL, whether it's worth downloading the matching worker
//! binary at all) — it is deliberately soft. A false positive just means a
//! variant gets attempted and recorded as `error` (the benchmark loop
//! already tolerates that for every variant); a false negative just means a
//! usable backend is skipped. Neither case corrupts results, so simple
//! heuristics (parsing `lspci`/CIM adapter names) are good enough and avoid
//! pulling in vendor SDKs just to ask "is an AMD GPU present".

use std::process::Stdio;
use std::time::Duration;

use serde::Serialize;

const PROBE_TIMEOUT: Duration = Duration::from_secs(5);

#[derive(Debug, Clone, Default, Serialize)]
pub struct DetectedHardware {
    pub nvidia: bool,
    pub amd: bool,
    pub intel_gpu: bool,
    pub vulkan_loader: bool,
}

pub async fn detect() -> DetectedHardware {
    let names = gpu_adapter_names().await;
    let has = |needle: &str| names.iter().any(|n| n.to_lowercase().contains(needle));

    DetectedHardware {
        nvidia: has("nvidia") || command_ok("nvidia-smi", &["-L"]).await,
        amd: has("amd") || has("radeon") || has("advanced micro devices"),
        intel_gpu: has("intel"),
        vulkan_loader: vulkan_loader_present().await,
    }
}

async fn command_ok(cmd: &str, args: &[&str]) -> bool {
    command_ok_with_timeout(cmd, args, PROBE_TIMEOUT).await
}

async fn command_ok_with_timeout(cmd: &str, args: &[&str], timeout: Duration) -> bool {
    let mut command = tokio::process::Command::new(cmd);
    command
        .args(args)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .kill_on_drop(true);
    matches!(
        tokio::time::timeout(timeout, command.status()).await,
        Ok(Ok(status)) if status.success()
    )
}

async fn probe_output(cmd: &str, args: &[&str], timeout: Duration) -> Option<std::process::Output> {
    let mut command = tokio::process::Command::new(cmd);
    command
        .args(args)
        .stdin(Stdio::null())
        .stderr(Stdio::null())
        .kill_on_drop(true);
    tokio::time::timeout(timeout, command.output())
        .await
        .ok()?
        .ok()
}

/// Best-effort list of GPU adapter name strings, used only to sniff vendors.
async fn gpu_adapter_names() -> Vec<String> {
    if cfg!(target_os = "windows") {
        let out = probe_output(
            "powershell",
            &[
                "-NoProfile",
                "-Command",
                "Get-CimInstance Win32_VideoController | Select-Object -ExpandProperty Name",
            ],
            PROBE_TIMEOUT,
        )
        .await;
        out.filter(|o| o.status.success())
            .map(|o| {
                String::from_utf8_lossy(&o.stdout)
                    .lines()
                    .map(str::to_string)
                    .collect()
            })
            .unwrap_or_default()
    } else {
        let out = probe_output("lspci", &["-nn"], PROBE_TIMEOUT).await;
        match out {
            Some(o) if o.status.success() => String::from_utf8_lossy(&o.stdout)
                .lines()
                .filter(|l| l.contains("VGA compatible controller") || l.contains("3D controller"))
                .map(str::to_string)
                .collect(),
            _ => Vec::new(),
        }
    }
}

/// Whether a working Vulkan loader/ICD is likely present. Compiled-in Vulkan
/// support (`gpu_supported()`) only means the launcher *can* use Vulkan, not
/// that this particular machine has a usable ICD — running the variant
/// anyway on a headless/no-GPU box just produces a confusing `error` row, so
/// we check first.
async fn vulkan_loader_present() -> bool {
    if command_ok("vulkaninfo", &["--summary"]).await {
        return true;
    }
    // `vulkaninfo` ships in a separate `vulkan-tools`-style package and may
    // be absent even with a perfectly good loader installed; fall back to
    // checking for the loader library itself.
    if cfg!(target_os = "windows") {
        std::path::Path::new(r"C:\Windows\System32\vulkan-1.dll").exists()
    } else {
        [
            "/usr/lib/x86_64-linux-gnu/libvulkan.so.1",
            "/usr/lib/libvulkan.so.1",
            "/usr/lib64/libvulkan.so.1",
            "/usr/lib/aarch64-linux-gnu/libvulkan.so.1",
        ]
        .iter()
        .any(|p| std::path::Path::new(p).exists())
    }
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;

    #[tokio::test]
    async fn command_ok_times_out_and_kills_slow_probe() {
        assert!(command_ok_with_timeout("true", &[], Duration::from_secs(1)).await);
        assert!(
            !command_ok_with_timeout("sh", &["-c", "sleep 30"], Duration::from_millis(50)).await
        );
    }
}
