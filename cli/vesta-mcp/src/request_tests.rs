use super::*;
#[test]
fn rejects_out_of_scope_files_and_extreme_worker_counts() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().join("read");
    std::fs::create_dir(&root).unwrap();
    let outside = dir.path().join("outside.srt");
    std::fs::write(&outside, b"fixture").unwrap();
    let paths = Paths::new(vec![root.clone()], dir.path().to_path_buf()).unwrap();
    assert!(
        paths
            .input(&root.join("..").join("outside.srt"), true)
            .is_err()
    );

    let target = root.join("input.srt");
    std::fs::write(&target, b"fixture").unwrap();
    for workers in [0, usize::MAX] {
        let request: GenerateRequest = serde_json::from_value(json!({
            "target": target, "deck": "Fixture", "format": "apkg", "workers": workers
        }))
        .unwrap();
        assert_eq!(
            request.config(&paths).unwrap_err(),
            "Workers must be from 1 to 64"
        );
    }
}

#[test]
fn language_fields_accept_their_documented_formats() {
    for language in ["it", "en-US", "Brazilian Portuguese", "português"] {
        assert!(validate_translation_language(language).is_ok());
    }
    for language in ["", "  ", " it ", "it\nignore", "${KEY}"] {
        assert!(validate_translation_language(language).is_err());
    }
    assert!(validate_language("en-US").is_ok());
    assert!(validate_language("auto").is_ok());
    assert!(validate_language("Brazilian Portuguese").is_err());
}

#[test]
fn plugin_command_prefers_os_override_and_falls_back_to_default() {
    let plugin = json!({
        "manifest": {
            "entry": {
                "command": ["python3", "main.py"],
                "os": {
                    "windows": ["python.exe", "main.py"],
                    "linux": ["python3", "-u", "main.py"]
                }
            }
        }
    });
    let resolved = resolve_plugin_command(&plugin).unwrap();
    #[cfg(target_os = "windows")]
    assert_eq!(resolved, vec!["python.exe", "main.py"]);
    #[cfg(target_os = "linux")]
    assert_eq!(resolved, vec!["python3", "-u", "main.py"]);
    #[cfg(target_os = "macos")]
    assert_eq!(resolved, vec!["python3", "main.py"]);

    assert!(default_plugins_dir().ends_with(std::path::Path::new("vesta").join("plugins")));
}

#[tokio::test]
async fn call_plugin_handles_get_values_during_render_and_event() {
    let dir = tempfile::tempdir().unwrap();
    let read_root = dir.path().join("read");
    let output_root = dir.path().join("output");
    let plugins_dir = dir.path().join("plugins");
    let installed_dir = plugins_dir.join("installed").join("test-get-values");
    std::fs::create_dir_all(&read_root).unwrap();
    std::fs::create_dir_all(&output_root).unwrap();
    std::fs::create_dir_all(&installed_dir).unwrap();

    let sdk_src = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .unwrap()
        .parent()
        .unwrap()
        .join("docs/plugin-sdk/vesta_plugin.py");
    std::fs::copy(&sdk_src, installed_dir.join("vesta_plugin.py")).unwrap();

    let main_py = r#"from vesta_plugin import VestaPlugin, Column, Text

plugin = VestaPlugin()

@plugin.on_render("main")
def render_main(params):
    vals = plugin.get_values("main")
    greeting = vals.get("greeting", "default")
    return Column([Text(f"rendered:{greeting}")])

@plugin.on_event("btn_go")
def handle_go(screen, widget_id, event_type, values):
    vals = plugin.get_values(screen)
    return Column([Text(f"event:{vals.get('greeting', 'none')}")])

if __name__ == "__main__":
    plugin.run()
"#;
    std::fs::write(installed_dir.join("main.py"), main_py).unwrap();

    let registry = json!({
        "plugins": [{
            "id": "test-get-values",
            "name": "Test Get Values",
            "version": "0.1.0",
            "enabled": true,
            "settings": {},
            "manifest": {
                "id": "test-get-values",
                "name": "Test Get Values",
                "version": "0.1.0",
                "apiVersion": 1,
                "entry": {
                    "command": ["python3", "-u", "main.py"]
                }
            }
        }]
    });
    std::fs::write(
        plugins_dir.join("plugins.json"),
        serde_json::to_string_pretty(&registry).unwrap(),
    )
    .unwrap();

    let paths = Paths::new(vec![read_root], output_root).unwrap();
    let server = VestaMcp::with_plugins_dir(paths, ProviderConfig::default(), Some(plugins_dir));
    let render_res = server
        .call_plugin(Parameters(PluginCallRequest {
            plugin_id: "test-get-values".to_string(),
            screen: Some("main".to_string()),
            widget_id: None,
            event_type: None,
            values: Some(json!({ "greeting": "hello-mcp" })),
            expert_mode: Some(false),
        }))
        .await
        .unwrap()
        .0;
    assert_eq!(
        render_res["root"]["children"][0]["text"],
        json!("rendered:hello-mcp")
    );

    let event_res = server
        .call_plugin(Parameters(PluginCallRequest {
            plugin_id: "test-get-values".to_string(),
            screen: Some("main".to_string()),
            widget_id: Some("btn_go".to_string()),
            event_type: Some("click".to_string()),
            values: Some(json!({ "greeting": "from-event" })),
            expert_mode: Some(true),
        }))
        .await
        .unwrap()
        .0;
    assert_eq!(
        event_res["root"]["children"][0]["text"],
        json!("event:from-event")
    );
}

