# Command-Line Reference

`vesta-cli` runs Vesta workflows without Tauri or desktop dependencies, and is bundled inside official desktop installers alongside the GUI app. The installed desktop binary also accepts `vesta <operation>` before launching the window (`vesta` with no arguments opens the GUI; `vesta-cli` with no arguments prints help). On Windows, use `vesta-cli.exe` for terminal output.

```sh
cargo install --locked --path cli/vesta-cli
vesta-cli --help
vesta-cli help flashcards generate
```

Each subcommand invokes the corresponding standalone `vesta-*` CLI parser (`vesta-flashcards`, `vesta-extract`, `vesta-ocr`, `vesta-sync`, `vesta-autosync`, `vesta-transcribe`, `vesta-translate`, `vesta-refine`) or the embedded `vesta-mcp` server (`vesta-cli mcp`) directly; standalone binaries do not need to be installed separately at runtime. Delegated usage output displays the matching standalone `vesta-*` command name. Package build paths (`cli/vesta-*-cli`) and Rust library APIs are listed in the [module index](modules/README.md).

CLI configuration is isolated from desktop preferences: commands do not read the GUI's stored API keys, provider tiers, AI Kill Switch, or note templates. Translation TOML files expand `${VAR_NAME}` from the environment or `.env`; refinement JSON files do not. For the stdio Model Context Protocol server, see [MCP.md](MCP.md).

## Feature Coverage by Interface

| Workflow | CLI Flags & Subcommands | GUI / Library Capabilities Not Exposed via CLI Flags |
|---|---|---|
| Flashcards | Subtitle info, count or paginated JSON preview (`preview --json --offset --limit`), single-episode TSV/APKG generation (`generate --json`), manifest-driven multi-episode batch generation with optional merge (`batch --manifest --json`), APKG merging (`merge`), bilingual dueling export (`dueling`); filters, context lines, codecs, dimensions, audio padding/gain/normalization, audio track index, video padding/HW accel, note type, target language, dictionary lookup, font auto/embed toggles, and worker count | Interactive row selection/editing, media previews, and custom Anki note templates/field mapping |
| Extract | SRT reports (`json`, `stats`, `summary`, `debug`); embedded stream discovery (`--list-tracks`), text-to-SRT track extraction (`--track`), and JSON-Lines progress/result output (`--json`) | Embedded-track preview and existing-output discovery; bitmap subtitle tracks use `ocr` |
| OCR | Extract and OCR bitmap subtitle tracks or hardcoded video ROI regions (`run` with `--provider`, `--model`, `--track`, `--roi`, `--fps`, `--json`), local model catalog (`models`, `download`, `remove`) | Multi-tier provider failover and in-app bitmap/ROI subtitle preview |
| Sync | Apply subtitle-ID/time anchor pairs (`--anchor ID:MS`) to an SRT file and emit JSON-Lines progress/result events (`--json`) | Interactive playback, anchor sampling, session files, undo/redo stack, and side-by-side editing |
| Auto-sync | Local Whisper or cloud STT (`--provider`, `--api-key`, `--api-url`) sample analysis, drift window (`--max-offset-secs`), automatic anchor application, and JSON-Lines progress/result output (`--json`) | Interactive review or selective acceptance of suggested anchors |
| Transcribe | Single local or cloud endpoint per run; model list/download/removal; default Silero VAD, beam-search quality, segmentation, and JSON-Lines progress | Multi-tier provider failover, remote model discovery, and per-run custom VAD variant or model directory selection |
| Translate | Tiered TOML provider pools, batch size, resume overlap, language list, completeness check, and JSON-Lines progress (`--json`) | Context preview/editing, interactive subtitle table editing, and remote model discovery |
| Refine | Filtered/paginated JSON card inspection (`inspect --query --offset --limit`), direct single-card edits (`edit`), tiered LLM annotation (`enrich`, `enrich --json`) for TSV/APKG decks, and AnkiConnect (`ankiconnect ping\|decks\|import`) | Interactive card selection/editing, custom TSV column mapping, and GUI auto-run controls |
| MCP | `vesta-cli mcp --read-root ... --output-root ...` stdio JSON-RPC server (24 tools; see [MCP.md](MCP.md)) | Settings card (`AI assistant integration (MCP)`) detects the bundled `vesta-cli` path and copies ready client JSON |
| AnkiConnect & Desktop | Exposed via `vesta-refine ankiconnect` / `vesta-cli refine ankiconnect` (`ping`, `decks`, `import --apkg`) | Setup wizard, update installer, support logs, and local media playback server |

