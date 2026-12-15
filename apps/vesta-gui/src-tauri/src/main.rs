#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

use std::sync::Mutex;

mod commands;
mod media_range;
mod media_stream;
mod plugins;
mod state;

#[derive(Clone)]
struct MediaServerInfo {
    port: u16,
    token: String,
}

#[tauri::command]
fn get_media_server_info(info: tauri::State<MediaServerInfo>) -> (u16, String) {
    (info.port, info.token.clone())
}

use commands::auto_sync::*;
use commands::config::*;
use commands::experimental::*;
use commands::extract::*;
use commands::flashcards::*;
use commands::info::*;
use commands::net::*;
use commands::plugins::*;
use commands::refine::*;
use commands::support_logs::*;
use commands::sync::*;
use commands::transcribe::*;
use commands::translate::*;
use commands::updates::*;
use state::{
    AppFlashcardState, AppOcrState, AppRefineState, AppSyncState, AppTranscribeState,
    AppTranslateState, FlashcardState, OcrState, RefineState, SyncState, TranscribeState,
    TranslateState,
};

fn main() -> std::process::ExitCode {
    // Route terminal workflows before starting Tauri, its window or media server.
    // `vesta-cli` provides the same commands without any desktop dependencies.
    let args: Vec<_> = std::env::args_os().collect();
    if args.len() > 1 && args[1] != "--benchmark" {
        return vesta_cli::run_from(args);
    }
    // Fix blurry rendering on Linux (WebKitGTK DMABUF renderer issue)
    #[cfg(target_os = "linux")]
    // SAFETY: this runs at the very top of `main`, single-threaded, before any other
    // thread (ours or WebKit's) is spawned or reads the environment, so there's no
    // concurrent-access race — the precondition `std::env::set_var` requires since it
    // became `unsafe` (env vars aren't thread-safe on all platforms).
    unsafe {
        std::env::set_var("WEBKIT_DISABLE_DMABUF_RENDERER", "1");

        std::env::set_var("WEBKIT_DISABLE_MEDIA_STREAM", "1");
    }

    let (listener, port) = match media_stream::bind_media_listener("127.0.0.1:0") {
        Ok(bound) => bound,
        Err(err) => {
            eprintln!("Failed to bind local media server: {err}");
            return std::process::ExitCode::FAILURE;
        }
    };
    let media_token = match media_stream::generate_media_token() {
        Ok(token) => token,
        Err(err) => {
            eprintln!("Failed to generate media server token: {err}");
            return std::process::ExitCode::FAILURE;
        }
    };
    let media_allowlist = media_stream::MediaAllowlist::default();
    let media_auth = media_stream::MediaAuthState {
        token: media_token.clone(),
        allowlist: media_allowlist.clone(),
    };

    {
        let media_auth = media_auth.clone();
        tauri::async_runtime::spawn(async move {
            let app = media_stream::build_media_router(media_auth);
            match tokio::net::TcpListener::from_std(listener) {
                Ok(tokio_listener) => {
                    if let Err(err) = axum::serve(tokio_listener, app).await {
                        eprintln!("Media HTTP server error: {err}");
                    }
                }
                Err(err) => {
                    eprintln!("Failed to initialize async media listener: {err}");
                }
            }
        });
    }

    let builder = tauri::Builder::default()
        .plugin(
            tauri_plugin_opener::Builder::new()
                .open_js_links_on_click(false)
                .build(),
        )
        .plugin(tauri_plugin_dialog::init())
        .plugin(tauri_plugin_fs::init())
        .plugin(tauri_plugin_clipboard_manager::init())
        .register_asynchronous_uri_scheme_protocol("stream", {
            let media_auth = media_auth.clone();
            move |_ctx, request, responder| {
                let media_auth = media_auth.clone();
                std::thread::spawn(move || {
                    responder.respond(media_stream::response(&request, &media_auth))
                });
            }
        })
        .manage(Mutex::new(SyncState::with_allowlist(media_allowlist.clone())) as AppSyncState)
        .manage(Mutex::new(TranslateState::default()) as AppTranslateState)
        .manage(Mutex::new(FlashcardState::default()) as AppFlashcardState)
        .manage(Mutex::new(TranscribeState::default()) as AppTranscribeState)
        .manage(Mutex::new(RefineState::default()) as AppRefineState)
        .manage(Mutex::new(OcrState::default()) as AppOcrState)
        .manage(commands::config::ConfigState::default())
        .manage(media_allowlist.clone())
        .manage(commands::flashcards::preview::PreviewWorkspace::with_allowlist(media_allowlist))
        .manage(std::sync::Arc::new(plugins::PluginManager::new(
            dirs::data_dir()
                .unwrap_or_else(std::env::temp_dir)
                .join("vesta")
                .join("plugins"),
        )) as AppPluginState)
        .manage(MediaServerInfo {
            port,
            token: media_token,
        })
        .setup(|app| {
            #[cfg(target_os = "linux")]
            {
                use tauri::Manager;
                if let Some(window) = app.get_webview_window("main") {
                    let _ = window.with_webview(|wv| {
                        use webkit2gtk::NavigationPolicyDecision;
                        use webkit2gtk::NavigationPolicyDecisionExt;
                        use webkit2gtk::PolicyDecisionExt;
                        use webkit2gtk::PolicyDecisionType;
                        use webkit2gtk::URIRequestExt;
                        use webkit2gtk::WebViewExt;
                        use webkit2gtk::glib::Cast;
                        let webview = wv.inner();
                        let wk: &webkit2gtk::WebView = webview.as_ref();

                        wk.connect_decide_policy(|_wv, decision, decision_type| {
                            if (decision_type == PolicyDecisionType::NavigationAction
                                || decision_type == PolicyDecisionType::NewWindowAction)
                                && let Some(nav) =
                                    decision.downcast_ref::<NavigationPolicyDecision>()
                                && let Some(action) = nav.navigation_action()
                                && let Some(request) = action.request()
                                && let Some(uri) = URIRequestExt::uri(&request)
                                && uri.starts_with("file://")
                            {
                                decision.ignore();
                                return true;
                            }
                            false
                        });
                    });
                }
            }

            let args: Vec<String> = std::env::args().collect();
            if args.len() >= 6 && args[1] == "--benchmark" {
                let app_handle = app.handle().clone();
                let sub1 = args[2].clone();
                let sub2 = args[3].clone();
                let video = args[4].clone();
                let out_dir = args[5].clone();
                let export_fmt = if args.len() >= 7 {
                    args[6].clone()
                } else {
                    "tsv".to_string()
                };

                tauri::async_runtime::spawn(async move {
                    use crate::commands::flashcards::types::{
                        FlashcardConfig, try_video_has_audio,
                    };
                    use std::time::Instant;
                    use tauri::Manager;

                    let has_audio = match try_video_has_audio("ffprobe", &video).await {
                        Ok(value) => value,
                        Err(error) => {
                            eprintln!("vesta_BENCHMARK_ERROR: {error:#}");
                            app_handle.exit(1);
                            return;
                        }
                    };
                    let config = FlashcardConfig::benchmark(
                        sub1,
                        sub2,
                        video.clone(),
                        out_dir,
                        export_fmt,
                        has_audio,
                        None,
                    );

                    let state = app_handle.state::<crate::AppFlashcardState>();

                    let start = Instant::now();
                    let res = crate::commands::flashcards::commands::flashcard_generate(
                        app_handle.clone(),
                        state,
                        config.into(),
                    )
                    .await;
                    let duration = start.elapsed();

                    match res {
                        Ok(_) => println!("vesta_BENCHMARK_SUCCESS: {} ms", duration.as_millis()),
                        Err(e) => println!("vesta_BENCHMARK_ERROR: {}", e),
                    }
                    std::process::exit(0);
                });
            }
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            get_media_server_info,
            embedded_subtitle_tracks,
            existing_subtitle_outputs,
            extract_embedded_subtitle,
            preview_embedded_subtitle,
            ocr_embedded_subtitle,
            preview_ocr_embedded_subtitle,
            ocr_video_preview_frame,
            preview_ocr_hardcoded_subtitle,
            ocr_hardcoded_subtitle,
            ocr_cancel,
            ocr_list_models,
            ocr_download_model,
            ocr_uninstall_model,
            open_output_path,
            get_app_info,
            get_mcp_cli_info,
            get_update_installation,
            install_release_update,
            get_system_diagnostics,
            support_log_status,
            support_log_start,
            support_log_append,
            support_log_stop,
            support_log_export,
            read_subtitle_file,
            parse_subtitle_file,
            save_subtitle_file,
            http_fetch,
            load_srt_for_translate,
            suggest_translation_context,
            start_translation,
            cancel_translation,
            get_latest_translated_subtitles,
            sync_load_srt,
            sync_suggest_media_for_srt,
            sync_suggest_companion_subtitle_for_srt,
            sync_suggest_subtitles_for_media,
            sync_set_video,
            sync_get_status,
            sync_get_subtitles_range,
            sync_get_subtitle,
            sync_add_anchor,
            sync_remove_anchor,
            sync_undo,
            sync_redo,
            sync_get_anchors,
            sync_save_file,
            sync_save_session,
            sync_load_session,
            sync_reset,
            sync_prepare_media_for_playback,
            flashcard_preview,
            flashcard_export_dueling,
            flashcard_preview_audio,
            flashcard_preview_snapshot,
            flashcard_parse_subtitles,
            flashcard_generate,
            flashcard_merge_apkg,
            flashcard_cancel,
            flashcard_list_audio_tracks,
            flashcard_check_deps,
            flashcard_download_ffmpeg,
            setup_media_status,
            flashcard_check_dir_exists,
            flashcard_get_cpu_count,
            flashcard_get_total_memory_mb,
            flashcard_list_fonts,
            flashcard_download_font,
            flashcard_delete_font,
            save_temp_subtitles,
            transcribe_check_backends,
            transcribe_list_models,
            transcribe_download_model,
            transcribe_uninstall_model,
            transcribe_addons_status,
            transcribe_download_vad,
            transcribe_uninstall_vad,
            transcribe_path_exists,
            transcribe_start,
            transcribe_cancel,
            transcribe_check_file_exists,
            sync_auto_sync,
            sync_cancel_auto_sync,
            refine_load_file,
            refine_save_file,
            refine_card_llm_tiered,
            refine_cards_llm_tiered,
            refine_cancel,
            ankiconnect_ping,
            ankiconnect_deck_names,
            ankiconnect_sentence_hashes,
            ankiconnect_import_package,
            config_load_all,
            config_set,
            config_remove,
            config_replace_all,
            config_reset_installation,
            flashcard_media_duration,
            plugin_inspect,
            plugin_install,
            plugin_list,
            plugin_enable,
            plugin_disable,
            plugin_uninstall,
            plugin_update,
            plugin_get_settings,
            plugin_save_settings,
            plugin_render,
            plugin_dispatch_event,
        ]);

    if let Err(err) = builder.run(tauri::generate_context!()) {
        eprintln!("Error while running tauri application: {err}");
        return std::process::ExitCode::FAILURE;
    }
    std::process::ExitCode::SUCCESS
}

#[cfg(test)]
mod tests {
    use super::media_stream;

    #[test]
    fn media_bootstrap_helpers_are_panic_free() {
        let token = media_stream::generate_media_token().unwrap();
        assert_eq!(token.len(), 64);
        let (listener, port) = media_stream::bind_media_listener("127.0.0.1:0").unwrap();
        assert!(port > 0);
        drop(listener);
        assert!(media_stream::bind_media_listener("256.256.256.256:0").is_err());
    }
}