#[test]
fn python_sdk_preserves_shutdown_received_while_waiting_for_get_values() {
    let dir = tempfile::tempdir().unwrap();
    let sdk_src = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .unwrap()
        .parent()
        .unwrap()
        .join("docs/plugin-sdk/vesta_plugin.py");
    std::fs::copy(&sdk_src, dir.path().join("vesta_plugin.py")).unwrap();

    let script = r#"import io, json, sys
import vesta_plugin

# Simulate stdin where host sends `render` (id=2), then while plugin awaits `ui.getValues` (id=1001),
# host sends `shutdown` (id=3) BEFORE sending the `ui.getValues` response (id=1001).
stdin_lines = [
    json.dumps({"jsonrpc": "2.0", "id": 2, "method": "render", "params": {"screen": "main", "params": {}}}),
    json.dumps({"jsonrpc": "2.0", "id": 3, "method": "shutdown", "params": {}}),
    json.dumps({"jsonrpc": "2.0", "id": 1001, "result": {"values": {"field": "ok"}}}),
]
sys.stdin = io.StringIO("\n".join(stdin_lines) + "\n")
out = io.StringIO()
sys.stdout = out

plugin = vesta_plugin.VestaPlugin()

@plugin.on_render("main")
def render_main(params):
    vals = plugin.get_values("main")
    return vesta_plugin.Text(vals.get("field", "missing"))

plugin.run()

responses = [json.loads(line) for line in out.getvalue().splitlines() if line.strip()]
# Expect: 1) ui.getValues request (id=1001), 2) render response (id=2), 3) shutdown response (id=3)
ids = [(r.get("id"), r.get("method"), r.get("result")) for r in responses]
assert any(r.get("id") == 2 and r.get("result", {}).get("root", {}).get("text") == "ok" for r in responses), responses
assert any(r.get("id") == 3 and r.get("result") == {"status": "ok"} for r in responses), responses
"#;
    let status = std::process::Command::new("python3")
        .arg("-c")
        .arg(script)
        .current_dir(dir.path())
        .status()
        .unwrap();
    assert!(status.success());
}

#[tokio::test]
async fn call_plugin_rejects_traversal_and_invalid_ids() {
    let dir = tempfile::tempdir().unwrap();
    let mcp = VestaMcp::with_plugins_dir(
        Paths::new(vec![dir.path().to_path_buf()], dir.path().to_path_buf()).unwrap(),
        ProviderConfig::default(),
        Some(dir.path().to_path_buf()),
    );
    for bad_id in ["../evil", "nested/id", "", "bad id", "-leading-ok-no"] {
        if bad_id.starts_with('-') {
            assert!(validate_plugin_id(bad_id).is_ok());
            continue;
        }
        let Err(err) = mcp
            .call_plugin(Parameters(PluginCallRequest {
                plugin_id: bad_id.to_string(),
                screen: None,
                widget_id: None,
                event_type: None,
                values: None,
                expert_mode: None,
            }))
            .await
        else {
            panic!("expected invalid plugin_id error for {bad_id:?}");
        };
        assert!(err.contains("Invalid plugin_id"), "id={bad_id}, err={err}");
    }
}

#[test]
fn input_deck_allows_read_and_output_roots_and_checks_extensions() {
    let dir = tempfile::tempdir().unwrap();
    let read_root = dir.path().join("read");
    let output_root = dir.path().join("output");
    let outside_root = dir.path().join("outside");
    std::fs::create_dir_all(&read_root).unwrap();
    std::fs::create_dir_all(&output_root).unwrap();
    std::fs::create_dir_all(&outside_root).unwrap();

    let read_apkg = read_root.join("ep1.apkg");
    let output_apkg = output_root.join("ep2.APKG");
    let output_tsv = output_root.join("deck.tsv");
    let outside_apkg = outside_root.join("secret.apkg");
    for path in [&read_apkg, &output_apkg, &output_tsv, &outside_apkg] {
        std::fs::write(path, b"fixture").unwrap();
    }

    let paths = Paths::new(vec![read_root], output_root).unwrap();
    assert!(paths.input_deck(&read_apkg, &["apkg"]).is_ok());
    assert!(paths.input_deck(&output_apkg, &["apkg"]).is_ok());
    assert!(paths.input_deck(&output_tsv, &["apkg", "tsv"]).is_ok());
    assert!(paths.input_deck(&output_tsv, &["apkg"]).is_err());
    assert!(paths.input_deck(&outside_apkg, &["apkg"]).is_err());
}

async fn wait_for_job(mcp: &VestaMcp, job_id: &str) -> JobSnapshot {
    for _ in 0..500 {
        let snap = mcp.jobs.get(job_id).unwrap();
        if !matches!(snap.status, Status::Running | Status::Cancelling) {
            return snap;
        }
        tokio::time::sleep(std::time::Duration::from_millis(10)).await;
    }
    panic!("Timed out waiting for job {job_id}");
}

#[test]
fn tool_router_exposes_all_24_tools_and_instructions() {
    let dir = tempfile::tempdir().unwrap();
    let paths = Paths::new(vec![dir.path().to_path_buf()], dir.path().to_path_buf()).unwrap();
    let mcp = VestaMcp::new(paths);
    let tools = mcp.tool_router.list_all();
    assert_eq!(tools.len(), 24);
    for expected in [
        "get_configuration",
        "inspect_subtitles",
        "preview_flashcards",
        "generate_flashcards",
        "batch_generate_flashcards",
        "translate_subtitles",
        "transcribe_media",
        "list_embedded_subtitles",
        "ocr_subtitles",
        "preview_video_frame",
        "extract_embedded_subtitle",
        "sync_subtitles",
        "autosync_subtitles",
        "refine_flashcards",
        "inspect_deck",
        "edit_deck_cards",
        "ankiconnect",
        "manage_local_models",
        "export_dueling_subtitles",
        "merge_apkg",
        "get_job",
        "cancel_job",
        "list_plugins",
        "call_plugin",
    ] {
        assert!(
            tools.iter().any(|tool| tool.name == expected),
            "missing expected tool {expected}"
        );
    }
    assert!(mcp.get_info().instructions.unwrap().contains("24 tools"));
}

