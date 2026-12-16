use super::*;
use vesta_plugins::{MAX_PLUGIN_RPC_LINE_BYTES, read_bounded_rpc_line};
pub(super) fn default_plugins_dir() -> PathBuf {
    dirs::data_dir()
        .unwrap_or_else(std::env::temp_dir)
        .join("vesta")
        .join("plugins")
}

pub(super) fn resolve_plugin_command(plugin: &Value) -> Result<Vec<String>, String> {
    let entry = plugin
        .get("manifest")
        .and_then(|m| m.get("entry"))
        .ok_or_else(|| "Invalid plugin entry command".to_string())?;
    let os_key = if cfg!(target_os = "windows") {
        "windows"
    } else if cfg!(target_os = "macos") {
        "macos"
    } else {
        "linux"
    };
    if let Some(os_arr) = entry
        .get("os")
        .and_then(|o| o.get(os_key))
        .and_then(|c| c.as_array())
    {
        let os_cmd: Vec<String> = os_arr
            .iter()
            .filter_map(|v| v.as_str().map(String::from))
            .collect();
        if !os_cmd.is_empty() {
            return Ok(os_cmd);
        }
    }
    let arr = entry
        .get("command")
        .and_then(|c| c.as_array())
        .ok_or_else(|| "Invalid plugin entry command".to_string())?;
    Ok(arr
        .iter()
        .filter_map(|v| v.as_str().map(String::from))
        .collect())
}

