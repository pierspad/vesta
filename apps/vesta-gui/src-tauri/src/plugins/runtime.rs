//! Desktop event adapter for the headless plugin runtime.
use std::{path::Path, sync::Arc};
use tauri::{AppHandle, Emitter};
pub use vesta_plugins::MAX_PLUGIN_RPC_LINE_BYTES;
use vesta_plugins::runtime::PluginHost;
pub use vesta_plugins::runtime::{PluginRuntimeManager, resolve_downloads_dir};

struct DesktopHost(AppHandle);
pub fn host(app: AppHandle) -> Arc<dyn PluginHost> {
    Arc::new(DesktopHost(app))
}
impl PluginHost for DesktopHost {
    /// Handles notifications received from the plugin child process.
    fn notify(
        &self,
        plugin_id: &str,
        method: &str,
        params: serde_json::Value,
        data_dir: &Path,
        downloads_dir: Option<&Path>,
    ) {
        let app = &self.0;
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
                if let Some(allowlist) = app.try_state::<crate::media_stream::MediaAllowlist>() {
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
