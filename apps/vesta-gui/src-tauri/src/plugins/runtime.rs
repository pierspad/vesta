use crate::plugins::manifest::{PluginManifest, normalize_plugin_scopes};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::time::Duration;
use tauri::{AppHandle, Emitter};
use tokio::io::{AsyncBufRead, AsyncBufReadExt, AsyncWriteExt, BufReader};
use tokio::sync::{Mutex, Notify, Semaphore, mpsc, oneshot};
pub use vesta_plugins::{JsonRpcRequest, JsonRpcResponse};

pub(crate) use vesta_plugins::{MAX_PLUGIN_RPC_LINE_BYTES, read_bounded_rpc_line};
pub(crate) const MAX_PLUGIN_STDERR_LINE_BYTES: usize = 64 * 1024;
const DEFAULT_INIT_TIMEOUT: Duration = Duration::from_secs(10);
pub(crate) const ALLOWED_PLUGIN_CLI_COMMANDS: &[&str] = &[
    "flashcards",
    "translate",
    "transcribe",
    "sync",
    "autosync",
    "refine",
    "extract",
    "ocr",
];
const DEFAULT_PLUGIN_CLI_TIMEOUT_SECS: u64 = 120;
const MIN_PLUGIN_CLI_TIMEOUT_SECS: u64 = 1;
const MAX_PLUGIN_CLI_TIMEOUT_SECS: u64 = 1800;
const MAX_PLUGIN_CLI_ARGS: usize = 256;
const MAX_PLUGIN_CLI_OUTPUT_BYTES: usize = 4 * 1024 * 1024;
const MAX_CONCURRENT_PLUGIN_CLI: usize = 4;

const FORBIDDEN_PLUGIN_CLI_FLAGS: &[&str] = &[
    "--ffmpeg",
    "--ffprobe",
    "--config",
    "--provider-config",
    "--api-key",
    "--api-url",
];

const CLI_ENV_ALLOWLIST: &[&str] = &[
    "PATH",
    "HOME",
    "USERPROFILE",
    "TMPDIR",
    "TEMP",
    "TMP",
    "LANG",
    "LC_ALL",
    "LC_CTYPE",
    "TERM",
    "SystemRoot",
    "WINDIR",
    "COMSPEC",
    "PATHEXT",
    "APPDATA",
    "LOCALAPPDATA",
    "PROGRAMDATA",
    "XDG_DATA_HOME",
    "XDG_CONFIG_HOME",
    "XDG_CACHE_HOME",
    "XDG_RUNTIME_DIR",
];

const BASE_ENV_ALLOWLIST: &[&str] = &[
    "PATH", "TMPDIR", "TEMP", "TMP", "LANG", "LC_ALL", "LC_CTYPE",
];

#[cfg(not(target_os = "windows"))]
const PLATFORM_ENV_ALLOWLIST: &[&str] = &["HOME"];

#[cfg(target_os = "windows")]
const PLATFORM_ENV_ALLOWLIST: &[&str] = &[
    "SYSTEMROOT",
    "WINDIR",
    "COMSPEC",
    "PATHEXT",
    "USERPROFILE",
    "HOMEDRIVE",
    "HOMEPATH",
    "APPDATA",
    "LOCALAPPDATA",
    "PROGRAMDATA",
];

const NETWORK_ENV_ALLOWLIST: &[&str] = &[
    "HTTP_PROXY",
    "HTTPS_PROXY",
    "ALL_PROXY",
    "NO_PROXY",
    "http_proxy",
    "https_proxy",
    "all_proxy",
    "no_proxy",
    "SSL_CERT_FILE",
    "SSL_CERT_DIR",
    "REQUESTS_CA_BUNDLE",
    "CURL_CA_BUNDLE",
];

pub(crate) fn resolve_downloads_dir(data_dir: &Path) -> PathBuf {
    dirs::download_dir()
        .or_else(|| dirs::home_dir().map(|h| h.join("Downloads")))
        .unwrap_or_else(|| data_dir.join("downloads"))
}

fn build_plugin_cli_env<F>(
    plugin_id: &str,
    mut get_parent_env: F,
) -> Vec<(std::ffi::OsString, std::ffi::OsString)>
where
    F: FnMut(&str) -> Option<std::ffi::OsString>,
{
    let mut env_pairs = Vec::new();
    for key in CLI_ENV_ALLOWLIST {
        if let Some(val) = get_parent_env(key) {
            env_pairs.push((std::ffi::OsString::from(key), val));
        }
    }
    env_pairs.push((
        std::ffi::OsString::from("VESTA_INVOKED_BY_PLUGIN"),
        std::ffi::OsString::from(plugin_id),
    ));
    env_pairs
}

