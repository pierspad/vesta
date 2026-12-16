//! Native workflow extensions. Plugins receive only opt-in target sentences.
use super::{
    PluginManager,
    runtime::{MAX_PLUGIN_RPC_LINE_BYTES, PluginRuntimeManager},
};
use serde::Deserialize;
use std::{collections::HashSet, time::Duration};
use tauri::AppHandle;
use vesta_flashcards::MatchedLine;

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct FilterRequest {
    plugin_id: String,
    id: String,
    values: serde_json::Value,
    locale: String,
}

#[derive(Deserialize)]
struct Decision {
    id: usize,
    include: bool,
}

fn decisions(value: serde_json::Value, page: &[usize]) -> Result<Vec<Decision>, String> {
    #[derive(Deserialize)]
    struct Response {
        results: Vec<Decision>,
    }
    let response: Response =
        serde_json::from_value(value).map_err(|e| format!("Invalid filter response: {e}"))?;
    let mut required: HashSet<_> = page.iter().copied().collect();
    if response.results.len() != page.len()
        || response.results.iter().any(|d| !required.remove(&d.id))
    {
        return Err("Expected one decision for every supplied sentence".into());
    }
    Ok(response.results)
}

impl PluginManager {
    pub async fn filter_lines(
        &self,
        app: Option<AppHandle>,
        mut lines: Vec<MatchedLine>,
        filters: Vec<FilterRequest>,
        language: Option<String>,
    ) -> Result<Vec<MatchedLine>, String> {
        for filter in filters {
            let FilterRequest {
                plugin_id,
                id,
                values,
                locale,
            } = filter;
            let (manifest, settings) = {
                let registry = self.registry.lock().await;
                let installed = registry
                    .get(&plugin_id)
                    .ok_or_else(|| format!("Missing plugin '{plugin_id}'"))?;
                let manifest = &installed.manifest;
                manifest.validate()?;
                if !installed.enabled
                    || !manifest
                        .extensions
                        .iter()
                        .any(|ext| ext.id == id && ext.kind == "flashcards.filter")
                    || !values.is_object()
                {
                    return Err(format!("Unavailable filter '{plugin_id}/{id}'"));
                }
                (manifest.clone(), installed.settings.clone())
            };
            let active: Vec<_> = lines
                .iter()
                .enumerate()
                .filter_map(|(i, line)| line.active.then_some(i))
                .collect();
            if active.is_empty() {
                break;
            }
            let process = self
                .runtime
                .ensure_running(
                    &manifest,
                    &self.plugins_dir().join(&plugin_id),
                    app.clone().map(super::runtime::host),
                    &locale,
                    &settings,
                    true,
                )
                .await?;
            for page in active.chunks(256) {
                let sentences: Vec<_> = page
                    .iter()
                    .map(|&i| serde_json::json!({"id":i,"text":lines[i].subs1.text}))
                    .collect();
                let params = serde_json::json!({
                    "id": id, "language": language, "sentences": sentences,
                    "values": values, "locale": locale, "expertMode": true
                });
                if serde_json::to_vec(&params)
                    .map_err(|e| e.to_string())?
                    .len()
                    > MAX_PLUGIN_RPC_LINE_BYTES - 256
                {
                    return Err(format!("Filter '{plugin_id}/{id}' request too large"));
                }
                let response = PluginRuntimeManager::send_raw_request(
                    &process,
                    "flashcards.filter",
                    params,
                    Duration::from_secs(30),
                )
                .await
                .and_then(|value| decisions(value, page))
                .map_err(|e| format!("Filter '{plugin_id}/{id}': {e}"))?;
                for decision in response {
                    if !decision.include {
                        lines[decision.id].active = false;
                        lines[decision.id].excluded_by = Some(vesta_flashcards::Exclusion::Plugin(
                            format!("{plugin_id}/{id}"),
                        ));
                    }
                }
            }
        }
        Ok(lines)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn filter_decisions_are_complete_unique_and_scoped_to_active_rows() {
        let one = json!({"id":1,"include":false});
        let two = json!({"id":2,"include":true});
        assert!(decisions(json!({"results":[two,one]}), &[1, 2]).is_ok());
        for rows in [
            json!([one]),
            json!([one, one]),
            json!([one,{"id":3,"include":false}]),
            json!([one,{"id":2,"include":1}]),
        ] {
            assert!(decisions(json!({"results":rows}), &[1, 2]).is_err());
        }
    }

    #[test]
    fn filter_registration_requires_permission_and_unique_screen_ids() {
        let sample = include_str!(
            "../../../../../docs/plugin-sdk/examples/sentence-filter/vesta-plugin.json"
        );
        let mut manifest: crate::plugins::manifest::PluginManifest =
            serde_json::from_str(sample).unwrap();
        manifest.validate().unwrap();
        manifest.permissions.scopes.clear();
        assert!(manifest.validate().is_err());
        manifest.extensions[0].kind = "synchronize.panel".into();
        manifest.validate().unwrap();
        manifest.extensions.push(manifest.extensions[0].clone());
        assert!(manifest.validate().is_err());
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn python_sdk_filter_runs_across_pages_without_reviving_inactive_rows() {
        let temp = tempfile::tempdir().unwrap();
        let manager = PluginManager::new(temp.path().to_owned());
        let target = manager.plugins_dir().join("sentence-filter");
        std::fs::create_dir_all(&target).unwrap();
        let sdk = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../docs/plugin-sdk");
        let fixture = sdk.join("examples/sentence-filter");
        std::fs::copy(sdk.join("vesta_plugin.py"), target.join("vesta_plugin.py")).unwrap();
        std::fs::copy(fixture.join("main.py"), target.join("main.py")).unwrap();
        let manifest: serde_json::Value =
            serde_json::from_slice(&std::fs::read(fixture.join("vesta-plugin.json")).unwrap())
                .unwrap();
        let installed = serde_json::from_value(json!({
            "manifest": manifest, "name": "Sentence filter", "id": "sentence-filter",
            "version": "1.0.0", "enabled": true, "sourceUrl": "local", "installedAt": "now"
        }))
        .unwrap();
        manager.registry.lock().await.add_or_update(installed);
        let source = temp.path().join("input.srt");
        std::fs::write(
            &source,
            (0..260)
                .map(|i| {
                    format!(
                        "{}\n00:00:00,000 --> 00:00:01,000\n{} {i}\n\n",
                        i + 1,
                        if i % 2 == 0 { "Train" } else { "Desk" }
                    )
                })
                .collect::<String>(),
        )
        .unwrap();
        let mut lines = vesta_flashcards::build_matched_lines(&vesta_flashcards::FlashcardConfig {
            target_subs_path: source.to_string_lossy().into(),
            ..Default::default()
        })
        .unwrap();
        lines[0].active = false;
        let requests = || {
            serde_json::from_value(json!([{"pluginId":"sentence-filter","id":"contains","locale":"en","values":{"term":"train"}}])).unwrap()
        };
        let result = manager
            .filter_lines(None, lines, requests(), Some("en".into()))
            .await
            .unwrap();
        assert_eq!(result.len(), 260);
        for (i, line) in result.iter().enumerate() {
            assert_eq!(line.active, i != 0 && i % 2 == 0);
        }
        let config = vesta_flashcards::FlashcardConfig {
            target_subs_path: source.to_string_lossy().into(),
            output_dir: temp.path().to_string_lossy().into(),
            deck_name: "Filtered".into(),
            export_format: Some("tsv".into()),
            generate_audio: false,
            generate_video_clips: false,
            generate_snapshots: false,
            ..Default::default()
        };
        let exported = vesta_flashcards::generate_with_filter(
            config,
            Default::default(),
            Default::default(),
            &|_| {},
            |lines| manager.filter_lines(None, lines, requests(), Some("en".into())),
        )
        .await
        .unwrap();
        assert_eq!(exported.cards_generated, 130);
        let text = std::fs::read_to_string(exported.tsv_path.unwrap()).unwrap();
        assert!(text.contains("Train 258"));
        assert!(!text.contains("Desk"));
        manager.runtime.stop_plugin("sentence-filter").await;
        manager
            .registry
            .lock()
            .await
            .set_enabled("sentence-filter", false)
            .unwrap();
        assert!(
            manager
                .filter_lines(None, result, requests(), None)
                .await
                .is_err()
        );
    }
}