#[test]
fn request_structs_reject_unknown_fields() {
    assert!(
        serde_json::from_value::<PreviewRequest>(json!({
            "target": "a.srt", "unexpected": true
        }))
        .is_err()
    );
    assert!(
        serde_json::from_value::<GenerateRequest>(json!({
            "target": "a.srt", "deck": "D", "format": "tsv", "unexpected": true
        }))
        .is_err()
    );
    assert!(
        serde_json::from_value::<ExportDuelingRequest>(json!({
            "target": "a.srt", "native": "b.srt", "format": "srt", "unexpected": true
        }))
        .is_err()
    );
    assert!(
        serde_json::from_value::<BatchGenerateRequest>(json!({
            "episodes": [{"target": "a.srt"}], "format": "tsv", "unexpected": true
        }))
        .is_err()
    );
    assert!(
        serde_json::from_value::<SubtitleFilterOptions>(json!({
            "unexpected": true
        }))
        .is_err()
    );
    assert!(
        serde_json::from_value::<PreviewVideoFrameRequest>(json!({
            "input": "a.mp4", "unexpected": true
        }))
        .is_err()
    );
    assert!(
        serde_json::from_value::<InspectDeckRequest>(json!({
            "input": "a.tsv", "unexpected": true
        }))
        .is_err()
    );
    assert!(
        serde_json::from_value::<EditDeckCardsRequest>(json!({
            "input": "a.tsv", "updates": [{"id": "0", "notes": "x"}], "unexpected": true
        }))
        .is_err()
    );
    assert!(
        serde_json::from_value::<AnkiConnectRequest>(json!({
            "action": "ping", "unexpected": true
        }))
        .is_err()
    );
    assert!(
        serde_json::from_value::<ManageLocalModelsRequest>(json!({
            "action": "list", "unexpected": true
        }))
        .is_err()
    );
}

#[tokio::test]
async fn subtitle_filters_apply_to_preview_generate_and_dueling() {
    let dir = tempfile::tempdir().unwrap();
    let read_root = dir.path().join("read");
    let output_root = dir.path().join("output");
    std::fs::create_dir_all(&read_root).unwrap();
    std::fs::create_dir_all(&output_root).unwrap();
    let target = read_root.join("target.srt");
    let native = read_root.join("native.srt");
    std::fs::write(
        &target,
        "1\n00:00:01,000 --> 00:00:02,000\nEnglish skip\n\n\
             2\n00:00:03,000 --> 00:00:04,500\n日本語です\n\n\
             3\n00:00:05,000 --> 00:00:06,500\n日本語です\n\n\
             4\n00:00:08,000 --> 00:00:09,000\n東京...\n\n\
             5\n00:00:09,200 --> 00:00:10,200\n行こう\n",
    )
    .unwrap();
    std::fs::write(
        &native,
        "1\n00:00:03,100 --> 00:00:04,400\nJapanese line\n\n\
             2\n00:00:05,100 --> 00:00:06,400\nJapanese line\n",
    )
    .unwrap();

    let paths = Paths::new(vec![read_root], output_root).unwrap();
    let mcp = VestaMcp::new(paths.clone());

    let preview: PreviewRequest = serde_json::from_value(json!({
        "target": target,
        "native": native,
        "only_cjk": true,
        "remove_duplicates": true,
        "remove_no_match": true
    }))
    .unwrap();
    let preview_res = mcp.preview_flashcards(Parameters(preview)).await.unwrap().0;
    assert_eq!(preview_res["active"], 1);
    let first_active = preview_res["rows"]
        .as_array()
        .unwrap()
        .iter()
        .find(|r| r["active"] == true)
        .unwrap();
    assert_eq!(first_active["subs1_text"], "日本語です");

    // Sentence combining + span + shifts
    let combined: PreviewRequest = serde_json::from_value(json!({
        "target": target,
        "combine_sentences": true,
        "continuation_chars": ".",
        "span_start_ms": 7500,
        "span_end_ms": 11000,
        "time_shift_target_ms": 500
    }))
    .unwrap();
    let combined_res = mcp
        .preview_flashcards(Parameters(combined))
        .await
        .unwrap()
        .0;
    assert_eq!(combined_res["active"], 1);
    let active_rows: Vec<_> = combined_res["rows"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|r| r["active"] == true)
        .collect();
    assert_eq!(active_rows.len(), 1);
    assert_eq!(active_rows[0]["subs1_text"], "東京... 行こう");
    assert_eq!(active_rows[0]["start_ms"], 8500);

    // Export dueling respects filter options
    let dueling: ExportDuelingRequest = serde_json::from_value(json!({
        "target": target,
        "native": native,
        "format": "srt",
        "only_cjk": true,
        "remove_duplicates": true,
        "remove_no_match": true,
        "time_shift_native_ms": 100
    }))
    .unwrap();
    let dueling_res = mcp
        .export_dueling_subtitles(Parameters(dueling))
        .await
        .unwrap()
        .0;
    assert_eq!(dueling_res["line_count"], 1);

    // Validation errors on SubtitleFilterOptions
    for bad in [
        json!({"target": target, "min_chars": 10, "max_chars": 5}),
        json!({"target": target, "min_duration_ms": -1}),
        json!({"target": target, "min_duration_ms": 2000, "max_duration_ms": 1000}),
        json!({"target": target, "span_start_ms": 5000, "span_end_ms": 1000}),
        json!({"target": target, "time_shift_target_ms": 100_000_000}),
    ] {
        let req: PreviewRequest = serde_json::from_value(bad).unwrap();
        assert!(mcp.preview_flashcards(Parameters(req)).await.is_err());
    }
}