fn build_plugin_env<F>(
    plugin_id: &str,
    data_dir: &Path,
    scopes: &[String],
    downloads_dir: Option<&Path>,
    mut get_parent_env: F,
) -> Vec<(std::ffi::OsString, std::ffi::OsString)>
where
    F: FnMut(&str) -> Option<std::ffi::OsString>,
{
    let has_network_scope = scopes.iter().any(|s| s == "network");
    let mut env_pairs = Vec::new();
    for key in BASE_ENV_ALLOWLIST
        .iter()
        .chain(PLATFORM_ENV_ALLOWLIST.iter())
    {
        if let Some(val) = get_parent_env(key) {
            env_pairs.push((std::ffi::OsString::from(key), val));
        }
    }
    if has_network_scope {
        for key in NETWORK_ENV_ALLOWLIST {
            if let Some(val) = get_parent_env(key) {
                env_pairs.push((std::ffi::OsString::from(key), val));
            }
        }
    }
    env_pairs.push((
        std::ffi::OsString::from("PYTHONUTF8"),
        std::ffi::OsString::from("1"),
    ));
    env_pairs.push((
        std::ffi::OsString::from("PYTHONDONTWRITEBYTECODE"),
        std::ffi::OsString::from("1"),
    ));
    env_pairs.push((
        std::ffi::OsString::from("VESTA_PLUGIN_ID"),
        std::ffi::OsString::from(plugin_id),
    ));
    env_pairs.push((
        std::ffi::OsString::from("VESTA_API_VERSION"),
        std::ffi::OsString::from("1"),
    ));
    env_pairs.push((
        std::ffi::OsString::from("VESTA_DATA_DIR"),
        data_dir.as_os_str().to_os_string(),
    ));
    env_pairs.push((
        std::ffi::OsString::from("VESTA_PLUGIN_SCOPES"),
        std::ffi::OsString::from(scopes.join(",")),
    ));
    if let Some(dl_dir) = downloads_dir {
        env_pairs.push((
            std::ffi::OsString::from("VESTA_DOWNLOADS_DIR"),
            dl_dir.as_os_str().to_os_string(),
        ));
    }
    env_pairs
}

pub(crate) fn resolve_plugin_cli_executable_from(
    exe_path: Option<&Path>,
    path_env: Option<&std::ffi::OsStr>,
) -> Option<PathBuf> {
    let cli_bin_name = if cfg!(windows) {
        "vesta-cli.exe"
    } else {
        "vesta-cli"
    };
    let app_bin_name = if cfg!(windows) { "vesta.exe" } else { "vesta" };

    if let Some(sibling) = exe_path
        .and_then(|p| p.parent())
        .map(|dir| dir.join(cli_bin_name))
        .filter(|candidate| candidate.is_file())
    {
        return Some(sibling);
    }

    if let Some(exe) = exe_path.filter(|p| p.is_file())
        && let Some(file_name) = exe.file_name().and_then(|n| n.to_str())
    {
        let is_exact_vesta = if cfg!(windows) {
            file_name.eq_ignore_ascii_case(app_bin_name)
        } else {
            file_name == app_bin_name
        };
        if is_exact_vesta {
            return Some(exe.to_path_buf());
        }
    }

    if let Some(paths) = path_env {
        for dir in std::env::split_paths(paths) {
            let candidate = dir.join(cli_bin_name);
            if candidate.is_file() {
                return Some(candidate);
            }
        }
    }

    None
}

pub(crate) fn validate_plugin_cli_request(
    params: &serde_json::Value,
) -> Result<(String, Vec<String>, Duration), String> {
    let command = params
        .get("command")
        .and_then(|v| v.as_str())
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .ok_or_else(|| "Missing or empty 'command' parameter".to_string())?;

    if !ALLOWED_PLUGIN_CLI_COMMANDS.contains(&command) {
        return Err(format!(
            "CLI command '{command}' is not permitted; allowed commands: {}",
            ALLOWED_PLUGIN_CLI_COMMANDS.join(", ")
        ));
    }

    let mut args = Vec::new();
    if let Some(raw_args) = params.get("args")
        && !raw_args.is_null()
    {
        let items = raw_args
            .as_array()
            .ok_or_else(|| "'args' must be an array of strings".to_string())?;
        if items.len() > MAX_PLUGIN_CLI_ARGS {
            return Err(format!(
                "Too many CLI arguments ({}, max {MAX_PLUGIN_CLI_ARGS})",
                items.len()
            ));
        }
        for (idx, item) in items.iter().enumerate() {
            let text = item
                .as_str()
                .ok_or_else(|| format!("CLI argument at index {idx} must be a string"))?;
            if text.contains('\0') {
                return Err(format!(
                    "CLI argument at index {idx} contains an invalid NUL byte"
                ));
            }
            let flag_part = text.split('=').next().unwrap_or(text);
            let flag_lower = flag_part.to_ascii_lowercase();
            if FORBIDDEN_PLUGIN_CLI_FLAGS.contains(&flag_lower.as_str()) {
                return Err(format!(
                    "CLI argument '{flag_part}' is forbidden for plugin invocations"
                ));
            }
            if command == "translate"
                && flag_part.starts_with('-')
                && !flag_part.starts_with("--")
                && flag_part[1..].contains('c')
            {
                return Err(
                    "CLI argument '-c' is forbidden for plugin 'translate' invocations".to_string(),
                );
            }
            args.push(text.to_string());
        }
    }

    let timeout_secs = match params.get("timeoutSecs") {
        None | Some(serde_json::Value::Null) => DEFAULT_PLUGIN_CLI_TIMEOUT_SECS,
        Some(val) => val
            .as_u64()
            .ok_or_else(|| "'timeoutSecs' must be a non-negative integer".to_string())?
            .clamp(MIN_PLUGIN_CLI_TIMEOUT_SECS, MAX_PLUGIN_CLI_TIMEOUT_SECS),
    };

    Ok((command.to_string(), args, Duration::from_secs(timeout_secs)))
}

async fn read_capped_stream<R: tokio::io::AsyncRead + Unpin>(
    mut reader: R,
    cap: usize,
) -> std::io::Result<(Vec<u8>, bool)> {
    use tokio::io::AsyncReadExt;

    let mut collected = Vec::new();
    let mut truncated = false;
    let mut buf = [0u8; 8192];
    loop {
        let n = reader.read(&mut buf).await?;
        if n == 0 {
            break;
        }
        if collected.len() < cap {
            let remaining = cap - collected.len();
            let take = n.min(remaining);
            collected.extend_from_slice(&buf[..take]);
            if take < n {
                truncated = true;
            }
        } else {
            truncated = true;
        }
    }
    Ok((collected, truncated))
}

