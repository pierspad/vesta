# vesta-ocr — bitmap and hardcoded subtitle OCR

`lib/vesta-ocr` extracts embedded bitmap subtitle tracks (`hdmv_pgs_subtitle` / PGS,
`dvd_subtitle` / VobSub, `dvb_subtitle` / DVB, `xsub`) and burned-in (hardcoded)
video regions (`VideoRoi`) into RGBA/PNG cue images, recognizes their text
through a pluggable `OcrBackend` (`LocalOcrBackend` with pure-Rust PaddleOCR v4
ONNX inference, `VisionLlmBackend` powered by [`vesta-translate`](vesta-translate.md),
and `CompositeOcrBackend` for tiered failover), and atomically publishes standard
`.srt` files.

**Library API** (see `lib/vesta-ocr/src/lib.rs`, `src/bitmap.rs`, `src/hardcoded.rs`, `src/local.rs`, `src/vision.rs`, `src/pipeline.rs`, and `src/model.rs`)

- `bitmap::parse_pgs_sup(bytes, limit)` → `Result<Vec<BitmapSubtitleCue>>` (pure-Rust Blu-ray `.sup` decoder)
- `bitmap::extract_bitmap_subtitles(ffmpeg, ffprobe, input, stream_index, limit, cancel)` → `Result<Vec<BitmapSubtitleCue>>`
- `hardcoded::{VideoRoi, VideoFramePreview, extract_video_preview_frame, extract_hardcoded_subtitles}` (normalized `0.0..=1.0` video ROI cropping, preview PNG extraction, FFmpeg `fps` sampling, grayscale stroke isolation, and pixel-mask IoU cue deduplication)
- `local::LocalOcrBackend` (PaddleOCR recognition via Tract, line segmentation and greedy CTC decoding)
- `OcrBackend` trait, `VisionLlmBackend`, `CompositeOcrBackend`, and `build_backend_from_tiers(&tiers, diagnostics)`
- `ocr_bitmap_track_to_srt(&config, callbacks, &cancel)` / `ocr_bitmap_track_with_backend(...)` / `preview_ocr_bitmap_track(&config, &cancel)`
- `ocr_hardcoded_to_srt(&config, callbacks, &cancel)` / `ocr_hardcoded_with_backend(...)` / `preview_ocr_hardcoded(&config, &cancel)`
- `model::{list_models, model_file_path, download_model, uninstall_model, validate_model_id, get_models_dir}` (`OcrModelInfo`, `OCR_MODELS`, `~/.cache/vesta/ocr/`)

## Streaming extraction

SRT export and preview use a bounded queue with one slot per recognition worker
(1–16). PGS demux still uses a temporary SUP file. The decoder reads it one
segment at a time while OCR runs. Rendered bitmap tracks retain packet metadata
and one render batch. Only recognized text and timings accumulate for sorting
and atomic publication. Standalone extraction functions still collect images.

While streaming, progress uses SUP byte position, packet batches or video time.
The total is zero until completion. Segment callbacks report provisional results
in completion order. Adjacent identical burned-in text within 100 ms is merged
before final numbering. At 3 fps or higher, sparse compact marks must persist
across two samples. Very brief, low-contrast or stylized subtitles may be missed.

## Local inference

File-backed verified models use a [shared Tract plan with idle expiry](vesta-resources.md).


The current Latin and Chinese PP-OCRv4 recognition exports use [Tract](https://github.com/sonos/tract).
The CJK and multilingual catalog entries currently resolve to identical bytes.
Each backend shares one optimized CPU plan across its workers. The input height is 48 pixels.
Widths from 48 to 960 pixels use the same eight-pixel alignment as the compatibility engine.
Five graph-specific shape expressions use an inferred sequence length to avoid recompiling for each new width.
Model files stay unchanged. Only the exact SHA-256 digests in `src/local/tract.rs` use these rules.
Other exports keep the existing Rust interpreter. No separate inference runtime is required.

See the [OCR comparison instructions](../../lib/vesta-ocr/README.md) for a local parity test.

## Use as a binary

```bash
cargo build --release -p vesta-ocr-cli
./target/release/vesta-ocr models
./target/release/vesta-ocr download paddleocr-v4-mobile-multi
./target/release/vesta-ocr run --input movie.mkv --track 2 --output movie.en.srt --provider local --model llava
./target/release/vesta-ocr run --input movie.mp4 --roi 0.08,0.74,0.84,0.20 --fps 2.5 --output movie.hardcoded.srt --provider paddle
./target/release/vesta-ocr run --input movie.mkv --track 2 --output movie.en.srt --provider google --model gemini-3.8-flash --api-key "$GEMINI_API_KEY" --json
```

With `run --json`, `stderr` stays quiet and `stdout` emits JSON-Lines `progress`
(`OcrProgress` fields plus `"event": "progress"`) and terminal `result`
(`{"event": "result", "ok": true, "outcome": ...}` or `"ok": false` with
`"cancelled"` / `"error"`) events. See the [CLI guide](../../cli/vesta-ocr-cli/README.md)
and [`docs/CLI.md`](../CLI.md) for provider rules, `--roi` / `--fps`, and exit codes.

## Use as a Rust dependency

```toml
[dependencies]
vesta-ocr   = { git = "https://github.com/vesta-learning/vesta" }
vesta-translate = { git = "https://github.com/vesta-learning/vesta" }
anyhow    = "1"
tokio     = { version = "1", features = ["full"] }
tokio-util = "0.7"
```

```rust
use vesta_ocr::{ocr_bitmap_track_to_srt, OcrCallbacks, OcrConfig};
use vesta_translate::TierEntry;
use tokio_util::sync::CancellationToken;

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    let config = OcrConfig {
        input_path: "movie.mkv".into(),
        output_path: "movie.en.srt".into(),
        track_index: 2,
        language: Some("en".into()),
        tiers: vec![vec![TierEntry {
            provider: "local".into(),
            model: "llava".into(),
            api_key: None,
            api_url: None,
            rpm: None,
            max_requests: None,
        }]],
        preview_limit: None,
        ffmpeg_path: "ffmpeg".into(),
        ffprobe_path: "ffprobe".into(),
    };

    let outcome = ocr_bitmap_track_to_srt(&config, OcrCallbacks::default(), &CancellationToken::new()).await?;
    println!("Wrote {} cues to {}", outcome.subtitle_count, outcome.output_path);
    Ok(())
}
```

## Vendoring & Standalone Integration

Prefer the Git dependency above. When vendoring into another workspace, include
`lib/vesta-ocr/`, `lib/vesta-extract/`, `lib/vesta-translate/`, `core/vesta-parser/`,
and `core/vesta-download/`, and supply the workspace metadata and dependencies
(`png`, `base64`, `reqwest` with `rustls`, `serde`, `serde_json`, `tokio`,
`tokio-util`, `tempfile`, `dirs`); see [`docs/library-integration.md`](../library-integration.md).
