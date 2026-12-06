use crate::media_stream::MediaAllowlist;
use crate::plugins::registry::InstalledPlugin;
use crate::plugins::{
    PluginEventPayload, PluginInspectResult, PluginManager, allowlist_plugin_media_paths,
};
use std::collections::HashMap;
use std::sync::Arc;
use tauri::{AppHandle, Manager, State};

pub type AppPluginState = Arc<PluginManager>;

#[tauri::command]
pub async fn plugin_inspect(
    state: State<'_, AppPluginState>,
    url: String,
    git_ref: Option<String>,
) -> Result<PluginInspectResult, String> {
    state.inspect(&url, git_ref.as_deref()).await
}

#[tauri::command]
pub async fn plugin_install(
    state: State<'_, AppPluginState>,
    url: String,
    git_ref: Option<String>,
) -> Result<InstalledPlugin, String> {
    state.install(&url, git_ref.as_deref()).await
}

#[tauri::command]
pub async fn plugin_list(state: State<'_, AppPluginState>) -> Result<Vec<InstalledPlugin>, String> {
    Ok(state.list().await)
}

#[tauri::command]
pub async fn plugin_enable(state: State<'_, AppPluginState>, id: String) -> Result<(), String> {
    state.enable(&id).await
}

#[tauri::command]
pub async fn plugin_disable(state: State<'_, AppPluginState>, id: String) -> Result<(), String> {
    state.disable(&id).await
}

#[tauri::command]
pub async fn plugin_uninstall(state: State<'_, AppPluginState>, id: String) -> Result<(), String> {
    state.uninstall(&id).await
}

#[tauri::command]
pub async fn plugin_update(
    state: State<'_, AppPluginState>,
    id: String,
    release_tag: Option<String>,
) -> Result<InstalledPlugin, String> {
    state.update(&id, release_tag.as_deref()).await
}

#[tauri::command]
pub async fn plugin_get_settings(
    state: State<'_, AppPluginState>,
    id: String,
) -> Result<HashMap<String, serde_json::Value>, String> {
    state.get_settings(&id).await
}

#[tauri::command]
pub async fn plugin_save_settings(
    state: State<'_, AppPluginState>,
    id: String,
    settings: HashMap<String, serde_json::Value>,
) -> Result<(), String> {
    state.save_settings(&id, settings).await
}

#[tauri::command]
pub async fn plugin_render(
    app: AppHandle,
    state: State<'_, AppPluginState>,
    plugin_id: String,
    screen: Option<String>,
    params: Option<serde_json::Value>,
    locale: Option<String>,
    expert_mode: Option<bool>,
) -> Result<serde_json::Value, String> {
    let screen_name = screen.unwrap_or_else(|| "main".to_string());
    let params_val = params.unwrap_or(serde_json::Value::Null);
    let loc = locale.unwrap_or_else(|| "en".to_string());
    let is_expert = expert_mode.unwrap_or(false);
    let mut res = state
        .render(
            Some(app.clone()),
            &plugin_id,
            &screen_name,
            params_val,
            &loc,
            is_expert,
        )
        .await?;
    if let Some(allowlist) = app.try_state::<MediaAllowlist>()
        && let Some((data_dir, downloads_dir)) = state.allowed_media_roots(&plugin_id).await
    {
        allowlist_plugin_media_paths(&mut res, &allowlist, &data_dir, downloads_dir.as_deref());
    }
    Ok(res)
}

#[tauri::command]
pub async fn plugin_dispatch_event(
    app: AppHandle,
    state: State<'_, AppPluginState>,
    plugin_id: String,
    event: PluginEventPayload,
    locale: Option<String>,
    expert_mode: Option<bool>,
) -> Result<serde_json::Value, String> {
    let loc = locale.unwrap_or_else(|| "en".to_string());
    let is_expert = expert_mode.or(event.expert_mode).unwrap_or(false);
    let mut res = state
        .dispatch_event(Some(app.clone()), &plugin_id, &event, &loc, is_expert)
        .await?;
    if let Some(allowlist) = app.try_state::<MediaAllowlist>()
        && let Some((data_dir, downloads_dir)) = state.allowed_media_roots(&plugin_id).await
    {
        allowlist_plugin_media_paths(&mut res, &allowlist, &data_dir, downloads_dir.as_deref());
    }
    Ok(res)
}