async fn send_rpc_result(
    stdin_tx: &mpsc::Sender<String>,
    id: &serde_json::Value,
    result: serde_json::Value,
) {
    let resp = serde_json::json!({
        "jsonrpc": "2.0",
        "id": id,
        "result": result,
    });
    if let Ok(line) = serde_json::to_string(&resp) {
        let _ = stdin_tx.send(line + "\n").await;
    }
}

async fn send_rpc_error(
    stdin_tx: &mpsc::Sender<String>,
    id: &serde_json::Value,
    code: i64,
    message: impl Into<String>,
) {
    let resp = serde_json::json!({
        "jsonrpc": "2.0",
        "id": id,
        "error": {
            "code": code,
            "message": message.into(),
        },
    });
    if let Ok(line) = serde_json::to_string(&resp) {
        let _ = stdin_tx.send(line + "\n").await;
    }
}

async fn wait_for_shutdown(exited: &AtomicBool, shutdown_notify: &Notify) {
    loop {
        let notified = shutdown_notify.notified();
        tokio::pin!(notified);
        notified.as_mut().enable();
        if exited.load(Ordering::SeqCst) {
            break;
        }
        notified.as_mut().await;
    }
}

async fn execute_plugin_cli_command(
    cli_bin: &Path,
    plugin_id: &str,
    command: &str,
    args: &[String],
    timeout: Duration,
    exited: &AtomicBool,
    shutdown_notify: &Notify,
) -> Result<serde_json::Value, String> {
    // Run Vesta's bundled CLI with a stripped, allowlisted environment so host
    // credentials (e.g. API keys) are never exposed to plugin-triggered runs.
    let mut cmd = tokio::process::Command::new(cli_bin);
    cmd.arg(command)
        .args(args)
        .kill_on_drop(true)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .env_clear();
    #[cfg(windows)]
    cmd.creation_flags(0x0800_0000);

    for (key, val) in build_plugin_cli_env(plugin_id, |k| std::env::var_os(k)) {
        cmd.env(key, val);
    }

    let mut child = cmd.spawn().map_err(|e| {
        format!(
            "Failed to execute Vesta CLI '{command}' ({}): {e}",
            cli_bin.display()
        )
    })?;

    let stdout_task = child
        .stdout
        .take()
        .map(|out| tokio::spawn(read_capped_stream(out, MAX_PLUGIN_CLI_OUTPUT_BYTES)));
    let stderr_task = child
        .stderr
        .take()
        .map(|err| tokio::spawn(read_capped_stream(err, MAX_PLUGIN_CLI_OUTPUT_BYTES)));

    let status = tokio::select! {
        wait_res = child.wait() => {
            wait_res.map_err(|e| format!("Failed waiting on Vesta CLI '{command}': {e}"))?
        }
        _ = tokio::time::sleep(timeout) => {
            let _ = child.kill().await;
            let _ = child.wait().await;
            if let Some(task) = stdout_task {
                task.abort();
            }
            if let Some(task) = stderr_task {
                task.abort();
            }
            return Err(format!(
                "Vesta CLI command '{command}' timed out after {}s",
                timeout.as_secs()
            ));
        }
        _ = wait_for_shutdown(exited, shutdown_notify) => {
            let _ = child.kill().await;
            let _ = child.wait().await;
            if let Some(task) = stdout_task {
                task.abort();
            }
            if let Some(task) = stderr_task {
                task.abort();
            }
            return Err(format!(
                "Vesta CLI command '{command}' cancelled because plugin '{plugin_id}' stopped"
            ));
        }
    };

    let (out_bytes, out_trunc) = match stdout_task {
        Some(task) => task
            .await
            .map_err(|e| format!("Failed collecting Vesta CLI stdout: {e}"))?
            .map_err(|e| format!("Failed reading Vesta CLI stdout: {e}"))?,
        None => (Vec::new(), false),
    };
    let (err_bytes, err_trunc) = match stderr_task {
        Some(task) => task
            .await
            .map_err(|e| format!("Failed collecting Vesta CLI stderr: {e}"))?
            .map_err(|e| format!("Failed reading Vesta CLI stderr: {e}"))?,
        None => (Vec::new(), false),
    };

    Ok(serde_json::json!({
        "exitCode": status.code().unwrap_or(-1),
        "ok": status.success(),
        "stdout": String::from_utf8_lossy(&out_bytes),
        "stderr": String::from_utf8_lossy(&err_bytes),
        "truncated": out_trunc || err_trunc,
    }))
}

pub(crate) async fn read_bounded_stderr_line<R: AsyncBufRead + Unpin>(
    reader: &mut R,
    max_bytes: usize,
) -> Result<Option<(String, bool)>, std::io::Error> {
    let mut buf = Vec::new();
    let mut truncated = false;
    loop {
        let available = reader.fill_buf().await?;
        if available.is_empty() {
            if buf.is_empty() && !truncated {
                return Ok(None);
            }
            while matches!(buf.last(), Some(b'\n' | b'\r')) {
                buf.pop();
            }
            return Ok(Some((
                String::from_utf8_lossy(&buf).into_owned(),
                truncated,
            )));
        }
        let newline_pos = available.iter().position(|&b| b == b'\n');
        let take_len = newline_pos.map_or(available.len(), |pos| pos + 1);
        if !truncated {
            let remaining = max_bytes.saturating_sub(buf.len());
            let copy_len = take_len.min(remaining);
            buf.extend_from_slice(&available[..copy_len]);
            if copy_len < take_len {
                truncated = true;
            }
        }
        reader.consume(take_len);
        if newline_pos.is_some() {
            while matches!(buf.last(), Some(b'\n' | b'\r')) {
                buf.pop();
            }
            return Ok(Some((
                String::from_utf8_lossy(&buf).into_owned(),
                truncated,
            )));
        }
    }
}