## Subcommands and Options

Timestamps, anchor targets, duration filters, and time shifts are expressed in milliseconds unless noted otherwise (`--max-gap` uses seconds). Pass negative numbers using `=` syntax (for example, `--shift-target=-500`).

### `flashcards` (`info`, `preview`, `generate`, `dueling`, `merge`, `batch`)

```sh
vesta-cli flashcards info episode-ja.srt
vesta-cli flashcards preview --target episode-ja.srt --native episode-en.srt
vesta-cli flashcards preview --target episode-ja.srt --native episode-en.srt --json --offset 0 --limit 25
vesta-cli flashcards generate --target episode-ja.srt --native episode-en.srt \
  --video episode.mkv --output out --format apkg --deck Episode --no-video
vesta-cli flashcards generate --target episode-ja.srt --output out --no-audio --no-snapshots --no-video --json
vesta-cli flashcards batch --manifest series.json
vesta-cli flashcards batch --manifest series.json --json
vesta-cli flashcards merge ep1.apkg ep2.apkg --output series.apkg
# Text-only export:
vesta-cli flashcards generate --target episode-ja.srt --output out --deck Text \
  --no-audio --no-snapshots --no-video
```

- `preview` accepts the same filter and matching options as `generate`, does not require `--output`, writes no files, and prints card counts (or a single `{ "total", "active", "matched", "offset", "limit", "rows" }` JSON object with `--json`, paginated by `--offset` and `--limit`).
- `generate` and `batch` accept `--json` to emit unified JSON-Lines progress and terminal `result` events on `stdout` while suppressing `stderr` output.
- `batch --manifest <PATH>` reads a JSON manifest (`output_dir`, optional `merge_output`, optional `defaults`, and non-empty `episodes`), generates each episode using merged defaults + per-episode overrides, and merges generated `.apkg` outputs into `merge_output` when `defaults.format` is `apkg` (copying directly for a single episode). See [`cli/vesta-flashcards-cli/README.md`](../cli/vesta-flashcards-cli/README.md#batch-manifest-schema-batch---manifest).
- `generate` enables audio clips, snapshots, and video clips by default. Pass `--no-video`, `--no-snapshots`, or `--no-audio` to disable specific media types. If a media source (`--video` or `--audio`) is omitted, the corresponding media extraction is skipped.
- `--audio-track N` selects the zero-based audio stream (`0:a:N`), not the absolute container stream index reported by `extract --list-tracks`.
- `--jobs` clamps the number of concurrent FFmpeg worker processes to `[1, logical_cores]`.
- `--no-optimize` disables both video clip pre-transcoding and nearby WebP snapshot batching.
- Re-running `generate` with the same output directory and deck name atomically replaces the previous export after media extraction completes; see [`cli/vesta-flashcards-cli/README.md`](../cli/vesta-flashcards-cli/README.md#regenerating-tsv-exports).

### `extract`

```sh
vesta-cli extract --input episode.srt --format stats
vesta-cli extract --input episode.mkv --list-tracks
vesta-cli extract --input episode.mkv --track 8 --output episode.en.srt
vesta-cli extract --input episode.mkv --track 8 --output episode.en.srt --json
```

- `--format` (`json`, `stats`, `summary`, `debug`) formats external `.srt` files.
- `--list-tracks` (requires `ffprobe`) prints embedded subtitle tracks as JSON with absolute stream indices.
- `--track <INDEX>` (requires `ffmpeg`, `ffprobe`, and `--output`) extracts the specified text subtitle stream to SRT. `--list-tracks` and `--track` are mutually exclusive.
- `--json` emits unified JSON-Lines progress and terminal `result` records on `stdout` across SRT formatting, `--list-tracks`, and `--track` while keeping `stderr` empty on runtime/validation outcomes.
- Output path must not resolve to the input file.

### `ocr` (`run`, `models`, `download`, `remove`)

```sh
vesta-cli ocr models
vesta-cli ocr download paddleocr-v4-mobile-multi
vesta-cli ocr run --input episode.mkv --track 2 --output episode.en.srt --provider local --model llava
vesta-cli ocr run --input episode.mp4 --roi 0.08,0.74,0.84,0.20 --fps 2.5 --output episode.hardcoded.srt --provider paddle
vesta-cli ocr run --input episode.mkv --track 2 --output episode.en.srt --provider google --model gemini-3.8-flash --api-key "$GEMINI_API_KEY" --json
```

- `run` extracts either an embedded bitmap subtitle track (`hdmv_pgs_subtitle`, `dvd_subtitle`, `dvb_subtitle`, `xsub`) by its `--track` stream index from `extract --list-tracks`, or burned-in subtitles from a normalized video region via `--roi X,Y,W,H` (`0.0..=1.0`, sampled at `--fps`, default `2.5`). `--track` and `--roi` are mutually exclusive.
- `--provider local_ocr` / `paddle` runs offline pure-Rust PaddleOCR v4 ONNX inference using `~/.cache/vesta/ocr/` (defaulting to `paddleocr-v4-mobile-multi`). `--provider local` (default) targets an OpenAI-compatible Vision endpoint (such as Ollama at `http://localhost:11434/v1`). Cloud providers require `--api-key`; `--provider custom` requires `--api-url`.
- `models`, `download`, and `remove` manage the local OCR model cache (`~/.cache/vesta/ocr/`).
- Output path must not resolve to `--input`. `--json` emits JSON-Lines `{"event":"progress",...}` (`OcrProgress` fields: `stage`, `message`, `percentage`, `current`, `total`) updates followed by a terminal `{"event":"result","ok":...}` record while keeping `stderr` quiet.

### `sync`

```sh
vesta-cli sync --input episode.srt --output episode.synced.srt --anchor 1:1500
vesta-cli sync --input episode.srt --output episode.synced.srt \
  --anchor 1:1500 --anchor 100:305000
vesta-cli sync --input episode.srt --output episode.synced.srt \
  --anchor 1:1500 --json
```

- Each `--anchor SUBTITLE_ID:CORRECTED_MS` pairs a 1-based subtitle ID from the input SRT with its target start timestamp in milliseconds.
- A single anchor applies a constant offset; two or more anchors apply piecewise-linear drift interpolation.
- Anchor IDs must exist in the input file, be unique, and have strictly increasing original and corrected timestamps.
- `--json` emits JSON-Lines `progress` (`0.0` and `100.0`) and `result` events (`subtitle_count`, `anchor_count`, `average_offset_ms`, `anchors`) on `stdout` while keeping `stderr` quiet.

### `autosync`

```sh
vesta-cli autosync episode.srt episode.mkv --output episode.synced.srt --model base
vesta-cli autosync episode.srt episode.mkv --output episode.quick.srt --quick --max-offset-secs 180
vesta-cli autosync episode.srt episode.mkv --output episode.synced.srt \
  --provider groq --model whisper-large-v3-turbo --api-key "$GROQ_API_KEY"
vesta-cli autosync episode.srt episode.mkv --output episode.synced.srt \
  --provider custom --model whisper-1 --api-url http://localhost:8000/v1
vesta-cli autosync episode.srt episode.mkv --output episode.synced.srt --model base --json
```

- Positional arguments are `<SRT> <MEDIA>`. Requires `ffmpeg` and `ffprobe`.
- With local providers (`--provider local` / `whisper` / `local_whisper`, default), downloads the requested local Whisper model on demand if not already cached.
- With cloud STT providers (`openai`, `groq`, `deepgram`, `assemblyai`, `custom`), local Whisper model download is skipped. Hosted cloud providers require `--api-key`; `--provider custom` requires `--api-url` and accepts anonymous endpoints without `--api-key`.
- `--max-offset-secs <N>` overrides the default 120-second drift search radius.
- `--quick` reduces the number and duration of audio samples. All matched anchors are applied before writing `--output`.
- `--json` emits JSON-Lines `progress` (`AutoSyncProgress`) and `result` events (`output_path`, `anchors_created`, `segments_analyzed`, `suggestions`) on `stdout` and implies `--quiet` on `stderr`.

### `transcribe` (`run`, `models`, `download`, `remove`)

```sh
vesta-cli transcribe models
vesta-cli transcribe download base
vesta-cli transcribe download vad
vesta-cli transcribe run episode.mkv --output episode.srt --model base --vad
vesta-cli transcribe run episode.mkv --output episode.srt --model base --json
vesta-cli transcribe remove vad
```

- `run <INPUT> --output <PATH>` transcribes audio or video to SRT. Local Whisper models download on demand.
- `download` and `remove` accept a Whisper model ID (`tiny`, `base`, `small`, `medium`, `large-v3`, `large-v3-turbo`), `"vad"` (default Silero VAD), or `"vad:<variant>"`.
- `--word-timestamps`, `--quality`, `--vad`, and `--no-gpu` apply only to `--provider local` and return an error if combined with cloud providers (`groq`, `openai`, `deepgram`, `assemblyai`, `custom`).
- For cloud providers, pass the provider's model identifier via `--model` and credentials via `--api-key` (`--api-url` is required for `custom`).
- When `--language auto` is used with local Whisper, the detected ISO code may be inserted before `.srt` in the output filename; check the reported output path.

### `translate`

```sh
vesta-cli translate --language-list
vesta-cli translate --input episode.srt --language it --config translation.toml \
  --output episode.it.srt
vesta-cli translate --input episode.srt --language it --config translation.toml \
  --output episode.it.srt --json
vesta-cli translate --input episode.srt --check-missing episode.it.srt
```

- Translation requires `--input`, `--language`, and `--config` (defaults to `config.toml`; see [`cli/vesta-translate-cli/README.md`](../cli/vesta-translate-cli/README.md#configuration)).
- `--language-list` and `--check-missing <TRANSLATED_FILE>` run locally without reading `config.toml` or contacting providers.
- `--json` emits unified JSON-Lines progress (batch progress and ETA) and a terminal `result` record on `stdout` (also supported with `--language-list` and `--check-missing`) and suppresses `stderr` progress/retry diagnostics.
- If the output file already exists, completed cues are preserved and translation resumes from the first missing cue (with `resume_overlap` context). Output must not resolve to the input path.

### `refine` (`inspect`, `edit`, `enrich`, `ankiconnect`)

```sh
vesta-cli refine inspect --input deck.apkg
vesta-cli refine inspect --input deck.tsv --query verb --offset 0 --limit 25
vesta-cli refine edit --input deck.apkg --output deck.edited.apkg --id 42 --notes "Manual note"
vesta-cli refine enrich --input deck.apkg --output deck.annotated.apkg --config refine.json
vesta-cli refine enrich --input deck.apkg --output deck.annotated.apkg --config refine.json --json
vesta-cli refine ankiconnect ping
vesta-cli refine ankiconnect decks
vesta-cli refine ankiconnect import --apkg deck.apkg
```

- `inspect` prints deck cards as JSON to stdout without network requests; optional `--query` filters case-insensitively across `id`, `expression`, `meaning`, and `notes`, while `--offset` and `--limit` paginate the matched array.
- `edit` updates a single card's `notes` field by `--id` and saves the updated deck to a distinct `--output` path without contacting an LLM provider.
- `enrich` annotates cards using a JSON configuration file (`prompt`, `tiers`, optional `batch_mode` and `batch_size`; see [`cli/vesta-refine-cli/README.md`](../cli/vesta-refine-cli/README.md)). Pass `--json` to emit unified JSON-Lines `card_done`/`card_failed`/`info` progress and a terminal `result` record on `stdout` while suppressing `stderr` progress and retry logs (without `--json`, `enrich` emits a single `{ "summary", "output" }` JSON line).
- Supported input→output pairs for `edit` and `enrich`: `TSV → TSV`, `APKG → TSV`, and `APKG → APKG`. In-place updates (`--input` equal to `--output`) are written atomically by `enrich`, whereas `edit` requires `--output` to be distinct from `--input`.
- By default for `enrich`, any failed or unannotated card aborts publication and exits `1`. `--allow-partial` writes completed card updates before exiting `1`.
- `ankiconnect` (`--url`, defaulting to `http://127.0.0.1:8765`) delegates `ping`, `decks`, and `import --apkg <PATH>` to `vesta-ankiconnect` (checking file existence and canonicalizing `--apkg` before import).

## Standard Streams and Exit Codes

| Command | `stdout` | `stderr` |
|---|---|---|
| `flashcards` | Summary counts and output paths (single paginated JSON object with `preview --json`, or JSON-Lines stream with `generate --json` / `batch --json`) | Progress and errors (`-q, --quiet` or `--json` hides progress; `--json` keeps `stderr` empty on runtime errors) |
| `extract` | Formatted SRT report, `--list-tracks` JSON, or JSON-Lines stream with `--json` | Status messages and errors (`--json` suppresses `stderr` status/errors) |
| `ocr` | Final summary (or JSON-Lines stream with `run --json`) | Progress and errors (`-q, --quiet` or `--json` hides progress; `--json` suppresses `stderr`) |
| `sync` | Empty (or JSON-Lines stream with `--json`) | Completion summary and errors (`--json` suppresses `stderr`) |
| `autosync` | Alignment summary (or JSON-Lines stream with `--json`) | Progress and errors (`--quiet` or `--json` hides progress; `--json` suppresses `stderr`) |
| `transcribe` | Final output path, or JSON-Lines stream with `run --json` | Progress and errors (`-q, --quiet` or `--json` hides progress; `--json` suppresses `stderr`) |
| `translate` | Progress, summary, `--check-missing` report, or JSON-Lines stream with `--json` | Errors and cancellation notice (`--json` suppresses `stderr`) |
| `refine` | `inspect` card JSON, `edit` confirmation JSON, `enrich` summary JSON (or JSON-Lines stream with `enrich --json`), or `ankiconnect` JSON output | Progress and errors (`enrich --json` suppresses `stderr`) |
| `mcp` | JSON-RPC 2.0 MCP protocol stream (owned exclusively by `rmcp`) | Server startup/shutdown errors |

### Unified JSON-Lines Schema (`--json`)

All eight processing CLIs (`flashcards generate`, `flashcards batch`, `extract`, `ocr run`, `sync`, `autosync`, `transcribe run`, `translate`, `refine enrich`) accept `--json` to write one `\n`-terminated JSON object per line to `stdout` while keeping `stderr` quiet on runtime and cancellation outcomes (`flashcards preview --json` emits a single paginated JSON object instead):

- **Progress event**: `{ "event": "progress", "stage": "<stage>", "message": "<text>", "percentage": <0.0..100.0>, ... }` (may include engine-specific fields such as `current`, `total`, `params`, `current_batch`, `total_batches`, `eta_seconds`, `id`, `done`, `error`, `track`, `subtitle_count`, or `message_key`).
- **Success terminal event (exit `0`)**: `{ "event": "result", "ok": true, "outcome": { ... } }`.
- **Error or cancelled terminal event (exit `1` or `130`)**: `{ "event": "result", "ok": false, "cancelled": <bool>, "error": "<message>" }` (some commands such as `translate` and `refine enrich` also include `"outcome"` when partial run metrics are available).

- `0`: Completed without error.
- `1`: Validation, I/O, or runtime processing error (including partial refinement with `--allow-partial`).
- `2`: Invalid CLI arguments (`clap` parse failure).
- `130`: Cooperative interruption via `SIGINT` (`Ctrl+C`). If `SIGINT` arrives after atomic output publication has started, the command may complete publication and exit `0`.