#[test]
fn fc07_and_fc08_options_map_and_validate_on_flashcard_config() {
    let dir = tempfile::tempdir().unwrap();
    let read_root = dir.path().join("read");
    let output_root = dir.path().join("output");
    std::fs::create_dir_all(&read_root).unwrap();
    std::fs::create_dir_all(&output_root).unwrap();
    let target = read_root.join("input.srt");
    let video = read_root.join("video.mp4");
    std::fs::write(&target, b"1\n00:00:01,000 --> 00:00:02,000\nHi\n").unwrap();
    std::fs::write(&video, b"mp4").unwrap();
    let paths = Paths::new(vec![read_root], output_root).unwrap();

    // Defaults preserve dictionary_lookup=true and auto/embed_card_font=false
    let defaults: GenerateRequest = serde_json::from_value(json!({
        "target": target, "deck": "Defaults", "format": "apkg"
    }))
    .unwrap();
    let cfg = defaults.config(&paths).unwrap();
    assert!(cfg.dictionary_lookup);
    assert!(!cfg.auto_card_font);
    assert!(!cfg.embed_card_font);
    assert_eq!(cfg.audio_format, vesta_flashcards::AudioFormat::Mp3);
    assert_eq!(cfg.snapshot_format, vesta_flashcards::SnapshotFormat::Webp);

    // Explicit FC-07 & FC-08 options map cleanly
    let full: GenerateRequest = serde_json::from_value(json!({
        "target": target,
        "video": video,
        "deck": "Full",
        "format": "apkg",
        "include_audio": true,
        "include_snapshots": true,
        "include_video": true,
        "target_language": "ja",
        "dictionary_lookup": false,
        "auto_card_font": true,
        "embed_card_font": true,
        "audio_format": "opus",
        "audio_bitrate": 64,
        "audio_track": 1,
        "normalize_audio": false,
        "pad_audio_start_ms": 150,
        "pad_audio_end_ms": 250,
        "audio_gain": 6,
        "snapshot_format": "avif",
        "snapshot_width": 640,
        "snapshot_height": 360,
        "snapshot_quality": 90,
        "crop_bottom": 40,
        "video_codec": "mpeg4",
        "video_bitrate": 1500,
        "video_hw_accel": "off",
        "pad_video_start_ms": -50,
        "pad_video_end_ms": 200,
        "min_chars": 2,
        "only_cjk": true
    }))
    .unwrap();
    let cfg = full.config(&paths).unwrap();
    assert_eq!(cfg.target_language.as_deref(), Some("ja"));
    assert!(!cfg.dictionary_lookup);
    assert!(cfg.auto_card_font);
    assert!(cfg.embed_card_font);
    assert_eq!(cfg.audio_format, vesta_flashcards::AudioFormat::Opus);
    assert_eq!(cfg.audio_bitrate, 64);
    assert_eq!(cfg.audio_track_index, Some(1));
    assert!(!cfg.normalize_audio);
    assert_eq!(cfg.audio_pad_start_ms, 150);
    assert_eq!(cfg.audio_pad_end_ms, 250);
    assert!(cfg.audio_boost);
    assert_eq!(cfg.audio_gain_db, 6);
    assert_eq!(cfg.snapshot_format, vesta_flashcards::SnapshotFormat::Avif);
    assert_eq!(cfg.snapshot_width, 640);
    assert_eq!(cfg.snapshot_height, 360);
    assert_eq!(cfg.snapshot_quality, 90);
    assert_eq!(cfg.crop_bottom, 40);
    assert_eq!(cfg.video_codec, "mpeg4");
    assert_eq!(cfg.video_bitrate, 1500);
    assert_eq!(cfg.video_hw_accel, "off");
    assert_eq!(cfg.video_pad_start_ms, -50);
    assert_eq!(cfg.video_pad_end_ms, 200);
    assert_eq!(cfg.filters.min_chars, Some(2));
    assert!(cfg.filters.only_cjk);
    assert!(cfg.output_fields.include_audio);
    assert!(cfg.output_fields.include_snapshot);
    assert!(cfg.output_fields.include_video);

    // Out-of-range validations fail cleanly
    for bad in [
        json!({"target": target, "deck": "B", "format": "tsv", "audio_bitrate": 8}),
        json!({"target": target, "deck": "B", "format": "tsv", "audio_gain": 50}),
        json!({"target": target, "deck": "B", "format": "tsv", "snapshot_quality": 101}),
        json!({"target": target, "deck": "B", "format": "tsv", "snapshot_width": 8}),
        json!({"target": target, "deck": "B", "format": "tsv", "video_bitrate": 10}),
        json!({"target": target, "deck": "B", "format": "tsv", "pad_video_start_ms": 99_999}),
        json!({"target": target, "deck": "B", "format": "tsv", "target_language": "<script>"}),
    ] {
        let req: GenerateRequest = serde_json::from_value(bad).unwrap();
        assert!(req.config(&paths).is_err());
    }
}

#[tokio::test]
async fn batch_generate_flashcards_validates_and_merges_apkgs() {
    let dir = tempfile::tempdir().unwrap();
    let read_root = dir.path().join("read");
    let output_root = dir.path().join("output");
    let outside = dir.path().join("outside");
    std::fs::create_dir_all(&read_root).unwrap();
    std::fs::create_dir_all(&output_root).unwrap();
    std::fs::create_dir_all(&outside).unwrap();

    let ep1 = read_root.join("ep1.srt");
    let ep2 = read_root.join("ep2.srt");
    let bad_srt = outside.join("secret.srt");
    std::fs::write(&ep1, "1\n00:00:01,000 --> 00:00:02,000\nOne\n").unwrap();
    std::fs::write(&ep2, "1\n00:00:01,000 --> 00:00:02,000\nTwo\n").unwrap();
    std::fs::write(&bad_srt, "1\n00:00:01,000 --> 00:00:02,000\nSecret\n").unwrap();

    let paths = Paths::new(vec![read_root], output_root.clone()).unwrap();
    let mcp = VestaMcp::new(paths);

    // Rejects empty batch, >64 episodes, missing deck, out-of-root path, missing video
    let too_many: Vec<_> = (0..65).map(|_| json!({"target": ep1})).collect();
    for bad in [
        json!({"episodes": [], "deck": "S", "format": "apkg"}),
        json!({"episodes": too_many, "deck": "S", "format": "apkg"}),
        json!({"episodes": [{"target": ep1}], "format": "apkg"}),
        json!({"episodes": [{"target": bad_srt}], "deck": "S", "format": "apkg"}),
        json!({"episodes": [{"target": ep1}], "deck": "S", "format": "apkg", "include_snapshots": true}),
    ] {
        let req: BatchGenerateRequest = serde_json::from_value(bad).unwrap();
        assert!(
            mcp.batch_generate_flashcards(Parameters(req))
                .await
                .is_err()
        );
    }
    assert_eq!(std::fs::read_dir(&output_root).unwrap().count(), 0);

    let batch_req: BatchGenerateRequest = serde_json::from_value(json!({
        "episodes": [
            {"target": ep1, "shift_target_ms": 200},
            {"target": ep2, "deck": "Season1", "episode": 2}
        ],
        "deck": "Season1",
        "format": "apkg",
        "merge_apkg": true,
        "target_language": "ja",
        "auto_card_font": true
    }))
    .unwrap();
    let started = mcp
        .batch_generate_flashcards(Parameters(batch_req))
        .await
        .unwrap()
        .0;
    assert_eq!(started.operation, "batch_flashcards");
    let done = wait_for_job(&mcp, &started.job_id).await;
    assert_eq!(done.status, Status::Succeeded, "{:?}", done.error);
    let res = done.result.unwrap();
    assert_eq!(res["total_episodes"], 2);
    assert_eq!(res["succeeded_episodes"], 2);
    assert_eq!(res["cards_generated"], 2);
    let merged_path = PathBuf::from(res["merged_apkg_path"].as_str().unwrap());
    assert!(merged_path.starts_with(&output_root));
    assert!(merged_path.is_file());
    assert_eq!(
        vesta_refine::load_cards(merged_path.to_str().unwrap())
            .unwrap()
            .len(),
        2
    );
}