async fn kill_and_reap_child(
    child_handle: &std::sync::Mutex<Option<tokio::process::Child>>,
    exited: &AtomicBool,
    shutdown_notify: &Notify,
) {
    exited.store(true, Ordering::SeqCst);
    shutdown_notify.notify_waiters();
    let child = {
        let mut guard = child_handle.lock().unwrap_or_else(|e| e.into_inner());
        guard.take()
    };
    if let Some(mut child) = child {
        let _ = child.kill().await;
        let _ = child.wait().await;
    }
}

#[derive(Clone)]
struct PluginHostRequestContext {
    plugin_id: String,
    has_cli_scope: bool,
    cli_binary_override: Option<PathBuf>,
    cli_semaphore: Arc<Semaphore>,
    latest_values: Arc<Mutex<HashMap<String, serde_json::Value>>>,
    stdin_tx: mpsc::Sender<String>,
    exited: Arc<AtomicBool>,
    shutdown_notify: Arc<Notify>,
}

impl PluginHostRequestContext {
    fn resolve_cli_binary(&self) -> Option<PathBuf> {
        if let Some(ref bin) = self.cli_binary_override {
            return Some(bin.clone());
        }
        let exe_path = std::env::current_exe().ok();
        let path_env = std::env::var_os("PATH");
        resolve_plugin_cli_executable_from(exe_path.as_deref(), path_env.as_deref())
    }

    async fn handle_request(
        &self,
        id: serde_json::Value,
        method: &str,
        params: Option<&serde_json::Value>,
    ) {
        match method {
            "ui.getValues" => {
                let screen = params
                    .and_then(|p| p.get("screen"))
                    .and_then(|s| s.as_str())
                    .unwrap_or("main");
                let screen_vals = {
                    let vals = self.latest_values.lock().await;
                    vals.get(screen).cloned().unwrap_or(serde_json::json!({}))
                };
                send_rpc_result(
                    &self.stdin_tx,
                    &id,
                    serde_json::json!({ "values": screen_vals }),
                )
                .await;
            }
            "vesta.cli" => {
                if !self.has_cli_scope {
                    send_rpc_error(
                        &self.stdin_tx,
                        &id,
                        -32003,
                        format!(
                            "Plugin '{}' does not declare the required 'vesta:cli' permission scope",
                            self.plugin_id
                        ),
                    )
                    .await;
                    return;
                }
                let raw_params = params.cloned().unwrap_or(serde_json::Value::Null);
                let (command, args, timeout) = match validate_plugin_cli_request(&raw_params) {
                    Ok(valid) => valid,
                    Err(err) => {
                        send_rpc_error(&self.stdin_tx, &id, -32602, err).await;
                        return;
                    }
                };
                let Some(cli_bin) = self.resolve_cli_binary() else {
                    send_rpc_error(
                        &self.stdin_tx,
                        &id,
                        -32004,
                        "Unable to locate Vesta CLI executable (vesta-cli or vesta)",
                    )
                    .await;
                    return;
                };
                let ctx = self.clone();
                tokio::spawn(async move {
                    let _permit = tokio::select! {
                        permit_res = ctx.cli_semaphore.acquire() => {
                            match permit_res {
                                Ok(permit) => permit,
                                Err(_) => {
                                    send_rpc_error(
                                        &ctx.stdin_tx,
                                        &id,
                                        -32000,
                                        "Plugin CLI semaphore closed",
                                    )
                                    .await;
                                    return;
                                }
                            }
                        }
                        _ = wait_for_shutdown(&ctx.exited, &ctx.shutdown_notify) => {
                            send_rpc_error(
                                &ctx.stdin_tx,
                                &id,
                                -32000,
                                format!(
                                    "Vesta CLI command '{command}' cancelled because plugin '{}' stopped",
                                    ctx.plugin_id
                                ),
                            )
                            .await;
                            return;
                        }
                    };
                    match execute_plugin_cli_command(
                        &cli_bin,
                        &ctx.plugin_id,
                        &command,
                        &args,
                        timeout,
                        &ctx.exited,
                        &ctx.shutdown_notify,
                    )
                    .await
                    {
                        Ok(result) => send_rpc_result(&ctx.stdin_tx, &id, result).await,
                        Err(err) => send_rpc_error(&ctx.stdin_tx, &id, -32000, err).await,
                    }
                });
            }
            _ => {
                send_rpc_error(
                    &self.stdin_tx,
                    &id,
                    -32601,
                    format!("Unsupported host RPC method: {method}"),
                )
                .await;
            }
        }
    }
}

pub type PendingRequests =
    Arc<Mutex<HashMap<u64, oneshot::Sender<Result<serde_json::Value, String>>>>>;

#[allow(dead_code)]
pub struct ActivePluginProcess {
    pub plugin_id: String,
    pub plugin_dir: PathBuf,
    stdin_tx: mpsc::Sender<String>,
    pending_requests: PendingRequests,
    pub latest_values: Arc<Mutex<HashMap<String, serde_json::Value>>>,
    next_id: AtomicU64,
    initialized: AtomicBool,
    exited: Arc<AtomicBool>,
    shutdown_notify: Arc<Notify>,
    child_handle: Arc<std::sync::Mutex<Option<tokio::process::Child>>>,
}

impl ActivePluginProcess {
    pub fn is_alive(&self) -> bool {
        if self.exited.load(Ordering::SeqCst) || self.stdin_tx.is_closed() {
            return false;
        }
        let mut guard = self.child_handle.lock().unwrap_or_else(|e| e.into_inner());
        let Some(child) = guard.as_mut() else {
            self.exited.store(true, Ordering::SeqCst);
            return false;
        };
        match child.try_wait() {
            Ok(None) => true,
            Ok(Some(_)) | Err(_) => {
                self.exited.store(true, Ordering::SeqCst);
                false
            }
        }
    }
}