pub(super) const PLUGIN_ENV_ALLOWLIST: &[&str] = &[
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

pub(super) fn resolve_downloads_dir(data_dir: &Path) -> PathBuf {
    dirs::download_dir()
        .or_else(|| dirs::home_dir().map(|h| h.join("Downloads")))
        .unwrap_or_else(|| data_dir.join("downloads"))
}

pub(super) fn extract_and_normalize_plugin_scopes(
    plugin_id: &str,
    plugin: &Value,
) -> Result<Vec<String>, String> {
    let raw_permissions = plugin
        .get("manifest")
        .and_then(|m| m.get("permissions"))
        .filter(|v| !v.is_null())
        .or_else(|| plugin.get("permissions").filter(|v| !v.is_null()));

    let Some(perms_val) = raw_permissions else {
        return Ok(Vec::new());
    };

    let raw_scopes: Vec<String> = match perms_val {
        Value::Array(items) => items
            .iter()
            .map(|item| {
                item.as_str().map(str::to_string).ok_or_else(|| {
                    format!("Plugin '{plugin_id}' declares non-string permission scope")
                })
            })
            .collect::<Result<Vec<_>, _>>()?
            .into_iter()
            .filter(|item| {
                !item.starts_with("sharedCredential:")
                    && !item.starts_with("shared_credential:")
                    && !item.starts_with("sharedCredentials:")
                    && !item.starts_with("shared:")
            })
            .collect(),
        Value::Object(obj) => match obj.get("scopes") {
            None | Some(Value::Null) => Vec::new(),
            Some(Value::Array(items)) => items
                .iter()
                .map(|item| {
                    item.as_str().map(str::to_string).ok_or_else(|| {
                        format!("Plugin '{plugin_id}' declares non-string permission scope")
                    })
                })
                .collect::<Result<Vec<_>, _>>()?,
            Some(_) => {
                return Err(format!(
                    "Plugin '{plugin_id}' permissions.scopes must be an array"
                ));
            }
        },
        _ => {
            return Err(format!(
                "Plugin '{plugin_id}' permissions must be an array or object"
            ));
        }
    };

    vesta_plugins::manifest::normalize_plugin_scopes(plugin_id, &raw_scopes)
}

async fn send_plugin_shutdown<
    W: tokio::io::AsyncWrite + Unpin,
    R: tokio::io::AsyncBufRead + Unpin,
>(
    stdin: &mut W,
    reader: &mut R,
) {
    use tokio::io::AsyncWriteExt;
    let shutdown_req = json!({
        "jsonrpc": "2.0",
        "id": 3,
        "method": "shutdown",
        "params": {}
    });
    if let Ok(shutdown_json) = serde_json::to_string(&shutdown_req) {
        let shutdown_line = shutdown_json + "\n";
        if stdin.write_all(shutdown_line.as_bytes()).await.is_ok() && stdin.flush().await.is_ok() {
            let _ = tokio::time::timeout(std::time::Duration::from_millis(400), async {
                while let Ok(Some(line)) =
                    read_bounded_rpc_line(reader, MAX_PLUGIN_RPC_LINE_BYTES).await
                {
                    if let Ok(val) = serde_json::from_str::<Value>(line.trim())
                        && val.get("id").and_then(|v| v.as_u64()) == Some(3)
                        && val.get("method").is_none()
                    {
                        break;
                    }
                }
            })
            .await;
        }
    }
}

pub(super) fn validate_plugin_id(id: &str) -> Result<(), String> {
    if id.is_empty()
        || id.len() > 128
        || !id
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
    {
        return Err(format!("Invalid plugin_id '{id}'"));
    }
    Ok(())
}

pub(super) async fn run_plugin_rpc_session(
    child: &mut tokio::process::Child,
    req: &PluginCallRequest,
    plugin: &Value,
    data_dir: &Path,
    scopes: &[String],
    downloads_dir: Option<&Path>,
) -> Result<Value, String> {
    use tokio::io::{AsyncWriteExt, BufReader};

    let mut stdin = child.stdin.take().ok_or("Failed to capture stdin")?;
    let stdout = child.stdout.take().ok_or("Failed to capture stdout")?;
    let mut reader = BufReader::new(stdout);

    let mut permissions_obj = serde_json::Map::new();
    permissions_obj.insert(
        "scopes".to_string(),
        Value::Array(scopes.iter().cloned().map(Value::String).collect()),
    );
    if let Some(dl_dir) = downloads_dir {
        permissions_obj.insert(
            "downloadsDir".to_string(),
            Value::String(dl_dir.to_string_lossy().into_owned()),
        );
    }

    let init_req = json!({
        "jsonrpc": "2.0",
        "id": 1,
        "method": "initialize",
        "params": {
            "apiVersion": 1,
            "dataDir": data_dir.to_string_lossy(),
            "locale": "en",
            "expertMode": req.expert_mode.unwrap_or(false),
            "settings": plugin.get("settings").cloned().unwrap_or(json!({})),
            "permissions": Value::Object(permissions_obj),
        }
    });
    let init_line = serde_json::to_string(&init_req).map_err(|e| e.to_string())? + "\n";
    stdin
        .write_all(init_line.as_bytes())
        .await
        .map_err(|e| e.to_string())?;
    stdin.flush().await.map_err(|e| e.to_string())?;
    let init_val = tokio::time::timeout(std::time::Duration::from_secs(10), async {
        loop {
            let line = read_bounded_rpc_line(&mut reader, MAX_PLUGIN_RPC_LINE_BYTES)
                .await?
                .ok_or_else(|| "Plugin process closed stdout during initialize".to_string())?;
            let trimmed = line.trim();
            if trimmed.is_empty() {
                continue;
            }
            let Ok(val) = serde_json::from_str::<Value>(trimmed) else {
                continue;
            };
            if val.get("id").and_then(|v| v.as_u64()) == Some(1) && val.get("method").is_none() {
                break Ok::<Value, String>(val);
            }
        }
    })
    .await
    .map_err(|_| "Plugin initialize timed out after 10s".to_string())??;

    if let Some(err) = init_val.get("error").filter(|e| !e.is_null()) {
        send_plugin_shutdown(&mut stdin, &mut reader).await;
        return Err(format!("Plugin initialize RPC error: {err}"));
    }

    let method = if req.widget_id.is_some() {
        "event"
    } else {
        "render"
    };

    let screen_name = req.screen.as_deref().unwrap_or("main").to_string();
    let snapshot_values = req.values.clone().unwrap_or(json!({}));

    let params = if method == "render" {
        json!({
            "screen": screen_name,
            "params": snapshot_values,
            "locale": "en",
            "expertMode": req.expert_mode.unwrap_or(false)
        })
    } else {
        json!({
            "screen": screen_name,
            "widgetId": req.widget_id.as_deref().unwrap_or(""),
            "type": req.event_type.as_deref().unwrap_or("click"),
            "values": snapshot_values,
            "locale": "en",
            "expertMode": req.expert_mode.unwrap_or(false)
        })
    };

    let call_req = json!({
        "jsonrpc": "2.0",
        "id": 2,
        "method": method,
        "params": params
    });

    let call_line = serde_json::to_string(&call_req).map_err(|e| e.to_string())? + "\n";
    stdin
        .write_all(call_line.as_bytes())
        .await
        .map_err(|e| e.to_string())?;
    stdin.flush().await.map_err(|e| e.to_string())?;

    let response_line = tokio::time::timeout(std::time::Duration::from_secs(30), async {
        loop {
            let line = read_bounded_rpc_line(&mut reader, MAX_PLUGIN_RPC_LINE_BYTES)
                .await?
                .ok_or_else(|| "Plugin process closed stdout".to_string())?;
            if let Ok(val) = serde_json::from_str::<Value>(&line) {
                if let Some(req_method) = val.get("method").and_then(|v| v.as_str())
                    && let Some(req_id) = val.get("id")
                    && !req_id.is_null()
                {
                    let reply = if req_method == "ui.getValues" {
                        let req_screen = val
                            .get("params")
                            .and_then(|p| p.get("screen"))
                            .and_then(|s| s.as_str())
                            .unwrap_or("main");
                        let vals = if req_screen == screen_name {
                            snapshot_values.clone()
                        } else {
                            json!({})
                        };
                        json!({
                            "jsonrpc": "2.0",
                            "id": req_id,
                            "result": { "values": vals }
                        })
                    } else {
                        json!({
                            "jsonrpc": "2.0",
                            "id": req_id,
                            "error": {
                                "code": -32601,
                                "message": format!("Unsupported host RPC method: {req_method}")
                            }
                        })
                    };
                    let reply_line =
                        serde_json::to_string(&reply).map_err(|e| e.to_string())? + "\n";
                    stdin
                        .write_all(reply_line.as_bytes())
                        .await
                        .map_err(|e| e.to_string())?;
                    stdin.flush().await.map_err(|e| e.to_string())?;
                    continue;
                }
                if val.get("id").and_then(|v| v.as_u64()) == Some(2) && val.get("method").is_none()
                {
                    break Ok::<String, String>(line);
                }
            }
        }
    })
    .await
    .map_err(|_| "Plugin RPC call timed out after 30s".to_string())??;
    let resp: Value = serde_json::from_str(&response_line).map_err(|e| e.to_string())?;

    if let Some(err) = resp.get("error").filter(|e| !e.is_null()) {
        send_plugin_shutdown(&mut stdin, &mut reader).await;
        return Err(format!("Plugin RPC error: {err}"));
    }

    send_plugin_shutdown(&mut stdin, &mut reader).await;
    Ok(resp.get("result").cloned().unwrap_or(json!({})))
}
