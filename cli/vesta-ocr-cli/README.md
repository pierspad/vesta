# vesta-ocr (`vesta-ocr-cli`)

Headless command-line interface for extracting embedded bitmap subtitle tracks (PGS,
VobSub, DVB, XSUB) or burned-in video ROI subtitles from media containers and
converting them into SRT subtitles via offline PaddleOCR ONNX models or Vision LLMs.

```bash
cargo build --release -p vesta-ocr-cli
./target/release/vesta-ocr --help
```

## Subcommands

- `run`: Extract either an embedded bitmap subtitle track (`--track <INDEX>`) or
  burned-in subtitles from a normalized video region (`--roi <X,Y,W,H>` with
  `--fps`, default `2.5`) and recognize cues to an `.srt` output file (`--output`).
  `--track` and `--roi` are mutually exclusive, and one of them is required.
- `models`: List cataloged local OCR models and their cache status.
- `download <model_id>`: Download a cataloged local OCR model.
- `remove <model_id>`: Remove a cached local OCR model.

## Providers and JSON Mode

- `--provider local_ocr` / `--provider paddle` runs offline pure-Rust ONNX
  inference using the cached PaddleOCR v4 model (defaults to
  `paddleocr-v4-mobile-multi` when `--model` is omitted or left at `llava`).
- `--provider local` (default) targets an OpenAI-compatible Vision endpoint
  (such as Ollama at `http://localhost:11434/v1`) and does not require
  `--api-key`.
- `--provider custom` requires `--api-url` (`--api-key` is optional).
- Cloud providers (`google`, `gemini`, `openai`, `anthropic`, `groq`,
  `openrouter`, `mistral`, `nvidia`) require `--api-key`.

With `run --json`, stdout emits one JSON-Lines progress object (`OcrProgress`
fields plus `"event":"progress"`) per update followed by a single terminal
`result` object while keeping stderr quiet:

```json
{"event":"progress","stage":"ocr","message":"Recognizing cues...","percentage":50.0,"current":12,"total":24}
{"event":"result","ok":true,"outcome":{"output_path":"movie.srt","subtitle_count":24}}
```

On failure, the terminal line is
`{"event":"result","ok":false,"cancelled":false,"error":"..."}` (exit `1`).
Ctrl+C emits `"cancelled":true` and exits `130`. Argument parsing errors still
use clap's standard stderr output and exit `2`.

See the [command-by-command CLI guide](../../docs/CLI.md) for usage examples.