#[derive(Default)]
struct PluginSlot {
    init_mutex: Mutex<()>,
    generation: AtomicU64,
    stop_notify: Notify,
}

pub struct PluginRuntimeManager {
    processes: Arc<Mutex<HashMap<String, Arc<ActivePluginProcess>>>>,
    slots: Arc<Mutex<HashMap<String, Arc<PluginSlot>>>>,
    #[cfg(test)]
    cli_binary_override: Option<PathBuf>,
}

impl Default for PluginRuntimeManager {
    fn default() -> Self {
        Self {
            processes: Arc::new(Mutex::new(HashMap::new())),
            slots: Arc::new(Mutex::new(HashMap::new())),
            #[cfg(test)]
            cli_binary_override: None,
        }
    }
}

impl PluginRuntimeManager {
    pub fn new() -> Self {
        Self::default()
    }

    #[cfg(test)]
    pub(crate) fn new_with_cli_binary(cli_binary: PathBuf) -> Self {
        Self {
            cli_binary_override: Some(cli_binary),
            ..Self::default()
        }
    }

    async fn slot_for(&self, plugin_id: &str) -> Arc<PluginSlot> {
        let mut slots = self.slots.lock().await;
        slots
            .entry(plugin_id.to_string())
            .or_insert_with(|| Arc::new(PluginSlot::default()))
            .clone()
    }

    /// Stops and removes any active process for the given plugin.
    pub async fn stop_plugin(&self, plugin_id: &str) {
        let slot = self.slot_for(plugin_id).await;
        slot.generation.fetch_add(1, Ordering::SeqCst);
        slot.stop_notify.notify_waiters();

        let process_before = {
            let mut procs = self.processes.lock().await;
            procs.remove(plugin_id)
        };

        let _init_guard = slot.init_mutex.lock().await;

        let process_after = {
            let mut procs = self.processes.lock().await;
            procs.remove(plugin_id)
        };

        for proc in [process_before, process_after].into_iter().flatten() {
            // Attempt graceful shutdown
            let _ = Self::send_raw_request(
                &proc,
                "shutdown",
                serde_json::json!({}),
                Duration::from_millis(500),
            )
            .await;

            kill_and_reap_child(&proc.child_handle, &proc.exited, &proc.shutdown_notify).await;
            let mut pending = proc.pending_requests.lock().await;
            for (_, tx) in pending.drain() {
                let _ = tx.send(Err("Plugin stopped".to_string()));
            }
        }
    }

    /// Ensures the plugin child process is running, spawning it if necessary.
    #[allow(clippy::too_many_arguments)]
    pub async fn ensure_running(
        &self,
        manifest: &PluginManifest,
        plugin_dir: &Path,
        app_handle: Option<AppHandle>,
        locale: &str,
        settings: &HashMap<String, serde_json::Value>,
        expert_mode: bool,
    ) -> Result<Arc<ActivePluginProcess>, String> {
        self.ensure_running_with_init_timeout(
            manifest,
            plugin_dir,
            app_handle,
            locale,
            settings,
            expert_mode,
            DEFAULT_INIT_TIMEOUT,
        )
        .await
    }