#[tokio::test]
async fn inspect_deck_and_edit_deck_cards_roundtrip_without_mutating_input() {
    let dir = tempfile::tempdir().unwrap();
    let read_root = dir.path().join("read");
    let output_root = dir.path().join("output");
    std::fs::create_dir_all(&read_root).unwrap();
    std::fs::create_dir_all(&output_root).unwrap();

    let tsv = read_root.join("deck.tsv");
    let original_tsv = "#columns:Expression\tMeaning\tNotes\n\
                            食べる\tto eat\tinitial note\n\
                            飲む\tto drink\t\n\
                            走る\tto run\tfast\n";
    std::fs::write(&tsv, original_tsv).unwrap();

    let srt = read_root.join("ep.srt");
    std::fs::write(
        &srt,
        "1\n00:00:01,000 --> 00:00:02,000\nAlpha\n\n2\n00:00:03,000 --> 00:00:04,000\nBeta\n",
    )
    .unwrap();

    let paths = Paths::new(vec![read_root], output_root.clone()).unwrap();
    let mcp = VestaMcp::new(paths);

    // Inspect TSV with query + pagination
    let inspected = mcp
        .inspect_deck(Parameters(
            serde_json::from_value(json!({
                "input": tsv, "query": "DRINK", "offset": 0, "limit": 10
            }))
            .unwrap(),
        ))
        .await
        .unwrap()
        .0;
    assert_eq!(inspected["total"], 3);
    assert_eq!(inspected["matched"], 1);
    let drink_id = inspected["cards"][0]["id"].as_str().unwrap().to_string();

    // Validation errors on edit_deck_cards
    for bad in [
        json!({"input": tsv, "updates": []}),
        json!({"input": tsv, "updates": [{"id": drink_id, "notes": "a"}, {"id": drink_id, "notes": "b"}]}),
        json!({"input": tsv, "updates": [{"id": "999", "notes": "missing"}]}),
        json!({"input": tsv, "updates": [{"id": drink_id, "notes": "x"}], "output_format": "apkg"}),
    ] {
        let req: EditDeckCardsRequest = serde_json::from_value(bad).unwrap();
        assert!(mcp.edit_deck_cards(Parameters(req)).await.is_err());
    }
    assert_eq!(std::fs::read_dir(&output_root).unwrap().count(), 0);

    // Edit TSV -> new output under output_root, original untouched
    let edited = mcp
        .edit_deck_cards(Parameters(
            serde_json::from_value(json!({
                "input": tsv,
                "updates": [{"id": drink_id, "notes": "updated note"}]
            }))
            .unwrap(),
        ))
        .await
        .unwrap()
        .0;
    assert_eq!(edited["updated_count"], 1);
    let edited_path = PathBuf::from(edited["output_path"].as_str().unwrap());
    assert!(edited_path.starts_with(&output_root));
    assert_eq!(std::fs::read_to_string(&tsv).unwrap(), original_tsv);

    let re_inspected = mcp
        .inspect_deck(Parameters(
            serde_json::from_value(json!({
                "input": edited_path, "query": "updated note"
            }))
            .unwrap(),
        ))
        .await
        .unwrap()
        .0;
    assert_eq!(re_inspected["matched"], 1);
    assert_eq!(re_inspected["cards"][0]["expression"], "飲む");

    // APKG roundtrip: generate APKG, inspect, edit -> APKG, re-inspect
    let gen_job = mcp
        .generate_flashcards(Parameters(
            serde_json::from_value(json!({
                "target": srt, "deck": "EditApkg", "format": "apkg"
            }))
            .unwrap(),
        ))
        .await
        .unwrap()
        .0;
    let gen_done = wait_for_job(&mcp, &gen_job.job_id).await;
    let apkg_path = gen_done.result.unwrap()["apkg_path"]
        .as_str()
        .unwrap()
        .to_string();
    let apkg_cards = mcp
        .inspect_deck(Parameters(
            serde_json::from_value(json!({
                "input": apkg_path, "offset": 1, "limit": 1
            }))
            .unwrap(),
        ))
        .await
        .unwrap()
        .0;
    assert_eq!(apkg_cards["total"], 2);
    let beta_id = apkg_cards["cards"][0]["id"].as_str().unwrap().to_string();
    let apkg_edited = mcp
        .edit_deck_cards(Parameters(
            serde_json::from_value(json!({
                "input": apkg_path,
                "updates": [{"id": beta_id, "notes": "second card note"}],
                "output_format": "apkg"
            }))
            .unwrap(),
        ))
        .await
        .unwrap()
        .0;
    let apkg_edited_path = apkg_edited["output_path"].as_str().unwrap();
    assert!(apkg_edited_path.ends_with(".apkg"));
    let apkg_check = mcp
        .inspect_deck(Parameters(
            serde_json::from_value(json!({
                "input": apkg_edited_path, "query": "second card note"
            }))
            .unwrap(),
        ))
        .await
        .unwrap()
        .0;
    assert_eq!(apkg_check["matched"], 1);
    assert_eq!(apkg_check["cards"][0]["expression"], "Beta");
}

