# vesta-autosync — automatic alignment via Whisper anchors

`lib/vesta-autosync` aligns an out-of-sync SRT to a media file automatically —
the engine behind Vesta's "Auto Sync" button. The algorithm:

1. sample dialogue-dense positions across the media (20 s segments in quick mode, 35 s segments in precise mode; scaled up to 16–32 samples when GPU acceleration is active);
2. extract each audio stream (`-vn -sn -dn`) to 16 kHz mono WAV via FFmpeg, skipping silent windows;
3. transcribe every sample with a single reused `WhisperState` (`transcribe_full_with_state`, word timestamps on, WebRTC VAD pre-filtering, `no_context`, `single_temperature`, `suppress_nst`, and `split_on_word`) or a configured cloud STT endpoint;
4. fuzzy-match transcribed text against nearby subtitle lines (default `max_offset_secs = Some(120)`, or a ±15 s guided radius when manual anchors are provided) and refine speech onset via full-phrase or unique 2–4 word prefix token timestamps;
5. keep only matches agreeing with the dominant global offset (density-based
   consensus verification);
6. dedupe per subtitle and space anchors apart across the timeline.

The result is a list of `AnchorSuggestion`s; feeding them to
[`vesta-sync`](vesta-sync.md)'s `SyncEngine` produces the re-timed SRT.

**Library API**

- `AutoSyncConfig` (`AutoSyncConfig::new(media_path, model_path)`, language hint, quick mode, `use_gpu`, `max_offset_secs`, `existing_anchors`, ffmpeg/ffprobe commands)
- `ExistingAnchor { original_time_ms, target_time_ms }` (`.offset()`, `.corrected_time_ms()`) — manual anchors used to guide local search and constrain consensus
- `run_auto_sync(&config, subtitles, on_progress, &cancel_token)` →
  `AutoSyncOutcome { suggestions, segments_analyzed, cancelled }`
- `run_auto_sync_with_cloud(&config, subtitles, on_progress, &cancel_token, cloud)` — cloud speech-to-text alignment without a local Whisper model (`cloud: Option<vesta_transcribe::cloud::CloudConfig>`)
- Progress callback carries `message_key` + `params` so UIs can localize.

## Use as a binary

```bash
cargo build --release -p vesta-autosync-cli
./target/release/vesta-autosync movie.srt movie.mp4 -o movie.synced.srt \
  --model base --language en --quick
./target/release/vesta-autosync movie.srt movie.mp4 -o movie.synced.srt \
  --provider groq --model whisper-large-v3-turbo --api-key "$GROQ_API_KEY" --max-offset-secs 180
./target/release/vesta-autosync movie.srt movie.mp4 -o movie.synced.srt \
  --provider custom --model whisper-1 --api-url http://localhost:8000/v1 --json
```

With local providers (`--provider local` / `whisper` / `local_whisper`), the Whisper model is downloaded on demand (Hugging Face, cached in `~/.cache/whisper/`). With cloud STT providers (`openai`, `groq`, `deepgram`, `assemblyai`, `custom`), local model download is skipped; hosted providers require `--api-key` and `--provider custom` requires `--api-url`. Requires `ffmpeg`/`ffprobe` on PATH (or via `--ffmpeg` / `--ffprobe`). Pass `--json` to emit JSON-Lines `progress` (`AutoSyncProgress`) and terminal `result` events (`output_path`, `anchors_created`, `segments_analyzed`, `suggestions`) on `stdout` while suppressing `stderr` (implies `--quiet`; see [`docs/CLI.md`](../CLI.md)).

## Use as a Rust dependency

```toml
[dependencies]
vesta-autosync   = { git = "https://github.com/vesta-learning/vesta" }
vesta-sync       = { git = "https://github.com/vesta-learning/vesta" }
vesta-transcribe = { git = "https://github.com/vesta-learning/vesta" }
anyhow          = "1"
tokio          = { version = "1", features = ["full"] }
tokio-util     = "0.7"
```

```rust
use vesta_autosync::{run_auto_sync, AutoSyncConfig, SubtitleLine};
use vesta_sync::SyncEngine;
use tokio_util::sync::CancellationToken;

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    let mut engine = SyncEngine::new("movie.srt")?;
    let subs: Vec<SubtitleLine> = engine.get_all_subtitles().iter()
        .map(|s| SubtitleLine { id: s.id, start_ms: s.start.milliseconds as i64, text: s.text.clone() })
        .collect();

    let mut config = AutoSyncConfig::new(
        "movie.mp4".to_string(),
        vesta_transcribe::model::model_file_path("base")?,
    );
    config.language = Some("en".into());
    config.quick = false;
    config.ffmpeg_cmd = "ffmpeg".into();
    config.ffprobe_cmd = "ffprobe".into();

    let outcome = run_auto_sync(&config, subs, None, &CancellationToken::new()).await?;
    if outcome.cancelled {
        anyhow::bail!("Auto-sync was cancelled; no output was written");
    }
    for s in &outcome.suggestions {
        engine.add_anchor(s.subtitle_id, s.corrected_time_ms, false)?;
    }
    engine.save_synced_file("movie.synced.srt")?;
    Ok(())
}
```

## Vendoring & Standalone Integration

Prefer a Cargo Git dependency so workspace metadata and the root `[patch.crates-io]`
entry for `whisper-rs-sys` resolve automatically. When vendoring into another
workspace, include `lib/vesta-autosync/`, `lib/vesta-transcribe/`, `core/vesta-parser/`,
and `core/vesta-download/` (plus `lib/vesta-sync/` if applying anchors), and preserve
the workspace dependency and patch definitions described in
[`docs/library-integration.md`](../library-integration.md).