    #[allow(clippy::too_many_arguments)]
    pub(crate) async fn ensure_running_with_init_timeout(
        &self,
        manifest: &PluginManifest,
        plugin_dir: &Path,
        app_handle: Option<AppHandle>,
        locale: &str,
        settings: &HashMap<String, serde_json::Value>,
        expert_mode: bool,
        init_timeout: Duration,
    ) -> Result<Arc<ActivePluginProcess>, String> {
        {
            let mut procs = self.processes.lock().await;
            if let Some(existing) = procs.get(&manifest.id) {
                if existing.is_alive() {
                    return Ok(existing.clone());
                }
                procs.remove(&manifest.id);
            }
        }

        let slot = self.slot_for(&manifest.id).await;
        let _init_guard = slot.init_mutex.lock().await;

        {
            let mut procs = self.processes.lock().await;
            if let Some(existing) = procs.get(&manifest.id) {
                if existing.is_alive() {
                    return Ok(existing.clone());
                }
                procs.remove(&manifest.id);
            }
        }

        let start_gen = slot.generation.load(Ordering::SeqCst);
        let scopes = normalize_plugin_scopes(&manifest.id, &manifest.permissions.scopes)?;
        let has_downloads_scope = scopes.iter().any(|s| s == "filesystem:downloads");

        // Spawn child process
        let command = manifest.resolve_command();
        if command.is_empty() {
            return Err("Plugin manifest specifies empty entry command".to_string());
        }

        let executable = &command[0];
        let args = &command[1..];

        let data_dir = plugin_dir.join("data");
        tokio::fs::create_dir_all(&data_dir)
            .await
            .map_err(|e| format!("Failed to create plugin data directory: {e}"))?;
        let downloads_dir = has_downloads_scope.then(|| resolve_downloads_dir(&data_dir));

        let mut cmd = tokio::process::Command::new(executable);
        cmd.args(args)
            .kill_on_drop(true)
            .current_dir(plugin_dir)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .env_clear();
        #[cfg(windows)]
        cmd.creation_flags(0x0800_0000);

        for (key, val) in build_plugin_env(
            &manifest.id,
            &data_dir,
            &scopes,
            downloads_dir.as_deref(),
            |k| std::env::var_os(k),
        ) {
            cmd.env(key, val);
        }

        let mut child = cmd.spawn().map_err(|e| {
            format!(
                "Failed to spawn plugin '{}' ({}): {e}",
                manifest.id, executable
            )
        })?;

        let Some(stdin) = child.stdin.take() else {
            let _ = child.kill().await;
            let _ = child.wait().await;
            return Err("Failed to capture stdin for plugin process".to_string());
        };
        let Some(stdout) = child.stdout.take() else {
            let _ = child.kill().await;
            let _ = child.wait().await;
            return Err("Failed to capture stdout for plugin process".to_string());
        };
        let Some(stderr) = child.stderr.take() else {
            let _ = child.kill().await;
            let _ = child.wait().await;
            return Err("Failed to capture stderr for plugin process".to_string());
        };

        let (stdin_tx, mut stdin_rx) = mpsc::channel::<String>(64);
        let pending = Arc::new(Mutex::new(HashMap::<
            u64,
            oneshot::Sender<Result<serde_json::Value, String>>,
        >::new()));
        let latest_values = Arc::new(Mutex::new(HashMap::<String, serde_json::Value>::new()));
        let exited = Arc::new(AtomicBool::new(false));
        let shutdown_notify = Arc::new(Notify::new());
        let child_handle = Arc::new(std::sync::Mutex::new(Some(child)));
        let has_cli_scope = scopes.iter().any(|s| s == "vesta:cli");
        let cli_binary_override = {
            #[cfg(test)]
            {
                self.cli_binary_override.clone()
            }
            #[cfg(not(test))]
            {
                None
            }
        };

        // Stdin writer task
        tokio::spawn(async move {
            let mut stdin = stdin;
            while let Some(line) = stdin_rx.recv().await {
                if stdin.write_all(line.as_bytes()).await.is_err() {
                    break;
                }
                if stdin.flush().await.is_err() {
                    break;
                }
            }
        });

        // Stdout reader task (JSON-RPC)
        let pending_clone = pending.clone();
        let processes_clone = self.processes.clone();
        let plugin_id = manifest.id.clone();
        let app_handle_clone = app_handle.clone();
        let exited_clone = exited.clone();
        let shutdown_notify_clone = shutdown_notify.clone();
        let child_handle_clone = child_handle.clone();
        let data_dir_for_reader = data_dir.clone();
        let downloads_dir_for_reader = downloads_dir.clone();
        let host_request_ctx = PluginHostRequestContext {
            plugin_id: manifest.id.clone(),
            has_cli_scope,
            cli_binary_override,
            cli_semaphore: Arc::new(Semaphore::new(MAX_CONCURRENT_PLUGIN_CLI)),
            latest_values: latest_values.clone(),
            stdin_tx: stdin_tx.clone(),
            exited: exited.clone(),
            shutdown_notify: shutdown_notify.clone(),
        };

        tokio::spawn(async move {
            let mut reader = BufReader::new(stdout);
            let mut fatal_error: Option<String> = None;
            loop {
                match read_bounded_rpc_line(&mut reader, MAX_PLUGIN_RPC_LINE_BYTES).await {
                    Ok(Some(line)) => {
                        let trimmed = line.trim();
                        if trimmed.is_empty() {
                            continue;
                        }

                        if let Ok(msg) = serde_json::from_str::<JsonRpcResponse>(trimmed) {
                            let valid_id = msg
                                .id
                                .as_ref()
                                .filter(|v| !v.is_null() && (v.is_string() || v.is_number()));

                            // Check if message is a request from plugin to host (has valid id AND method)
                            if let Some(method) = msg.method.as_deref()
                                && let Some(id) = valid_id
                            {
                                host_request_ctx
                                    .handle_request(id.clone(), method, msg.params.as_ref())
                                    .await;
                                continue;
                            }

                            // Check if response has a numeric ID matching a pending host request
                            if let Some(id) = valid_id.and_then(|v| v.as_u64()) {
                                let sender = {
                                    let mut map = pending_clone.lock().await;
                                    map.remove(&id)
                                };
                                if let Some(tx) = sender {
                                    if let Some(err) = msg.error {
                                        let _ = tx.send(Err(format!(
                                            "[RPC Error {}] {}",
                                            err.code, err.message
                                        )));
                                    } else {
                                        let _ = tx.send(Ok(msg
                                            .result
                                            .unwrap_or(serde_json::Value::Null)));
                                    }
                                }
                            } else if let Some(method) = msg.method {
                                // It's a notification from plugin -> host
                                let params = msg.params.unwrap_or(serde_json::Value::Null);
                                Self::handle_notification(
                                    &plugin_id,
                                    &method,
                                    params,
                                    app_handle_clone.as_ref(),
                                    &data_dir_for_reader,
                                    downloads_dir_for_reader.as_deref(),
                                );
                            }
                        } else {
                            eprintln!("[plugin:{plugin_id}] non-rpc stdout: {trimmed}");
                        }
                    }
                    Ok(None) => {
                        exited_clone.store(true, Ordering::SeqCst);
                        shutdown_notify_clone.notify_waiters();
                        break;
                    }
                    Err(err) => {
                        eprintln!("[plugin:{plugin_id}] stdout reader error: {err}");
                        fatal_error = Some(err);
                        exited_clone.store(true, Ordering::SeqCst);
                        shutdown_notify_clone.notify_waiters();
                        break;
                    }
                }
            }

            let drain_msg = fatal_error
                .clone()
                .unwrap_or_else(|| "Plugin process closed stdout unexpectedly".to_string());
            {
                let mut map = pending_clone.lock().await;
                for (_, tx) in map.drain() {
                    let _ = tx.send(Err(drain_msg.clone()));
                }
            }
            kill_and_reap_child(&child_handle_clone, &exited_clone, &shutdown_notify_clone).await;
            let mut procs = processes_clone.lock().await;
            if let Some(current) = procs.get(&plugin_id)
                && Arc::ptr_eq(&current.child_handle, &child_handle_clone)
            {
                procs.remove(&plugin_id);
            }
        });

        // Bounded stderr logger task
        let plugin_id_err = manifest.id.clone();
        let app_handle_err = app_handle.clone();
        tokio::spawn(async move {
            let mut reader = BufReader::new(stderr);
            while let Ok(Some((line, was_truncated))) =
                read_bounded_stderr_line(&mut reader, MAX_PLUGIN_STDERR_LINE_BYTES).await
            {
                let formatted = if was_truncated {
                    format!("{line}... [truncated]")
                } else {
                    line
                };
                eprintln!("[plugin:{plugin_id_err}:stderr] {formatted}");
                if let Some(ref app) = app_handle_err {
                    let _ = app.emit(
                        "plugin:log",
                        serde_json::json!({
                            "pluginId": plugin_id_err,
                            "level": "stderr",
                            "msg": formatted,
                        }),
                    );
                }
            }
        });

        let active = Arc::new(ActivePluginProcess {
            plugin_id: manifest.id.clone(),
            plugin_dir: plugin_dir.to_path_buf(),
            stdin_tx,
            pending_requests: pending,
            latest_values,
            next_id: AtomicU64::new(1),
            initialized: AtomicBool::new(false),
            exited,
            shutdown_notify,
            child_handle,
        });

        // Initialize plugin outside `self.processes` lock
        let mut permissions_obj = serde_json::Map::new();
        permissions_obj.insert(
            "scopes".to_string(),
            serde_json::Value::Array(scopes.into_iter().map(serde_json::Value::String).collect()),
        );
        if let Some(ref dl_dir) = downloads_dir {
            permissions_obj.insert(
                "downloadsDir".to_string(),
                serde_json::Value::String(dl_dir.to_string_lossy().into_owned()),
            );
        }

        let init_params = serde_json::json!({
            "apiVersion": 1,
            "dataDir": data_dir.to_string_lossy(),
            "locale": locale,
            "settings": settings,
            "expertMode": expert_mode,
            "permissions": serde_json::Value::Object(permissions_obj),
            "host": {
                "vestaVersion": env!("CARGO_PKG_VERSION"),
                "platform": std::env::consts::OS,
                "capabilities": [
                    "footer",
                    "card",
                    "pagination",
                    "mediaPlayer",
                    "pathPreviewModal",
                    "pathClearable",
                    "settingsReload"
                ]
            }
        });

        let init_res = tokio::select! {
            res = Self::send_raw_request(&active, "initialize", init_params, init_timeout) => res,
            _ = async {
                loop {
                    let notified = slot.stop_notify.notified();
                    tokio::pin!(notified);
                    notified.as_mut().enable();
                    if slot.generation.load(Ordering::SeqCst) != start_gen {
                        break;
                    }
                    notified.as_mut().await;
                }
            } => Err("Plugin initialization cancelled by stop_plugin".to_string()),
        };

        if let Err(e) = init_res {
            kill_and_reap_child(
                &active.child_handle,
                &active.exited,
                &active.shutdown_notify,
            )
            .await;
            return Err(format!(
                "Plugin '{}' failed to initialize: {e}",
                manifest.id
            ));
        }

        let mut procs = self.processes.lock().await;
        if slot.generation.load(Ordering::SeqCst) != start_gen {
            drop(procs);
            kill_and_reap_child(
                &active.child_handle,
                &active.exited,
                &active.shutdown_notify,
            )
            .await;
            return Err(format!(
                "Plugin '{}' was stopped during initialization",
                manifest.id
            ));
        }

        active.initialized.store(true, Ordering::SeqCst);
        procs.insert(manifest.id.clone(), active.clone());
        Ok(active)
    }