#[tokio::test]
async fn ankiconnect_enforces_loopback_ssrf_and_works_with_mock_listener() {
    use tokio::io::{AsyncReadExt, AsyncWriteExt};

    let dir = tempfile::tempdir().unwrap();
    let read_root = dir.path().join("read");
    let output_root = dir.path().join("output");
    let outside = dir.path().join("outside");
    std::fs::create_dir_all(&read_root).unwrap();
    std::fs::create_dir_all(&output_root).unwrap();
    std::fs::create_dir_all(&outside).unwrap();
    let apkg = read_root.join("deck.apkg");
    let tsv = read_root.join("deck.tsv");
    let outside_apkg = outside.join("secret.apkg");
    std::fs::write(&apkg, b"PK").unwrap();
    std::fs::write(&tsv, b"a\tb\n").unwrap();
    std::fs::write(&outside_apkg, b"PK").unwrap();

    let paths = Paths::new(vec![read_root], output_root).unwrap();
    let mcp = VestaMcp::new(paths);

    // SSRF & URL policy rejections
    for bad_url in [
        "http://example.com:8765",
        "http://169.254.169.254/latest",
        "http://127.0.0.2:8765",
        "http://evil.localhost:8765",
        "http://user:pass@127.0.0.1:8765",
        "http://127.0.0.1@evil.com:8765",
        "http://127.0.0.1:8765/?token=1",
        "http://127.0.0.1:8765/#frag",
        "ftp://localhost:8765",
        "file:///etc/passwd",
        "",
    ] {
        assert!(
            validate_ankiconnect_url(Some(bad_url)).is_err(),
            "{bad_url}"
        );
        let req: AnkiConnectRequest = serde_json::from_value(json!({
            "action": "ping", "url": bad_url
        }))
        .unwrap();
        assert!(mcp.ankiconnect(Parameters(req)).await.is_err());
    }
    assert!(validate_ankiconnect_url(Some("http://[::1]:8765")).is_ok());
    assert!(validate_ankiconnect_url(Some("http://localhost:8765")).is_ok());

    // apkg_path validation
    assert!(
        mcp.ankiconnect(Parameters(
            serde_json::from_value(json!({
                "action": "import_package"
            }))
            .unwrap()
        ))
        .await
        .is_err()
    );
    assert!(
        mcp.ankiconnect(Parameters(
            serde_json::from_value(json!({
                "action": "import_package", "apkg_path": tsv
            }))
            .unwrap()
        ))
        .await
        .is_err()
    );
    assert!(
        mcp.ankiconnect(Parameters(
            serde_json::from_value(json!({
                "action": "import_package", "apkg_path": outside_apkg
            }))
            .unwrap()
        ))
        .await
        .is_err()
    );

    async fn spawn_mock(body: &'static str) -> String {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let url = format!("http://{}", listener.local_addr().unwrap());
        let resp = format!(
            "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
            body.len()
        );
        tokio::spawn(async move {
            let (mut stream, _) = listener.accept().await.unwrap();
            let mut buf = [0u8; 4096];
            let _ = stream.read(&mut buf).await.unwrap();
            stream.write_all(resp.as_bytes()).await.unwrap();
        });
        url
    }

    let ping_url = spawn_mock(r#"{"result":6,"error":null}"#).await;
    let ping_res = mcp
        .ankiconnect(Parameters(
            serde_json::from_value(json!({
                "action": "ping", "url": ping_url
            }))
            .unwrap(),
        ))
        .await
        .unwrap()
        .0;
    assert_eq!(ping_res["ok"], true);
    assert_eq!(ping_res["api_version"], 6);

    let decks_url = spawn_mock(r#"{"result":["Default","Vesta"],"error":null}"#).await;
    let decks_res = mcp
        .ankiconnect(Parameters(
            serde_json::from_value(json!({
                "action": "deck_names", "url": decks_url
            }))
            .unwrap(),
        ))
        .await
        .unwrap()
        .0;
    assert_eq!(decks_res["decks"], json!(["Default", "Vesta"]));

    let import_url = spawn_mock(r#"{"result":true,"error":null}"#).await;
    let import_res = mcp
        .ankiconnect(Parameters(
            serde_json::from_value(json!({
                "action": "import_package", "url": import_url, "apkg_path": apkg
            }))
            .unwrap(),
        ))
        .await
        .unwrap()
        .0;
    assert_eq!(import_res["imported"], true);
}

#[tokio::test]
async fn preview_video_frame_validates_paths_and_clamps_roi() {
    let dir = tempfile::tempdir().unwrap();
    let read_root = dir.path().join("read");
    let outside = dir.path().join("outside");
    std::fs::create_dir_all(&read_root).unwrap();
    std::fs::create_dir_all(&outside).unwrap();
    let outside_video = outside.join("clip.mp4");
    let in_root_video = read_root.join("clip.mp4");
    std::fs::write(&outside_video, b"fake").unwrap();
    std::fs::write(&in_root_video, b"fake").unwrap();

    let paths = Paths::new(vec![read_root], dir.path().to_path_buf()).unwrap();
    let mcp = VestaMcp::new(paths);

    assert!(
        mcp.preview_video_frame(Parameters(PreviewVideoFrameRequest {
            input: outside_video.to_string_lossy().into_owned(),
            time_ms: None,
            roi: None,
        }))
        .await
        .is_err()
    );
    assert!(
        mcp.preview_video_frame(Parameters(PreviewVideoFrameRequest {
            input: in_root_video.to_string_lossy().into_owned(),
            time_ms: Some(1000),
            roi: Some(RoiRequest {
                x: 0.0,
                y: 0.0,
                width: 0.001,
                height: 0.2,
            }),
        }))
        .await
        .is_err()
    );

    let clamped = RoiRequest {
        x: 0.9,
        y: 0.8,
        width: 0.1005,
        height: 0.2005,
    }
    .into_clamped_video_roi()
    .unwrap();
    let px = compute_roi_px(clamped, 1280, 720);
    assert_eq!(px["x"], 1152);
    assert_eq!(px["y"], 576);
    assert_eq!(px["width"], 128);
    assert_eq!(px["height"], 144);

    // End-to-end video frame extraction when ffmpeg is available on PATH.
    let status = std::process::Command::new("ffmpeg")
        .args([
            "-v",
            "error",
            "-y",
            "-f",
            "lavfi",
            "-i",
            "color=c=blue:s=320x180:d=1",
            "-c:v",
            "libx264",
            "-pix_fmt",
            "yuv420p",
        ])
        .arg(&in_root_video)
        .status();
    if status.is_ok_and(|s| s.success()) {
        let preview = mcp
            .preview_video_frame(Parameters(PreviewVideoFrameRequest {
                input: in_root_video.to_string_lossy().into_owned(),
                time_ms: Some(100),
                roi: Some(RoiRequest {
                    x: 0.1,
                    y: 0.75,
                    width: 0.8,
                    height: 0.2,
                }),
            }))
            .await
            .unwrap()
            .0;
        assert_eq!(preview["width"], 320);
        assert_eq!(preview["height"], 180);
        assert!(
            preview["data_url"]
                .as_str()
                .unwrap()
                .starts_with("data:image/png;base64,")
        );
        assert_eq!(preview["roi_px"]["x"], 32);
        assert_eq!(preview["roi_px"]["y"], 135);
        assert_eq!(preview["roi_px"]["width"], 256);
        assert_eq!(preview["roi_px"]["height"], 36);
    }
}

#[tokio::test]
async fn manage_local_models_lists_offline_and_validates_ids() {
    let dir = tempfile::tempdir().unwrap();
    let paths = Paths::new(vec![dir.path().to_path_buf()], dir.path().to_path_buf()).unwrap();
    let mcp = VestaMcp::new(paths);

    let listed = mcp
        .manage_local_models(Parameters(ManageLocalModelsRequest {
            action: ModelAction::List,
            kind: None,
            model_id: None,
        }))
        .await
        .unwrap()
        .0;
    assert!(
        listed["whisper"]
            .as_array()
            .unwrap()
            .iter()
            .any(|m| m["id"] == "base")
    );
    assert!(
        listed["vad"]
            .as_array()
            .unwrap()
            .iter()
            .any(|m| m["id"] == "v6.2.0")
    );
    assert!(
        listed["ocr"]
            .as_array()
            .unwrap()
            .iter()
            .any(|m| m["id"] == "paddleocr-v4-mobile-multi")
    );

    for bad in [
        json!({"action": "list", "model_id": "base"}),
        json!({"action": "download", "model_id": "base"}),
        json!({"action": "remove", "kind": "whisper"}),
        json!({"action": "download", "kind": "whisper", "model_id": "   "}),
        json!({"action": "download", "kind": "whisper", "model_id": "../evil"}),
        json!({"action": "remove", "kind": "vad", "model_id": "webrtc"}),
        json!({"action": "download", "kind": "ocr", "model_id": "unknown-model"}),
        json!({"action": "remove", "kind": "ocr", "model_id": "../paddleocr-v4-mobile-multi"}),
    ] {
        let req: ManageLocalModelsRequest = serde_json::from_value(bad).unwrap();
        assert!(mcp.manage_local_models(Parameters(req)).await.is_err());
    }
}

static TEST_ENV_LOCK: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());

struct EnvGuard(Vec<(&'static str, Option<std::ffi::OsString>)>);

impl Drop for EnvGuard {
    fn drop(&mut self) {
        for (key, prev) in self.0.drain(..).rev() {
            // SAFETY: tests holding TEST_ENV_LOCK serialize all process env mutations.
            unsafe {
                match prev {
                    Some(val) => std::env::set_var(key, val),
                    None => std::env::remove_var(key),
                }
            }
        }
    }
}

fn setup_mock_plugin(
    root: &Path,
    plugin_id: &str,
    script: &str,
    permissions: Value,
) -> (VestaMcp, PathBuf) {
    let read_root = root.join("read");
    let output_root = root.join("output");
    let plugins_dir = root.join("plugins");
    let installed_dir = plugins_dir.join("installed").join(plugin_id);
    std::fs::create_dir_all(&read_root).unwrap();
    std::fs::create_dir_all(&output_root).unwrap();
    std::fs::create_dir_all(&installed_dir).unwrap();
    std::fs::write(installed_dir.join("main.py"), script).unwrap();

    let registry = json!({
        "plugins": [{
            "id": plugin_id,
            "name": format!("Test {plugin_id}"),
            "version": "0.1.0",
            "enabled": true,
            "settings": {},
            "manifest": {
                "id": plugin_id,
                "name": format!("Test {plugin_id}"),
                "version": "0.1.0",
                "apiVersion": 1,
                "entry": {
                    "command": ["python3", "-u", "main.py"]
                },
                "permissions": permissions
            }
        }]
    });
    std::fs::write(
        plugins_dir.join("plugins.json"),
        serde_json::to_string_pretty(&registry).unwrap(),
    )
    .unwrap();

    let paths = Paths::new(vec![read_root], output_root).unwrap();
    (
        VestaMcp::with_plugins_dir(paths, ProviderConfig::default(), Some(plugins_dir)),
        installed_dir,
    )
}

#[tokio::test]
async fn call_plugin_strips_secret_env_vars_and_passes_scopes() {
    let dir = tempfile::tempdir().unwrap();
    let script = r#"import json, os, sys

init_params = {}
for line in sys.stdin:
    line = line.strip()
    if not line:
        continue
    req = json.loads(line)
    m = req.get("method")
    if m == "initialize":
        init_params = req.get("params", {})
        print(json.dumps({"jsonrpc": "2.0", "id": req["id"], "result": {"status": "ok"}}), flush=True)
    elif m == "render":
        print(json.dumps({"jsonrpc": "2.0", "id": req["id"], "result": {"env": dict(os.environ), "init": init_params}}), flush=True)
    elif m == "shutdown":
        print(json.dumps({"jsonrpc": "2.0", "id": req["id"], "result": {"status": "ok"}}), flush=True)
        break
"#;
    let (mcp, _) = setup_mock_plugin(
        dir.path(),
        "env-isolation",
        script,
        json!(["filesystem:downloads", "network"]),
    );

    let result = {
        let _lock = TEST_ENV_LOCK.lock().await;
        let _restore = EnvGuard(vec![
            ("OPENAI_API_KEY", std::env::var_os("OPENAI_API_KEY")),
            ("GEMINI_API_KEY", std::env::var_os("GEMINI_API_KEY")),
        ]);
        // SAFETY: serialized under TEST_ENV_LOCK.
        unsafe {
            std::env::set_var("OPENAI_API_KEY", "sk-secret-openai-test");
            std::env::set_var("GEMINI_API_KEY", "gm-secret-gemini-test");
        }
        mcp.call_plugin(Parameters(PluginCallRequest {
            plugin_id: "env-isolation".to_string(),
            screen: Some("main".to_string()),
            widget_id: None,
            event_type: None,
            values: None,
            expert_mode: Some(false),
        }))
        .await
        .unwrap()
        .0
    };

    let env_map = result["env"].as_object().unwrap();
    assert!(!env_map.contains_key("OPENAI_API_KEY"));
    assert!(!env_map.contains_key("GEMINI_API_KEY"));
    assert_eq!(env_map["VESTA_PLUGIN_ID"], "env-isolation");
    assert_eq!(env_map["VESTA_API_VERSION"], "1");
    assert_eq!(
        env_map["VESTA_PLUGIN_SCOPES"],
        "filesystem:downloads,network"
    );
    assert!(env_map.contains_key("VESTA_DATA_DIR"));
    assert!(env_map.contains_key("VESTA_DOWNLOADS_DIR"));
    assert_eq!(
        result["init"]["permissions"]["scopes"],
        json!(["filesystem:downloads", "network"])
    );
    assert!(result["init"]["permissions"]["downloadsDir"].is_string());
}

#[tokio::test]
async fn call_plugin_ignores_startup_notifications_checks_init_error_and_sends_shutdown() {
    let dir = tempfile::tempdir().unwrap();
    let script = r#"import json, os, sys

# Emit blank line and startup notification before responding to initialize.
print("", flush=True)
print(json.dumps({"jsonrpc": "2.0", "method": "ui.log", "params": {"level": "info", "msg": "booting"}}), flush=True)

for line in sys.stdin:
    line = line.strip()
    if not line:
        continue
    req = json.loads(line)
    m = req.get("method")
    if m == "initialize":
        print(json.dumps({"jsonrpc": "2.0", "id": req["id"], "result": {"status": "ok"}}), flush=True)
    elif m == "render":
        print(json.dumps({"jsonrpc": "2.0", "id": req["id"], "result": {"root": {"type": "text", "text": "ok"}}}), flush=True)
    elif m == "shutdown":
        marker = os.path.join(os.environ["VESTA_DATA_DIR"], "shutdown.marker")
        with open(marker, "w", encoding="utf-8") as fh:
            fh.write("shutdown-received")
        print(json.dumps({"jsonrpc": "2.0", "id": req["id"], "result": {"status": "ok"}}), flush=True)
        break
"#;
    let (mcp, installed_dir) = setup_mock_plugin(dir.path(), "startup-notif", script, json!([]));
    let res = mcp
        .call_plugin(Parameters(PluginCallRequest {
            plugin_id: "startup-notif".to_string(),
            screen: Some("main".to_string()),
            widget_id: None,
            event_type: None,
            values: None,
            expert_mode: None,
        }))
        .await
        .unwrap()
        .0;
    assert_eq!(res["root"]["text"], "ok");
    assert_eq!(
        std::fs::read_to_string(installed_dir.join("data").join("shutdown.marker")).unwrap(),
        "shutdown-received"
    );

    // Initialize error must abort the session before invoking render.
    let err_dir = tempfile::tempdir().unwrap();
    let err_script = r#"import json, sys
for line in sys.stdin:
    req = json.loads(line)
    if req.get("method") == "initialize":
        print(json.dumps({"jsonrpc": "2.0", "id": req["id"], "error": {"code": -32000, "message": "init denied"}}), flush=True)
    elif req.get("method") == "shutdown":
        print(json.dumps({"jsonrpc": "2.0", "id": req["id"], "result": {"status": "ok"}}), flush=True)
        break
"#;
    let (err_mcp, _) = setup_mock_plugin(err_dir.path(), "init-err", err_script, json!([]));
    let Err(err) = err_mcp
        .call_plugin(Parameters(PluginCallRequest {
            plugin_id: "init-err".to_string(),
            screen: Some("main".to_string()),
            widget_id: None,
            event_type: None,
            values: None,
            expert_mode: None,
        }))
        .await
    else {
        panic!("expected initialize error");
    };
    assert!(err.contains("Plugin initialize RPC error"), "{err}");

    // Unsupported manifest permission scope is rejected before spawning.
    let bad_scope_dir = tempfile::tempdir().unwrap();
    let (bad_scope_mcp, _) = setup_mock_plugin(
        bad_scope_dir.path(),
        "bad-scope",
        script,
        json!(["shell:exec"]),
    );
    let Err(scope_err) = bad_scope_mcp
        .call_plugin(Parameters(PluginCallRequest {
            plugin_id: "bad-scope".to_string(),
            screen: None,
            widget_id: None,
            event_type: None,
            values: None,
            expert_mode: None,
        }))
        .await
    else {
        panic!("expected unsupported scope error");
    };
    assert!(
        scope_err.contains("unsupported permission scope"),
        "{scope_err}"
    );
}

#[test]
fn plugin_scopes_match_desktop_manifest() {
    let plugin = json!({"manifest":{"permissions":["flashcards:read","NETWORK","network"]}});
    assert_eq!(
        extract_and_normalize_plugin_scopes("test", &plugin).unwrap(),
        ["flashcards:read", "network"]
    );
    assert!(
        extract_and_normalize_plugin_scopes("test", &json!({"permissions":["unknown"]})).is_err()
    );
}