    /// Handles notifications received from the plugin child process.
    fn handle_notification(
        plugin_id: &str,
        method: &str,
        params: serde_json::Value,
        app_handle: Option<&AppHandle>,
        data_dir: &Path,
        downloads_dir: Option<&Path>,
    ) {
        if let Some(app) = app_handle {
            match method {
                "ui.notify" => {
                    let level = params
                        .get("level")
                        .and_then(|v| v.as_str())
                        .unwrap_or("info");
                    let msg = params.get("msg").and_then(|v| v.as_str()).unwrap_or("");
                    let _ = app.emit(
                        "plugin:notify",
                        serde_json::json!({
                            "pluginId": plugin_id,
                            "level": level,
                            "msg": msg
                        }),
                    );
                }
                "ui.progress" => {
                    let id = params.get("id").and_then(|v| v.as_str()).unwrap_or("");
                    let value = params.get("value").and_then(|v| v.as_f64()).unwrap_or(0.0);
                    let label = params.get("label").and_then(|v| v.as_str()).unwrap_or("");
                    let _ = app.emit(
                        "plugin:progress",
                        serde_json::json!({
                            "pluginId": plugin_id,
                            "id": id,
                            "value": value,
                            "label": label
                        }),
                    );
                }
                "ui.update" => {
                    use tauri::Manager;
                    let screen = params
                        .get("screen")
                        .and_then(|v| v.as_str())
                        .unwrap_or("main");
                    let mut root = params
                        .get("root")
                        .cloned()
                        .unwrap_or(serde_json::Value::Null);
                    let mut patch = params
                        .get("patch")
                        .cloned()
                        .unwrap_or(serde_json::Value::Null);
                    let mut footer = params
                        .get("footer")
                        .cloned()
                        .unwrap_or(serde_json::Value::Null);
                    if let Some(allowlist) = app.try_state::<crate::media_stream::MediaAllowlist>()
                    {
                        let mut payload = serde_json::json!({
                            "root": root,
                            "patch": patch,
                            "footer": footer,
                        });
                        crate::plugins::allowlist_plugin_media_paths(
                            &mut payload,
                            &allowlist,
                            data_dir,
                            downloads_dir,
                        );
                        if let Some(obj) = payload.as_object_mut() {
                            root = obj.remove("root").unwrap_or(serde_json::Value::Null);
                            patch = obj.remove("patch").unwrap_or(serde_json::Value::Null);
                            footer = obj.remove("footer").unwrap_or(serde_json::Value::Null);
                        }
                    }
                    let mut event_payload = serde_json::json!({
                        "pluginId": plugin_id,
                        "screen": screen,
                        "root": root,
                        "patch": patch,
                    });
                    if !footer.is_null() {
                        event_payload["footer"] = footer;
                    }
                    let _ = app.emit("plugin:update", event_payload);
                }
                "vesta.openInFlashcards" => {
                    let video_path = params
                        .get("videoPath")
                        .and_then(|v| v.as_str())
                        .unwrap_or("");
                    let subtitle_path = params
                        .get("subtitlePath")
                        .and_then(|v| v.as_str())
                        .unwrap_or("");
                    let _ = app.emit(
                        "plugin:openInFlashcards",
                        serde_json::json!({
                            "pluginId": plugin_id,
                            "videoPath": video_path,
                            "subtitlePath": subtitle_path,
                            "subtitleLanguage": params.get("subtitleLanguage").and_then(|v| v.as_str())
                        }),
                    );
                }
                "vesta.openInSynchronize" => {
                    let video_path = params
                        .get("videoPath")
                        .and_then(|v| v.as_str())
                        .unwrap_or("");
                    let subtitle_path = params
                        .get("subtitlePath")
                        .and_then(|v| v.as_str())
                        .unwrap_or("");
                    let _ = app.emit(
                        "plugin:openInSynchronize",
                        serde_json::json!({
                            "pluginId": plugin_id,
                            "videoPath": video_path,
                            "subtitlePath": subtitle_path,
                        }),
                    );
                }
                "vesta.log" | "ui.log" => {
                    let level = params
                        .get("level")
                        .and_then(|v| v.as_str())
                        .unwrap_or("info");
                    let msg = params.get("msg").and_then(|v| v.as_str()).unwrap_or("");
                    let _ = app.emit(
                        "plugin:log",
                        serde_json::json!({
                            "pluginId": plugin_id,
                            "level": level,
                            "msg": msg
                        }),
                    );
                }
                _ => {
                    eprintln!("[plugin:{plugin_id}] Unhandled notification: {method}");
                }
            }
        }
    }

    /// Sends a JSON-RPC request to the running child process and awaits its result.
    pub(super) async fn send_raw_request(
        process: &ActivePluginProcess,
        method: &str,
        params: serde_json::Value,
        timeout: Duration,
    ) -> Result<serde_json::Value, String> {
        if process.exited.load(Ordering::SeqCst) {
            return Err("Plugin process has already exited".to_string());
        }
        let req_id = process.next_id.fetch_add(1, Ordering::SeqCst);
        let request = JsonRpcRequest {
            jsonrpc: "2.0".to_string(),
            id: req_id,
            method: method.to_string(),
            params,
        };

        let json_line = serde_json::to_string(&request)
            .map_err(|e| format!("Failed to serialize RPC request: {e}"))?
            + "\n";

        let (tx, rx) = oneshot::channel();
        {
            let mut map = process.pending_requests.lock().await;
            if process.exited.load(Ordering::SeqCst) {
                return Err("Plugin process has already exited".to_string());
            }
            map.insert(req_id, tx);
        }

        if process.stdin_tx.send(json_line).await.is_err() {
            let mut map = process.pending_requests.lock().await;
            map.remove(&req_id);
            return Err("Failed to write to plugin stdin (process closed)".to_string());
        }

        match tokio::time::timeout(timeout, rx).await {
            Ok(Ok(result)) => result,
            Ok(Err(_)) => Err("Plugin process dropped request receiver".to_string()),
            Err(_) => {
                let mut map = process.pending_requests.lock().await;
                map.remove(&req_id);
                Err(format!("RPC call '{method}' timed out after {timeout:?}"))
            }
        }
    }

    /// Invokes `render` on the plugin child process.
    pub async fn render(
        &self,
        process: &ActivePluginProcess,
        screen: &str,
        params: serde_json::Value,
        locale: &str,
        expert_mode: bool,
    ) -> Result<serde_json::Value, String> {
        if params.is_object() {
            let mut vals = process.latest_values.lock().await;
            vals.entry(screen.to_string())
                .or_insert_with(|| params.clone());
        }
        Self::send_raw_request(
            process,
            "render",
            serde_json::json!({
                "screen": screen,
                "params": params,
                "locale": locale,
                "expertMode": expert_mode,
            }),
            Duration::from_secs(15),
        )
        .await
    }

    /// Invokes `event` on the plugin child process.
    #[allow(clippy::too_many_arguments)]
    pub async fn dispatch_event(
        &self,
        process: &ActivePluginProcess,
        screen: &str,
        widget_id: &str,
        event_type: &str,
        values: serde_json::Value,
        locale: &str,
        expert_mode: bool,
    ) -> Result<serde_json::Value, String> {
        {
            let mut vals = process.latest_values.lock().await;
            vals.insert(screen.to_string(), values.clone());
        }

        Self::send_raw_request(
            process,
            "event",
            serde_json::json!({
                "screen": screen,
                "widgetId": widget_id,
                "type": event_type,
                "values": values,
                "locale": locale,
                "expertMode": expert_mode,
            }),
            Duration::from_secs(30),
        )
        .await
    }
}

#[cfg(test)]
mod tests;
